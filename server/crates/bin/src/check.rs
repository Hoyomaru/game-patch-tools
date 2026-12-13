// 照らし合わせ（気になるリストとゲームフォルダ）の道順（owned-web-routes.ps1 の /api/check/*・/api/bookmark-ops/*）。
// 結果と手元の候補はサーバーのメモリに持つ（起動し直したら照らし合わせ直す）。
// 候補は「ゲームフォルダ|深さ」が同じあいだだけ使い回す。更新の画面で名前を変えたら捨てる（clear_candidates）

use crate::bookmark_file;
use crate::jobs::{JobError, Payload};
use crate::owned::{self, Candidates, CheckRow, NO_TITLE};
use crate::server::{ApiError, ApiResult, App, Req};
use crate::settings::{self, Settings, is_bookmarks_file};
use crate::title::ci_eq;
use crate::values::{items, ps_string, strict_bool, strict_int};
use crate::winsys;
use crate::wishlist::{Wish, read_wishlist};
use chrono::Local;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const DELETE_NOTE: &str = "自動で消せるのは、気になるリストにブラウザ（Chrome / Edge）のブックマークを足しているときだけです（Session Buddy などのエクスポートしたファイルは消せません）。";
pub(crate) const SYNCED_OTHER_BROWSER: &str = "同期がオンの Edge 以外のブラウザ（Chrome など）のブックマークは書き換えられません（同期で元に戻されるため）。ブラウザで直接操作してください。";

/// 拡張機能で書き換える操作（Edge で開く URL と、開く前の更新日時）
pub struct BookmarkOp {
    file: PathBuf,
    profile: String,
    urls: Vec<String>,
    before: HashMap<usize, SystemTime>,
}

#[derive(Default)]
pub struct CheckState {
    /// None ならまだ照らし合わせていない
    results: Option<Vec<CheckRow>>,
    cands: Option<Arc<Candidates>>,
    cand_key: String,
    missing: Vec<String>,
    unreadable: Vec<String>,
    ran_at: Option<String>,
    wish_count: usize,
    ops: HashMap<String, BookmarkOp>,
}

/// 前回の候補を捨てる（更新の画面でフォルダの名前を変えたとき）
pub fn clear_candidates(app: &App) {
    let mut st = app.check();
    st.cands = None;
    st.cand_key.clear();
}

pub(crate) fn cand_key(s: &Settings) -> String {
    format!("{}|{}", s.game_dirs.join("|"), s.depth)
}

/// 照らし合わせで集めた候補（今の設定のゲームフォルダ・深さで集めたものだけ）。ライブラリを集めるときに使い回す
pub fn cached_candidates(app: &App, s: &Settings) -> Option<Arc<Candidates>> {
    let st = app.check();
    st.cands.clone().filter(|_| st.cand_key == cand_key(s))
}

