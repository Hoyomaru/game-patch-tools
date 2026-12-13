// ライブラリ（持っている作品の一覧・起動・表紙・印とメモ）。owned-library.ps1 の目録・印とメモ・起動・画面に渡す形・
// 名前を変えた・消したあとの書き換えと、owned-web-library.ps1 の道順。
// 目録は owned-library.json、印とメモと起動する exe は owned-library-notes.json、表紙は covers\ に置く
// 中身（App を使わない所）は crates/core の library.rs にある。ここは道順など App を使う所だけ

pub use owned_core::library::*;

use crate::covers::{self, CoverFetch};
use crate::fsx;
use crate::jobs::{JobError, Payload};
use crate::playtime;
use crate::server::{ApiError, ApiResult, App, Req};
use crate::settings::{self, read_json};
use crate::title::{ci_eq, ci_key};
use crate::updates::{self, body_text};
use crate::values::{get_ci, truthy};
use chrono::{DateTime, Local};
use owned_core::pathsep::SEP;
use serde_json::{Value, json};
use std::path::Path;

/// 名前を変えた（戻した）・重なった作品を消した・新しい版を取り込んだあと、目録と記録を直す（owned-web-library.ps1 の
/// Update-LibraryAfterChanges）。rescan は大きさとセーブを数え直すパス。目録がまだなければ何もしない。
/// 失敗しても元の処理は止めず、記録（owned-web-error.log）にだけ書く
pub fn update_after_changes(app: &App, moves: &[(String, String)], removed: &[(String, String)], rescan: &[String]) {
    if let Err(e) = try_update_after_changes(app, moves, removed, rescan) {
        app.log(&format!("ライブラリの目録を直せませんでした（「調べ直す」で直ります）\n{e}"));
    }
}

fn try_update_after_changes(app: &App, moves: &[(String, String)], removed: &[(String, String)], rescan: &[String]) -> Result<(), String> {
    let (cat_path, notes_path) = (&app.paths.library, &app.paths.library_notes);
    if !cat_path.exists() {
        return Ok(());
    }
    let mut cat = read_catalog(cat_path);
    let mut notes = read_notes(notes_path);
    let moved = move_paths(&mut cat, Some(&mut notes), moves);
    let removed = remove_paths(&mut cat, Some(&mut notes), removed);
    let mut scan: Vec<&mut Item> = cat
        .items
        .iter_mut()
        .filter(|i| rescan.iter().any(|r| !r.is_empty() && ci_eq(r.trim_end_matches(SEP), &i.path)))
        .collect();
    let scanned = !scan.is_empty();
    if scanned {
        set_scans(&mut scan);
    }
    // 記録が先（ディスクはもう新しい名前なので、目録を書けなくても、集め直せば記録の鍵と合う）
    if moved || removed {
        save_notes(notes_path, &notes).map_err(|e| format!("owned-library-notes.json を書けません: {}", fsx::error_text(&e)))?;
    }
    if moved || removed || scanned {
        save_catalog(cat_path, &cat).map_err(|e| format!("owned-library.json を書けません: {}", fsx::error_text(&e)))?;
    }
    Ok(())
}

fn post_collect(app: &App, _: &Req) -> ApiResult {
    let s = settings::current(app)?;
    if s.game_dirs.is_empty() {
        return Err(ApiError::User("設定で「ゲームフォルダ」を足してください。".into()));
    }
    let reuse = crate::check::cached_candidates(app, &s);
    let links_path = app.paths.links.clone();
    let backup_dir = app.paths.backups.clone();
    let id = app
        .jobs
        .start(
            "library-collect",
            Box::new(move |ctx| {
                ctx.message("ゲームフォルダを調べています…");
                let missing: Vec<String> = s.game_dirs.iter().filter(|d| !Path::new(d).exists()).cloned().collect();
                let (cands, bad) = match reuse {
                    Some(c) => (c, Vec::new()),
                    None => {
                        let (c, bad) = crate::owned::game_candidates(&s.game_dirs, s.depth)?;
                        (std::sync::Arc::new(c), bad)
                    }
                };
                ctx.check_cancel()?;
                ctx.message("作品を見分けています…");
                // ブックマークで「持っている」になった作品の番号（名前に番号のない作品に付ける）。読めなくても、名前の番号で作る
                let links = crate::owned::read_links(&links_path);
                let owned =
                    updates::owned_works(&s.sources, &s.bookmark_folder, &backup_dir, &cands, s.threshold, &links).unwrap_or_default();
                let mut items = library_items(&cands, &s.game_dirs, &owned);
                ctx.message("大きさとセーブを数えています…");
                let total = items.len() as i64;
                ctx.progress(0, total);
                let mut done = 0;
                for chunk in items.chunks_mut(16) {
                    ctx.check_cancel()?;
                    let n = chunk.len();
                    let mut refs: Vec<&mut Item> = chunk.iter_mut().collect();
                    set_scans(&mut refs);
                    done += n as i64;
                    ctx.progress(done, total);
                }
                ctx.keep(CollectOutput {
                    items,
                    missing,
                    unreadable: bad,
                });
                Ok(Value::Null)
            }),
        )
        .map_err(ApiError::User)?;
    Ok(json!({ "id": id }).into())
}

fn finish_collect(app: &App, _: Value, payload: Option<Payload>) -> Result<Value, ApiError> {
    let out = payload
        .and_then(|p| p.0.downcast::<CollectOutput>().ok())
        .ok_or_else(|| ApiError::Bug("集めた目録がありません".into()))?;
    let cat = Catalog {
        scanned_at: Some(now_text()),
        missing_dirs: out.missing.clone(),
        unreadable_dirs: out.unreadable.clone(),
        items: out.items,
    };
    save_catalog(&app.paths.library, &cat)
        .map_err(|e| ApiError::Bug(format!("owned-library.json を書けません: {}", fsx::error_text(&e))))?;
    Ok(json!({ "count": cat.items.len(), "missingDirs": out.missing, "unreadableDirs": out.unreadable }))
}

fn get_library(app: &App, _: &Req) -> ApiResult {
    let mut cat = read_catalog(&app.paths.library);
    // Ludifolio の外で消した作品は、集め直さなくても一覧から外す（ゲームフォルダごと見つからないときは残す）
    let gone = settings::current(app)
        .map_err(|e| match e {
            ApiError::User(m) | ApiError::Bug(m) => m,
        })
        .and_then(|s| {
            if remove_gone(&mut cat, &s.game_dirs) > 0 {
                save_catalog(&app.paths.library, &cat).map_err(|e| fsx::error_text(&e))?;
            }
            Ok(())
        });
    if let Err(e) = gone {
        app.log(&format!("見つからない作品を目録から外せませんでした\n{e}"));
    }
    let st = updates::read_now(app);
    let info = (st.received_at.is_some() && !st.head.is_empty())
        .then(|| updates::from_as_rows(&st.head, &st.rows).ok())
        .flatten();
    let notes = read_notes(&app.paths.library_notes);
    let covers = covers::read_cover_index(&app.paths.covers);
    let marks: Vec<Value> = MARKS.iter().map(|(v, l)| json!({ "value": v, "label": l })).collect();
    let items = library_dtos(&cat.items, info.as_ref(), &notes, &covers, &app.play().sessions);
    Ok(json!({
        "scannedAt": cat.scanned_at, "missingDirs": cat.missing_dirs, "unreadableDirs": cat.unreadable_dirs,
        "asReceivedAt": st.received_at, "marks": marks, "items": items,
    })
    .into())
}

fn put_note(app: &App, req: &Req) -> ApiResult {
    let key = body_text(req, "key");
    let known = key_set(&read_catalog(&app.paths.library));
    if key.is_empty() || !known.contains(&ci_key(&key)) {
        return Err(ApiError::User("その作品はライブラリにありません。集め直してください。".into()));
    }
    let mut notes = read_notes(&app.paths.library_notes);
    set_note(&mut notes, &key, &body_text(req, "mark"), &body_text(req, "memo")).map_err(ApiError::User)?;
    save_notes(&app.paths.library_notes, &notes)
        .map_err(|e| ApiError::Bug(format!("owned-library-notes.json を書けません: {}", fsx::error_text(&e))))?;
    Ok(json!({ "ok": true }).into())
}

/// テスト用（-FakeLaunch）：起動せずに fake-launch.txt に書く（Add-Content -Encoding UTF8 と同じく、新しいファイルは BOM 付き）
fn write_fake_launch(app: &App, file: &str) -> std::io::Result<()> {
    use std::io::Write;
    let p = app.paths.data_dir.join("fake-launch.txt");
    let new = !p.exists();
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p)?;
    if new {
        f.write_all(b"\xEF\xBB\xBF")?;
    }
    f.write_all(format!("{file}\r\n").as_bytes())
}