/// 照らし合わせで「持っている」「たぶん」になった候補のパス（フォルダ名をそろえる対象を集めるとき、番号のない作品から外す）
pub fn matched_paths(app: &App) -> Vec<String> {
    app.check()
        .results
        .as_ref()
        .map(|rows| {
            rows.iter()
                .filter(|r| (r.status == "owned" || r.status == "maybe") && !r.match_path.is_empty())
                .map(|r| r.match_path.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// 照らし合わせの結果（まだなら None）
pub fn results(app: &App) -> Option<Vec<CheckRow>> {
    app.check().results.clone()
}

fn no_wish_message(folder: &str) -> String {
    let hint = if folder.is_empty() {
        "別のファイルや別の形式でエクスポートしたものを試してください。".to_string()
    } else {
        format!("選んでいるブックマークのフォルダ「{folder}」が正しいか確かめてください。")
    };
    format!("気になるリストの中に DLsite の作品URL（RJ番号入り）が見つかりませんでした。{hint}")
}

/// 裏の処理から後始末に渡すもの
struct CheckOutput {
    results: Vec<CheckRow>,
    cands: Arc<Candidates>,
    missing: Vec<String>,
    unreadable: Vec<String>,
    wish_count: usize,
}

/// 照らし合わせる（裏の処理の中身）
fn run_check(
    ctx: &crate::jobs::JobCtx,
    s: &Settings,
    links_path: &Path,
    reuse: Option<(Arc<Candidates>, Vec<String>, Vec<String>)>,
) -> Result<CheckOutput, JobError> {
    ctx.message("気になるリストを読んでいます…");
    let wish = read_wishlist(&s.sources, &s.bookmark_folder)?;
    if wish.is_empty() {
        return Err(JobError::User(no_wish_message(&s.bookmark_folder)));
    }
    ctx.check_cancel()?;
    let (cands, missing, unreadable) = match reuse {
        Some(r) => r,
        None => {
            ctx.message("ゲームフォルダを調べています…");
            let missing = s.game_dirs.iter().filter(|d| !Path::new(d).exists()).cloned().collect();
            let (c, bad) = owned::game_candidates(&s.game_dirs, s.depth)?;
            (Arc::new(c), missing, bad)
        }
    };
    ctx.check_cancel()?;
    ctx.message("照らし合わせています…");
    let links = owned::read_links(links_path);
    let results = owned::compare_owned(&wish, &cands, s.threshold, Some(&links));
    Ok(CheckOutput {
        results,
        cands,
        missing,
        unreadable,
        wish_count: wish.len(),
    })
}

fn post_run(app: &App, req: &Req) -> ApiResult {
    let s = settings::current(app)?;
    if s.sources.is_empty() {
        return Err(ApiError::User("設定で「気になるリスト」を足してください。".into()));
    }
    if s.game_dirs.is_empty() {
        return Err(ApiError::User("設定で「ゲームフォルダ」を足してください。".into()));
    }
    let key = cand_key(&s);
    let want_reuse = strict_bool(
        req.body.as_ref().and_then(|b| crate::values::get_ci(b.as_object()?, "reuse")),
        "reuse",
        Some(false),
    )?;
    let reuse = {
        let st = app.check();
        match &st.cands {
            Some(c) if want_reuse && !c.is_empty() && st.cand_key == key => Some((c.clone(), st.missing.clone(), st.unreadable.clone())),
            _ => None,
        }
    };
    let links_path = app.paths.links.clone();
    let id = app
        .jobs
        .start(
            "check",
            Box::new(move |ctx| {
                let out = run_check(ctx, &s, &links_path, reuse)?;
                ctx.keep(out);
                Ok(Value::Null)
            }),
        )
        .map_err(ApiError::User)?;
    Ok(json!({ "id": id, "key": key }).into())
}

/// 照らし合わせの後始末：結果と候補を覚える（候補の鍵は、終わったときの設定で作る）
fn finish_check(app: &App, _: Value, payload: Option<Payload>) -> Result<Value, ApiError> {
    let out = payload
        .and_then(|p| p.0.downcast::<CheckOutput>().ok())
        .ok_or_else(|| ApiError::Bug("照らし合わせの結果がありません".into()))?;
    let s = settings::current(app)?;
    let mut st = app.check();
    st.results = Some(out.results);
    st.cand_key = cand_key(&s);
    st.missing = out.missing;
    st.unreadable = out.unreadable;
    st.wish_count = out.wish_count;
    st.ran_at = Some(Local::now().format("%Y-%m-%dT%H:%M:%S").to_string());
    let cand_count = out.cands.len();
    st.cands = Some(out.cands);
    Ok(json!({
        "wishCount": st.wish_count, "candCount": cand_count, "missingDirs": st.missing, "unreadableDirs": st.unreadable,
    }))
}

/// 気になるリストのうち、ブラウザの Bookmarks ファイル（消せるもの）
pub(crate) fn bookmark_sources(s: &Settings) -> Vec<String> {
    s.sources
        .iter()
        .filter(|p| !p.is_empty() && Path::new(p).exists() && is_bookmarks_file(Path::new(p)))
        .cloned()
        .collect()
}

/// JSON の数。整数なら整数で書く（PowerShell の ConvertTo-Json と同じく 1.0 を 1 と書く）
fn num(x: f64) -> Value {
    if x.fract() == 0.0 && x.abs() < 1e15 {
        json!(x as i64)
    } else {
        json!(x)
    }
}

fn is_https(url: &str) -> bool {
    url.get(..8).is_some_and(|h| h.eq_ignore_ascii_case("https://"))
}

fn check_dto(app: &App) -> ApiResult {
    let s = settings::current(app)?;
    let can_delete = !bookmark_sources(&s).is_empty();
    // AS の結果（更新で受け取ったものと、読み込んだ「気になる」の結果）
    let info = crate::updates::as_info_for_check(app);
    let st = app.check();
    let rows: Vec<Value> = st
        .results
        .iter()
        .flatten()
        .map(|r| {
            json!({
                "code": r.code, "title": r.title, "url": if is_https(&r.url) { r.url.as_str() } else { "" },
                "status": r.status, "score": num(r.score), "how": r.how, "confirmed": r.confirmed,
                "match": r.match_name, "matchPath": r.match_path, "near": r.near_name, "nearPath": r.near_path,
                "as": info.get(&r.code).map(crate::updates::as_dto),
                "defaultDelete": r.status == "owned",
            })
        })
        .collect();
    Ok(json!({
        "ran": st.ran_at.is_some(), "ranAt": st.ran_at, "wishCount": st.wish_count,
        "candCount": st.cands.as_ref().map_or(0, |c| c.len()), "missingDirs": st.missing, "unreadableDirs": st.unreadable,
        "rows": rows, "bookmarkFolder": s.bookmark_folder, "gameDirCount": s.game_dirs.len(), "threshold": num(s.threshold),
        "canDelete": can_delete,
        "deleteNote": if can_delete { "" } else { DELETE_NOTE },
        // AS を開く URL に付ける（拡張機能が古ければ知らせるため）
        "extensionVersion": app.paths.extension_version(),
    })
    .into())
}

/// 対応を覚えたあと、その作品の行だけ比べ直す。作品ごとの比べ方はほかの作品に左右されないので、
/// 全部を比べ直す（気になるリストを読み直し、全作品を比べる）のと同じ結果になる
fn update_row(app: &App, row: &CheckRow) -> Result<(), ApiError> {
    let cands = app.check().cands.clone().filter(|c| !c.is_empty());
    let Some(cands) = cands else {
        return Err(ApiError::User("先に「照らし合わせる」を押してください。".into()));
    };
    let s = settings::current(app)?;
    // compare_owned は作品名がないとき「(タイトル不明)」を入れるので、元に戻して渡す
    let title = if row.title == NO_TITLE { String::new() } else { row.title.clone() };
    let wish = Wish {
        code: row.code.clone(),
        url: row.url.clone(),
        title,
    };
    let links = owned::read_links(&app.paths.links);
    let new = owned::compare_owned(&[wish], &cands, s.threshold, Some(&links)).remove(0);
    let mut st = app.check();
    if let Some(rows) = st.results.as_mut() {
        for x in rows.iter_mut().filter(|x| ci_eq(&x.code, &row.code)) {
            *x = new.clone();
        }
    }
    Ok(())
}

fn post_link(app: &App, req: &Req) -> ApiResult {
    let body = req.body.as_ref().and_then(Value::as_object);
    let get = |name: &str| body.and_then(|b| crate::values::get_ci(b, name));
    let code = get("code").map(ps_string).unwrap_or_default();
    let row = app
        .check()
        .results
        .iter()
        .flatten()
        .find(|r| ci_eq(&r.code, &code))
        .cloned()
        .ok_or_else(|| ApiError::User("その作品が見つかりません。照らし合わせ直してください。".into()))?;
    let path = if row.match_path.is_empty() {
        row.near_path.clone()
    } else {
        row.match_path.clone()
    };
    if path.is_empty() {
        return Err(ApiError::User("この作品には手元の候補がありません。".into()));
    }
    let same = strict_bool(get("same"), "same", None)?;
    owned::update_links(&app.paths.links, |l| owned::set_link(l, &code, &path, same))
        .map_err(|e| ApiError::User(format!("確かめた対応を保存できません: {e}")))?;
    update_row(app, &row)?;
    check_dto(app)
}

// ---------- ブックマークを消す ----------
// Edge のブックマークは、同期のオン・オフにかかわらず拡張機能「Game Patch Tools」（ブックマーク係）で書き換える（画面が Edge で開いているので「Edge を終了してから」ができないため）。
// Edge 以外で同期がオンのものは書き換えない。Edge 以外で同期がオフのものは、そのブラウザが起動していなければ直接書き換える

fn post_delete(app: &App, req: &Req) -> ApiResult {
    let s = settings::current(app)?;
    let files = bookmark_sources(&s);
    if files.is_empty() {
        return Err(ApiError::User(DELETE_NOTE.into()));
    }
    let body = req.body.as_ref().and_then(Value::as_object);
    let mut codes: Vec<String> = Vec::new();
    if let Some(v) = body.and_then(|b| crate::values::get_ci(b, "codes")) {
        for x in items(v) {
            let c = ps_string(x).trim().to_uppercase();
            if !c.is_empty() && !codes.contains(&c) {
                codes.push(c);
            }
        }
    }
    if codes.is_empty() {
        return Err(ApiError::User("消す作品にチェックを入れてください。".into()));
    }
    // 拡張機能がまだなら、どのファイルにも触れる前に入れ方だけを返す（途中で「やめる」を押されても、何も変わっていないように）
    if let Some(edge) = files.iter().find(|f| !bookmark_file::edge_profile_dir(f).is_empty())
        && !s.extension_ready
    {
        let dir = app.paths.extension.to_string_lossy().into_owned();
        return Ok(json!({ "results": [{ "kind": "needExtension", "file": edge, "extensionDir": dir }] }).into());
    }
    // 「たぶん持っている」を消すのは、その候補で合っていると確かめたということなので覚える
    let maybe: Vec<(String, String)> = app
        .check()
        .results
        .iter()
        .flatten()
        .filter(|r| r.status == "maybe" && !r.match_path.is_empty() && codes.iter().any(|c| ci_eq(c, &r.code)))
        .map(|r| (r.code.clone(), r.match_path.clone()))
        .collect();
    if !maybe.is_empty() {
        owned::update_links(&app.paths.links, |l| {
            for (code, path) in &maybe {
                owned::set_link(l, code, path, true);
            }
        })
        .map_err(|e| ApiError::User(format!("確かめた対応を保存できません: {e}")))?;
    }
    let folder = &s.bookmark_folder;
    let code_set: HashSet<String> = codes.iter().cloned().collect();
    let mut results = Vec::new();
    for bf in &files {
        let p = Path::new(bf);
        let profile = bookmark_file::edge_profile_dir(bf);
        if !profile.is_empty() {
            let urls = bookmark_file::delete_op_urls(folder, &codes, bookmark_file::root_index(p, folder), 30000);
            results.push(new_op(app, p, profile, urls, folder)?);
            continue;
        }
        if bookmark_file::is_synced(p) {
            results.push(json!({ "kind": "skipped", "file": bf, "reason": SYNCED_OTHER_BROWSER }));
            continue;
        }
        let running = if app.args.skip_browser_check {
            Vec::new()
        } else {
            bookmark_file::running_browsers(p)
        };
        if !running.is_empty() {
            results.push(json!({ "kind": "browserRunning", "file": bf, "browsers": running }));
            continue;
        }
        let r = bookmark_file::remove_by_code(p, &code_set, &app.paths.backups, folder).map_err(ApiError::User)?;
        let backup = r.backup.map(|b| b.to_string_lossy().into_owned()).unwrap_or_default();
        results.push(json!({ "kind": "done", "file": bf, "removed": r.removed.len(), "backup": backup }));
    }
    Ok(json!({ "results": results }).into())
}

/// 拡張機能で書き換える操作を作る（バックアップを取ってから）。戻り値は画面に返す形
pub(crate) fn new_op(app: &App, file: &Path, profile: String, urls: Vec<String>, folder: &str) -> Result<Value, ApiError> {
    bookmark_file::backup_file(file, &app.paths.backups, "")
        .map_err(|e| ApiError::User(format!("ブックマークのバックアップを取れません: {e}")))?;
    let id = crate::web::hex(&crate::web::random_bytes::<6>());
    let steps = urls.len();
    app.check().ops.insert(
        id.clone(),
        BookmarkOp {
            file: file.to_path_buf(),
            profile,
            urls,
            before: HashMap::new(),
        },
    );
    Ok(json!({ "kind": "edge", "id": id, "file": file.to_string_lossy(), "folder": folder, "steps": steps }))
}

/// 操作と回の番号を確かめる
fn op_step(app: &App, req: &Req) -> Result<(String, usize), ApiError> {
    let id = req.params["id"].clone();
    let st = app.check();
    let Some(op) = st.ops.get(&id) else {
        return Err(ApiError::User(
            "その操作はもうありません。もう一度「消す」を押してください。".into(),
        ));
    };
    let step = req
        .body
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|b| crate::values::get_ci(b, "step"));
    let i = strict_int(step, "step")?;
    if i < 0 || i as usize >= op.urls.len() {
        return Err(ApiError::User("回数が違います。".into()));
    }
    Ok((id, i as usize))
}

fn post_op_open(app: &App, req: &Req) -> ApiResult {
    let (id, i) = op_step(app, req)?;
    let mut st = app.check();
    let op = st.ops.get_mut(&id).expect("確かめた");
    // 開く前の更新日時を覚える（前の回の書き出しを、この回の分と取り違えないように）
    let before = bookmark_file::modified(&op.file).ok_or_else(|| ApiError::User(format!("見つかりません: {}", op.file.display())))?;
    op.before.insert(i, before);
    let url = app.paths.with_extension_version(&op.urls[i]);
    if !app.args.no_browser {
        winsys::shell_open("msedge.exe", Some(&format!("--profile-directory=\"{}\" {url}", op.profile)));
    }
    Ok(json!({ "url": url }).into())
}

fn post_op_done(app: &App, req: &Req) -> ApiResult {
    let (id, i) = op_step(app, req)?;
    let (file, before) = {
        let st = app.check();
        let op = &st.ops[&id];
        (op.file.clone(), op.before.get(&i).copied())
    };
    let Some(before) = before else {
        return Err(ApiError::User("先に Edge で開いてください。".into()));
    };
    Ok(json!({ "changed": bookmark_file::wait_file_changed(&file, before, Duration::from_secs(10)) }).into())
}

pub fn register(app: &mut App) {
    app.route("POST", "/api/check/run", post_run);
    app.finisher("check", finish_check);
    app.route("GET", "/api/check", |app, _| check_dto(app));
    app.route("POST", "/api/check/link", post_link);
    app.route("POST", "/api/check/delete", post_delete);
    app.route("POST", "/api/bookmark-ops/{id}/open", post_op_open);
    app.route("POST", "/api/bookmark-ops/{id}/done", post_op_done);
}