// 起動するのは、作品の中でサーバーが見つけた exe だけ（画面から任意のパスは起動させない）。
// 2 つ以上あって決まらなければ choose で一覧を返し、画面で選んだものを覚える
fn post_launch(app: &App, req: &Req) -> ApiResult {
    let path = body_text(req, "path");
    let s = settings::current(app)?;
    if !fsx::path_under_dirs(&path, &s.game_dirs) {
        return Err(ApiError::User("ゲームフォルダの中の作品だけ起動できます。".into()));
    }
    if !Path::new(&path).is_dir() {
        return Err(ApiError::User(
            "フォルダの作品だけ起動できます（アーカイブは展開してから）。".into(),
        ));
    }
    let p = path.trim_end_matches(SEP);
    let cat = read_catalog(&app.paths.library);
    let code = cat
        .items
        .iter()
        .find(|i| ci_eq(i.path.trim_end_matches(SEP), p))
        .map(|i| i.code.clone())
        .unwrap_or_default();
    let key = library_key(&code, &path);
    let mut notes = read_notes(&app.paths.library_notes);
    let saved = notes.get(&key).map(|n| n.exe.clone()).unwrap_or_default();
    let chosen = body_text(req, "exe");
    let t = resolve_launch_target(&path, &chosen, &saved).map_err(ApiError::User)?;
    let Some(file) = t.file.clone() else {
        return Ok(json!({ "launched": false, "choose": t.choose }).into());
    };
    // 起動したプロセス（分からなければ None）と、遊んでいる間を見張るか
    let (proc_info, track) = if app.args.fake_launch {
        write_fake_launch(app, &file).map_err(|e| ApiError::Bug(format!("fake-launch.txt を書けません: {e}")))?;
        if app.args.fake_play_seconds > 0 {
            let p = start_fake_launcher(app.args.fake_play_seconds).map_err(|e| ApiError::Bug(e.to_string()))?;
            (Some(p), true)
        } else {
            (None, false)
        }
    } else {
        (crate::winsys::shell_launch(&file, &t.dir).map_err(ApiError::Bug)?, true)
    };
    // 遊んでいる間を見張り始める（その間は消す・名前を変えるなどを断る）。起動したプロセスが分からなくても、作品のフォルダの中の exe で見る
    if track {
        let (pid, created) = proc_info.unwrap_or((0, None));
        playtime::add_session(&mut app.play().sessions, &key, &path, pid, created, Local::now());
    }
    if !chosen.is_empty() && !ci_eq(&t.rel, &saved) {
        set_exe(&mut notes, &key, &t.rel);
        save_notes(&app.paths.library_notes, &notes)
            .map_err(|e| ApiError::Bug(format!("owned-library-notes.json を書けません: {}", fsx::error_text(&e))))?;
    }
    Ok(json!({ "launched": true, "exe": t.rel }).into())
}

fn post_covers(app: &App, _: &Req) -> ApiResult {
    let cat = read_catalog(&app.paths.library);
    // Select-Object -Unique（大文字小文字を区別する）
    let mut codes: Vec<String> = Vec::new();
    for it in &cat.items {
        let k = covers::cover_key(&it.code, &it.name);
        if !k.is_empty() && !codes.contains(&k) {
            codes.push(k);
        }
    }
    if codes.is_empty() {
        return Err(ApiError::User(
            "表紙を取れる作品（RJ番号か、Steam などお店の番号のわかる作品）がありません。先に「集め直す」を押してください。".into(),
        ));
    }
    let fake: Option<String> = if app.args.fake_dlsite {
        let v = read_json(&app.paths.data_dir.join("fake-dlsite.json")).map_err(ApiError::Bug)?;
        let info = v.as_object().and_then(|o| get_ci(o, "info")).filter(|i| truthy(i));
        Some(info.map_or_else(|| "{}".to_string(), Value::to_string))
    } else {
        None
    };
    let dir = app.paths.covers.clone();
    let id = app
        .jobs
        .start(
            "library-covers",
            Box::new(move |ctx| {
                ctx.message("お店から表紙を取っています…");
                let (fetch, gap): (Box<dyn CoverFetch>, u64) = match fake {
                    Some(info) => (Box::new(covers::FakeFetch { info }), 0),
                    None => (Box::new(covers::NetFetch), 800),
                };
                let r = covers::update_covers(&codes, &dir, fetch.as_ref(), gap, Some(ctx))
                    .map_err(|e| JobError::Bug(format!("covers\\index.json を書けません: {}", fsx::error_text(&e))))?;
                ctx.check_cancel()?;
                Ok(json!({ "got": r.got, "missing": r.missing, "failed": r.failed, "error": r.error }))
            }),
        )
        .map_err(ApiError::User)?;
    Ok(json!({ "id": id }).into())
}

pub fn register(app: &mut App) {
    app.route("POST", "/api/library/collect", post_collect);
    app.finisher("library-collect", finish_collect);
    app.route("GET", "/api/library", get_library);
    app.route("PUT", "/api/library/note", put_note);
    app.route("POST", "/api/library/launch", post_launch);
    app.route("POST", "/api/library/covers", post_covers);
}

// ---------- 6. 道順 ----------

/// 集めた目録（裏の処理から後始末へ）
pub struct CollectOutput {
    items: Vec<Item>,
    missing: Vec<String>,
    unreadable: Vec<String>,
}

/// テスト用：ランチャー型のゲームの代わり。powershell（ランチャー）が ping（秒数ほど動く）を起動してすぐ終わる
fn start_fake_launcher(seconds: u64) -> std::io::Result<(u32, Option<DateTime<Local>>)> {
    use platform::sys::HideWindow;
    let child = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Start-Process ping.exe -ArgumentList '-n','{}','127.0.0.1' -WindowStyle Hidden",
                seconds + 1
            ),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .hide_window()
        .spawn()?;
    let pid = child.id();
    Ok((pid, crate::winsys::process_created(pid)))
}
