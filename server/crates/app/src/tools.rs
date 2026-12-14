// 道具の道順のうち、フォルダ名をそろえる（/api/rename/*）・重なった作品（/api/dedupe/*）・セーブの退避先を開く
// （owned-web-tools.ps1 の前半）。一覧はサーバーのメモリに持つ（起動し直したら集め直す）。
// 一覧の世代（gen）は、集め直す・名前を変える・消すたびに変わる。古い一覧のまま（行の番号がずれたまま）操作されないよう、画面はこれを送り返す

use crate::dedupe::{self, DedupeGroup, DedupeItem};
use crate::fsx;
use crate::identify::{self, SearchCache, SearchEntry, SearchFetch};
use crate::jobs::{JobError, Payload};
use crate::owned::{self, Candidates};
use crate::rename::{self, RenameRow, TitleMap, title_of};
use crate::server::{ApiError, ApiResult, App, Req};
use crate::settings::{self, read_json};
use crate::stores;
use crate::title::{ci_eq, ci_key, upper_invariant};
use crate::updates::{body_get, body_text};
use crate::values::{get_ci, items, ps_string, strict_int, truthy};
use chrono::{DateTime, Local};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// フォルダ名をそろえる一覧
#[derive(Default)]
pub struct RenameState {
    pub targets: Vec<RenameRow>,
    pub titles: TitleMap,
    pub collected: bool,
    pub generation: String,
}

/// 重なった作品の一覧（品の id は「組の番号-品の番号」）
#[derive(Default)]
pub struct DedupeState {
    pub groups: Vec<DedupeGroup>,
    pub collected: bool,
    pub generation: String,
}

fn search_cache_path(app: &App) -> PathBuf {
    app.paths.data_dir.join("dlsite-search-cache.json")
}

/// 一覧の世代（New-Gen）
fn new_gen() -> String {
    crate::web::hex(&crate::web::random_bytes::<6>())
}

fn assert_gen(sent: &str, current: &str) -> Result<(), ApiError> {
    if sent.is_empty() || !ci_eq(sent, current) {
        return Err(ApiError::User(
            "一覧が古くなっています（ほかの操作で変わりました）。画面を開き直すか、集め直してから、もう一度選んでください。".into(),
        ));
    }
    Ok(())
}

fn assert_not_busy(app: &App) -> Result<(), ApiError> {
    if app.jobs.is_busy() {
        return Err(ApiError::User("ほかの処理が動いています。終わるのを待ってください。".into()));
    }
    Ok(())
}

/// テスト用（-FakeDLsite）：fake-dlsite.json の search（言葉 → [{code,title}] か 'fail'）と titles（番号 → 作品名）
#[derive(Clone)]
pub(crate) struct FakeDlsite {
    search: serde_json::Map<String, Value>,
    pub(crate) titles: serde_json::Map<String, Value>,
}

pub(crate) fn read_fake_dlsite(app: &App) -> Result<Option<FakeDlsite>, ApiError> {
    if !app.args.fake_dlsite {
        return Ok(None);
    }
    let v = read_json(&app.paths.data_dir.join("fake-dlsite.json")).map_err(ApiError::Bug)?;
    let part = |name: &str| {
        v.as_object()
            .and_then(|o| get_ci(o, name))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    };
    Ok(Some(FakeDlsite {
        search: part("search"),
        titles: part("titles"),
    }))
}

/// テスト用の検索：言葉の答えから、DLsite の返事と同じ形を作る
struct FakeSearch(Option<Value>);

impl SearchFetch for FakeSearch {
    fn fetch(&self, urls: &[String]) -> Vec<Option<String>> {
        urls.iter()
            .map(|_| match &self.0 {
                None | Some(Value::Null) => Some(r#"{"search_result":""}"#.to_string()),
                Some(Value::String(s)) if ci_eq(s, "fail") => None,
                Some(ans) => {
                    let html: String = items(ans)
                        .iter()
                        .map(|h| {
                            let f = |n: &str| h.as_object().and_then(|o| get_ci(o, n)).map(ps_string).unwrap_or_default();
                            format!(
                                r#"<dd class="work_name"><a href="https://www.dlsite.com/maniax/work/=/product_id/{}.html" title="{}">x</a></dd>"#,
                                f("code"),
                                f("title")
                            )
                        })
                        .collect();
                    Some(json!({ "search_result": html }).to_string())
                }
            })
            .collect()
    }
}

// ---------- フォルダ名をそろえる ----------

fn state_text(s: &str) -> Value {
    let t = match s.to_ascii_lowercase().as_str() {
        "ok" => "変えられる",
        "multi" => "複数の作品に当たる",
        "notitle" => "作品名が取れなかった",
        "exists" => "同じ名前がもうある",
        "nocode" => "RJ番号が決まっていない",
        "dupcode" => "複数のフォルダに同じ番号",
        "pending" => "作品名を取っていない",
        "skip" => "変えない",
        _ => return Value::Null,
    };
    json!(t)
}

fn clue_text(s: &str) -> Value {
    let t = match s.to_ascii_lowercase().as_str() {
        "bookmark" => "ブックマークと一致",
        "inside" => "中に書いてある",
        "search-exact" => "DLsite で検索（一致）",
        "search" => "DLsite で検索（候補）",
        "manual" => "自分で入れた",
        "store" => "お店の URL",
        "" => "見つからなかった",
        _ => return Value::Null,
    };
    json!(t)
}

fn is_manual(code: &str) -> bool {
    rename::strip_prefix_ci(code, "Manual:").is_some()
}

/// 一覧に出す番号の文字（Get-RenameCodeLabel）
fn code_label(code: &str, title: &str) -> String {
    if is_manual(code) {
        return format!(
            "（自分で入れた）{}",
            format!("{} {}", stores::code_prefix(code), stores::manual_title(code)).trim()
        );
    }
    if title.is_empty() {
        code.to_string()
    } else {
        format!("{code} {title}")
    }
}

fn time_text(t: std::time::SystemTime) -> String {
    DateTime::<Local>::from(t).format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// 名前を変えた記録の一覧（新しい順）
fn rename_logs(dir: &Path) -> Vec<Value> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut logs: Vec<(std::time::SystemTime, Value)> = crate::winsys::find_names(&dir.to_string_lossy(), "rename-*.json", false)
        .into_iter()
        .filter(|n| !n.to_ascii_lowercase().ends_with(".links.json"))
        .filter_map(|n| {
            let p = dir.join(&n);
            let m = std::fs::metadata(&p).ok().filter(|m| m.is_file())?;
            let at = m.modified().unwrap_or(std::time::UNIX_EPOCH);
            let count = rename::read_log_entries(&p)
                .map(|es| {
                    es.iter()
                        .filter(|e| e.as_object().and_then(|o| get_ci(o, "done")).is_some_and(truthy))
                        .count()
                })
                .unwrap_or(0);
            Some((
                at,
                json!({ "name": n, "path": p.to_string_lossy(), "at": time_text(at), "count": count }),
            ))
        })
        .collect();
    // Sort-Object LastWriteTime -Descending
    crate::values::ps_sort(&mut logs, &|a, b| b.0.cmp(&a.0));
    logs.into_iter().map(|x| x.1).collect()
}

/// 画面に出す一覧（Get-RenameDto）
fn rename_dto(app: &App, st: &RenameState) -> Value {
    let rows: Vec<Value> = st
        .targets
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let title = |c: &str| title_of(&st.titles, c).cloned().unwrap_or_default();
            let mut choices: Vec<Value> = t
                .choices
                .iter()
                .map(|(c, ti)| json!({ "code": c, "label": code_label(c, ti) }))
                .collect();
            if !t.code.is_empty() && !t.choices.iter().any(|(c, _)| ci_eq(c, &t.code)) {
                choices.insert(0, json!({ "code": t.code, "label": code_label(&t.code, &title(&t.code)) }));
            }
            let can_edit = t.state != "multi" && t.clue != "bookmark";
            // 自分で調べるときの手がかり。番号を変えられる行だけ
            let words: Vec<Value> = if can_edit {
                t.words
                    .iter()
                    .map(|w| json!({ "kind": w.kind, "text": w.text, "term": w.term }))
                    .collect()
            } else {
                Vec::new()
            };
            json!({
                "id": i, "oldName": t.old_name, "path": t.path, "isArchive": t.is_archive, "code": t.code,
                "codeLabel": if t.code.is_empty() { String::new() } else { code_label(&t.code, &title(&t.code)) },
                "choices": choices, "newName": t.new_name, "clue": t.clue, "clueText": clue_text(&t.clue),
                "how": t.how, "state": t.state, "stateText": state_text(&t.state), "auto": t.auto,
                "canEditCode": can_edit, "words": words,
            })
        })
        .collect();
    json!({ "collected": st.collected, "gen": st.generation, "rows": rows, "logs": rename_logs(&app.paths.rename_logs) })
}

/// まだ検索していない言葉（Get-RenameSearchTerms）
fn rename_search_terms(st: &RenameState, cache: &SearchCache) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in st.targets.iter().filter(|t| t.state == "nocode" && !t.term.is_empty()) {
        if !out.contains(&t.term) {
            out.push(t.term.clone());
        }
    }
    out.retain(|t| identify::search_needed(cache, t));
    out
}

/// まだ作品名を取っていない番号（Get-RenameNeedTitles）
fn rename_need_titles(st: &RenameState) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in st.targets.iter().filter(|t| t.state == "pending" || t.state == "notitle") {
        if !t.code.is_empty() && title_of(&st.titles, &t.code).is_none() && !out.contains(&t.code) {
            out.push(t.code.clone());
        }
    }
    out
}

fn post_rename_collect(app: &App, _: &Req) -> ApiResult {
    let s = settings::current(app)?;
    if s.game_dirs.is_empty() {
        return Err(ApiError::User("設定で「ゲームフォルダ」を足してください。".into()));
    }
    let exclude = crate::check::matched_paths(app);
    let reuse = crate::check::cached_candidates(app, &s);
    let (links_path, backup_dir, log_dir) = (app.paths.links.clone(), app.paths.backups.clone(), app.paths.rename_logs.clone());
    let id = app
        .jobs
        .start(
            "rename-collect",
            Box::new(move |ctx| {
                let cands: Arc<Candidates> = match reuse {
                    Some(c) => c,
                    None => {
                        ctx.message("ゲームフォルダを調べています…");
                        Arc::new(owned::game_candidates(&s.game_dirs, s.depth)?.0)
                    }
                };
                ctx.check_cancel()?;
                ctx.message("名前を変えるフォルダを集めています…");
                let links = owned::read_links(&links_path);
                let wish = crate::updates::owned_wishlist(&s.sources, &s.bookmark_folder, &backup_dir)?;
                let known = rename::rename_targets(&wish, &cands, s.threshold, Some(&links), &s.game_dirs);
                let mut excl = exclude;
                excl.extend(known.iter().map(|t| t.path.clone()));
                excl.extend(rename::renamed_paths(&log_dir));
                ctx.message("ブックマークにない作品を調べています…");
                let unknown = rename::unknown_targets(&cands.list, &excl, &s.game_dirs, &|i, n| ctx.progress(i as i64, n as i64));
                let mut targets = known;
                targets.extend(unknown);
                ctx.keep(targets);
                Ok(Value::Null)
            }),
        )
        .map_err(ApiError::User)?;
    Ok(json!({ "id": id }).into())
}

fn finish_rename_collect(app: &App, _: Value, payload: Option<Payload>) -> Result<Value, ApiError> {
    let targets = payload
        .and_then(|p| p.0.downcast::<Vec<RenameRow>>().ok())
        .ok_or_else(|| ApiError::Bug("集めた一覧がありません".into()))?;
    let cache = identify::read_search_cache(&search_cache_path(app));
    let mut st = app.rename();
    st.targets = *targets;
    st.collected = true;
    st.generation = new_gen();
    rename::set_search_results(&mut st.targets, &cache);
    let titles = st.titles.clone();
    rename::update_target_states(&mut st.targets, &titles);
    Ok(json!({
        "count": st.targets.len(), "searchTerms": rename_search_terms(&st, &cache).len(), "needTitles": rename_need_titles(&st).len(),
    }))
}

/// 検索の結果（裏の処理から後始末へ）
struct SearchOutput {
    results: Vec<(String, SearchEntry)>,
    searched: usize,
    gave_up: bool,
}

fn not_collected() -> ApiError {
    ApiError::User("先に「対象を集める」を押してください。".into())
}

// 言葉を 1 件ずつ検索する。1 件ごとに 800 ミリ秒あけ、つながらないことが 3 回続いたら止める
fn post_rename_search(app: &App, _: &Req) -> ApiResult {
    if !app.rename().collected {
        return Err(not_collected());
    }
    let terms = rename_search_terms(&app.rename(), &identify::read_search_cache(&search_cache_path(app)));
    let fake = read_fake_dlsite(app)?;
    let n = terms.len();
    let id = app
        .jobs
        .start(
            "rename-search",
            Box::new(move |ctx| {
                let mut out = SearchOutput {
                    results: Vec::new(),
                    searched: 0,
                    gave_up: false,
                };
                let mut fail_run = 0;
                ctx.progress(0, terms.len() as i64);
                for term in &terms {
                    if ctx.cancelled() {
                        break;
                    }
                    ctx.message("DLsite で検索しています…（止めても、そこまでの結果は使えます）");
                    ctx.progress(out.searched as i64, terms.len() as i64);
                    let cancelled = || ctx.cancelled();
                    let r = match &fake {
                        Some(f) => {
                            let ans = crate::values::get_ci(&f.search, term).cloned();
                            identify::search_dlsite_with_fallback(term, &FakeSearch(ans), 0, &cancelled)
                        }
                        None => identify::search_dlsite_with_fallback(term, &identify::NetSearch, 800, &cancelled),
                    };
                    let ok = r.ok;
                    out.results.push((
                        term.clone(),
                        SearchEntry {
                            ok,
                            at: Local::now().format("%Y-%m-%d").to_string(),
                            hits: r.hits,
                            v: 2,
                        },
                    ));
                    out.searched += 1;
                    ctx.progress(out.searched as i64, terms.len() as i64);
                    if ok {
                        fail_run = 0;
                    } else {
                        fail_run += 1;
                        if fail_run >= 3 {
                            out.gave_up = true;
                            break;
                        }
                    }
                    if fake.is_none() {
                        for _ in 0..8 {
                            if ctx.cancelled() {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(100));
                        }
                    }
                }
                ctx.keep(out);
                Ok(Value::Null)
            }),
        )
        .map_err(ApiError::User)?;
    Ok(json!({ "id": id, "terms": n }).into())
}

fn finish_rename_search(app: &App, _: Value, payload: Option<Payload>) -> Result<Value, ApiError> {
    let out = payload
        .and_then(|p| p.0.downcast::<SearchOutput>().ok())
        .ok_or_else(|| ApiError::Bug("検索の結果がありません".into()))?;
    let path = search_cache_path(app);
    let mut cache = identify::read_search_cache(&path);
    for (k, e) in out.results {
        cache.set(&k, e);
    }
    // 書けなくても、今回の一覧には使う
    let _ = identify::save_search_cache(&path, &cache);
    let mut st = app.rename();
    rename::set_search_results(&mut st.targets, &cache);
    let titles = st.titles.clone();
    rename::update_target_states(&mut st.targets, &titles);
    Ok(json!({ "searched": out.searched, "gaveUp": out.gave_up, "needTitles": rename_need_titles(&st).len() }))
}

/// 作品名を取った結果
struct TitlesOutput {
    titles: TitleMap,
    codes: Vec<String>,
}

// 正式な作品名を取る（送るのは番号だけ）。code を送ると、その番号だけ取る（一覧で番号を入れたとき）。
// ほかの番号は、送ってよいと言われていないので送らない
fn post_rename_titles(app: &App, req: &Req) -> ApiResult {
    let codes = {
        let st = app.rename();
        if !st.collected {
            return Err(not_collected());
        }
        let one = if req.body.is_some() {
            body_text(req, "code").trim().to_string()
        } else {
            String::new()
        };
        if one.is_empty() {
            rename_need_titles(&st)
        } else if title_of(&st.titles, &one).is_none() && st.targets.iter().any(|t| ci_eq(&t.code, &one)) {
            vec![one]
        } else {
            Vec::new()
        }
    };
    let fake = read_fake_dlsite(app)?;
    let id = app
        .jobs
        .start(
            "rename-titles",
            Box::new(move |ctx| {
                ctx.message("作品名を取っています…（送るのは番号だけ）");
                let titles = match fake {
                    Some(f) => {
                        let mut t = TitleMap::new();
                        for c in &codes {
                            if let Some(v) = get_ci(&f.titles, c).filter(|v| truthy(v)) {
                                t.insert(ci_key(c), ps_string(v));
                            }
                        }
                        t
                    }
                    None => stores::store_titles(&codes).titles,
                };
                ctx.keep(TitlesOutput { titles, codes });
                Ok(Value::Null)
            }),
        )
        .map_err(ApiError::User)?;
    Ok(json!({ "id": id }).into())
}

fn finish_rename_titles(app: &App, _: Value, payload: Option<Payload>) -> Result<Value, ApiError> {
    let out = payload
        .and_then(|p| p.0.downcast::<TitlesOutput>().ok())
        .ok_or_else(|| ApiError::Bug("作品名の結果がありません".into()))?;
    let mut st = app.rename();
    let fetched = out.titles.len();
    st.titles.extend(out.titles);
    let titles = st.titles.clone();
    rename::update_target_states(&mut st.targets, &titles);
    // 取れなかった数は、頼んだ番号のうちで数える（一覧のほかの「作品名を取っていない」行は数えない）
    let failed = out
        .codes
        .iter()
        .filter(|c| !c.is_empty() && title_of(&st.titles, c).is_none())
        .count();
    Ok(json!({ "fetched": fetched, "failed": failed }))
}

fn get_rename(app: &App, _: &Req) -> ApiResult {
    let st = app.rename();
    Ok(rename_dto(app, &st).into())
}

/// 番号を変えられる行（Get-RenameTarget）
fn rename_target_index(st: &RenameState, id: &str) -> Result<usize, ApiError> {
    let i = id
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|&i| i >= 0 && (i as usize) < st.targets.len())
        .ok_or_else(|| ApiError::User("その行はもうありません。「対象を集める」からやり直してください。".into()))? as usize;
    let t = &st.targets[i];
    if t.state == "multi" || t.clue == "bookmark" {
        return Err(ApiError::User("この行の番号は変えられません。".into()));
    }
    Ok(i)
}

fn param(req: &Req, name: &str) -> String {
    req.params.get(name).cloned().unwrap_or_default()
}

fn post_rename_code(app: &App, req: &Req) -> ApiResult {
    let mut st = app.rename();
    assert_gen(&body_text(req, "gen"), &st.generation)?;
    let i = rename_target_index(&st, &param(req, "id"))?;
    let t = &mut st.targets[i];
    let clue = t.clue.clone();
    if !rename::set_target_code(t, &body_text(req, "text")) {
        return Err(ApiError::User(
            "RJ番号（RJ01234567 など）か、DLsite・Steam・FANZA・BOOTH・Getchu・DiGiket の作品ページの URL を入れてください。ほかのお店の作品は、作品名を入れてください。".into(),
        ));
    }
    t.clue = if clue == "inside" {
        "inside"
    } else if stores::is_store_code(&t.code) {
        "store"
    } else {
        "search"
    }
    .into();
    let titles = st.titles.clone();
    rename::update_target_states(&mut st.targets, &titles);
    // 作品名はここで取らない（お店が遅いと最長 30 秒、画面全体が止まるため）。
    // fetchTitle のときは、画面が続けて /api/rename/titles に code を送り、裏の処理で取る（進み具合と「やめる」が出る）
    let code = st.targets[i].code.clone();
    let have = title_of(&st.titles, &code);
    let fetch = have.is_none();
    let is_store = stores::is_store_code(&code);
    let need_title = is_store && !fetch && have.is_none_or(|t| t.is_empty());
    Ok(json!({
        "needTitle": need_title, "fetchTitle": fetch, "code": code,
        "store": if is_store { code.as_str() } else { "" }, "list": rename_dto(app, &st),
    })
    .into())
}

fn post_rename_manual(app: &App, req: &Req) -> ApiResult {
    let mut st = app.rename();
    assert_gen(&body_text(req, "gen"), &st.generation)?;
    let i = rename_target_index(&st, &param(req, "id"))?;
    let title = body_text(req, "title").trim().to_string();
    if title.is_empty() {
        return Err(ApiError::User("作品名を入れてください。".into()));
    }
    let code = rename::set_target_manual(&mut st.targets[i], &body_text(req, "store"), &title);
    st.titles.insert(ci_key(&code), title);
    let titles = st.titles.clone();
    rename::update_target_states(&mut st.targets, &titles);
    Ok(json!({ "list": rename_dto(app, &st) }).into())
}

/// 整数の並び（ConvertTo-StrictIntList）。ないときは空
fn strict_int_list(v: Option<&Value>, name: &str) -> Result<Vec<i32>, ApiError> {
    match v {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(v) => items(v).into_iter().map(|x| strict_int(Some(x), name)).collect(),
    }
}

fn post_rename_apply(app: &App, req: &Req) -> ApiResult {
    let mut st = app.rename();
    assert_gen(&body_text(req, "gen"), &st.generation)?;
    assert_not_busy(app)?;
    let ids = strict_int_list(body_get(req, "ids"), "ids")?;
    if ids.is_empty() {
        return Err(ApiError::User("名前を変えるフォルダにチェックを入れてください。".into()));
    }
    let n = st.targets.len();
    let picked: Vec<String> = ids
        .iter()
        .filter(|&&i| i >= 0 && (i as usize) < n)
        .map(|&i| st.targets[i as usize].path.clone())
        .collect();
    app.assert_not_playing(&picked, "名前を変えてください")?;
    for (i, t) in st.targets.iter_mut().enumerate() {
        if t.state == "ok" && !ids.contains(&(i as i32)) {
            t.state = "skip".into();
        }
    }
    let todo: Vec<rename::RenameTarget> = st
        .targets
        .iter()
        .filter(|t| t.state == "ok")
        .map(|t| rename::RenameTarget {
            path: t.path.clone(),
            old_name: t.old_name.clone(),
            new_name: t.new_name.clone(),
            new_path: t.new_path.clone(),
        })
        .collect();
    let r = rename::invoke_folder_rename(&todo, &app.paths.rename_logs, Some(&app.paths.links));
    // 名前が変わったもの（新しい名前があり、元の名前がない）
    let is_moved = |t: &RenameRow| !t.new_path.is_empty() && Path::new(&t.new_path).exists() && !Path::new(&t.path).exists();
    // 途中で失敗しても、選ばなかった行（skip）を残さない（残すとチェックを入れられなくなる）。
    // 変わったものはライブラリの目録に伝え、一覧から外す（もう一度集め直せば、残りが出る）
    let moves: Vec<(String, String)> = match &r {
        Ok(r) => r.moves.clone(),
        Err(_) => st
            .targets
            .iter()
            .filter(|t| is_moved(t))
            .map(|t| (t.path.clone(), t.new_path.clone()))
            .collect(),
    };
    if !moves.is_empty() {
        crate::library::update_after_changes(app, &moves, &[], &[]);
    }
    crate::check::clear_candidates(app);
    st.targets.retain(|t| t.state != "done" && !is_moved(t));
    for t in st.targets.iter_mut().filter(|t| t.state == "skip") {
        t.state = "pending".into();
    }
    let titles = st.titles.clone();
    rename::update_target_states(&mut st.targets, &titles);
    st.generation = new_gen();
    let r = r.map_err(|e| ApiError::Bug(format!("名前を変えた記録を書けません: {}", fsx::error_text(&e))))?;
    let failed: Vec<Value> = r.failed.iter().map(|(n, why)| json!({ "oldName": n, "reason": why })).collect();
    Ok(json!({ "done": r.done, "log": r.log, "failed": failed }).into())
}

fn post_rename_undo(app: &App, req: &Req) -> ApiResult {
    assert_not_busy(app)?;
    let r = crate::updates::undo_rename(app, &body_text(req, "log"))?;
    crate::check::clear_candidates(app);
    Ok(json!(r).into())
}

// ---------- 重なった作品 ----------

fn post_dedupe_collect(app: &App, _: &Req) -> ApiResult {
    let s = settings::current(app)?;
    if s.game_dirs.is_empty() {
        return Err(ApiError::User("設定で「ゲームフォルダ」を足してください。".into()));
    }
    let reuse = crate::check::cached_candidates(app, &s);
    let id = app
        .jobs
        .start(
            "dedupe-collect",
            Box::new(move |ctx| {
                let cands: Arc<Candidates> = match reuse {
                    Some(c) => c,
                    None => {
                        ctx.message("ゲームフォルダを調べています…");
                        Arc::new(owned::game_candidates(&s.game_dirs, s.depth)?.0)
                    }
                };
                ctx.check_cancel()?;
                ctx.message("重なった作品を探しています…");
                let units = dedupe::remove_linked_units(identify::work_units(&cands.list, &s.game_dirs), &s.game_dirs);
                let items: Vec<DedupeItem> = units.iter().map(|u| DedupeItem::new(&u.path, u.is_archive)).collect();
                let mut groups = dedupe::duplicate_groups(items);
                for g in groups.iter_mut() {
                    dedupe::set_default_keep(g);
                }
                let n: usize = groups.iter().map(|g| g.items.len()).sum();
                if n > 0 {
                    ctx.message(format!("大きさとセーブを数えています…（{n} 件）"));
                    dedupe::set_dedupe_scans(&mut groups);
                }
                ctx.keep(groups);
                Ok(Value::Null)
            }),
        )
        .map_err(ApiError::User)?;
    Ok(json!({ "id": id }).into())
}

fn finish_dedupe_collect(app: &App, _: Value, payload: Option<Payload>) -> Result<Value, ApiError> {
    let groups = payload
        .and_then(|p| p.0.downcast::<Vec<DedupeGroup>>().ok())
        .ok_or_else(|| ApiError::Bug("集めた組がありません".into()))?;
    let mut st = app.dedupe();
    st.groups = *groups;
    st.collected = true;
    st.generation = new_gen();
    Ok(json!({ "groups": st.groups.len() }))
}

fn get_dedupe(app: &App, req: &Req) -> ApiResult {
    let code = upper_invariant(req.query.get("code").map(String::as_str).unwrap_or("").trim());
    let st = app.dedupe();
    let groups: Vec<Value> = st
        .groups
        .iter()
        .enumerate()
        .filter(|(_, g)| code.is_empty() || g.items.iter().any(|it| ci_eq(&it.code, &code)))
        .map(|(gi, g)| {
            let items: Vec<Value> = g
                .items
                .iter()
                .enumerate()
                .map(|(ii, it)| {
                    let saves = it.saves.as_ref().map_or(
                        Value::Null,
                        |s| json!({ "count": s.count, "bytes": s.bytes, "latest": s.latest_text(), "tooBig": s.too_big }),
                    );
                    json!({
                        "id": format!("{gi}-{ii}"), "name": it.name, "path": it.path, "version": it.version, "size": it.size,
                        "canRecycle": it.can_recycle, "delete": it.delete, "isArchive": it.is_archive, "saves": saves,
                        "how": if g.how == "code" && !it.code.is_empty() { "番号が一致" } else { "作品名が一致" },
                    })
                })
                .collect();
            json!({ "id": gi, "key": g.key, "how": g.how, "items": items })
        })
        .collect();
    Ok(json!({ "collected": st.collected, "gen": st.generation, "groups": groups }).into())
}

fn post_dedupe_delete(app: &App, req: &Req) -> ApiResult {
    let mut st = app.dedupe();
    assert_gen(&body_text(req, "gen"), &st.generation)?;
    assert_not_busy(app)?;
    let ids: Vec<String> = match body_get(req, "deletes") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => items(v).into_iter().map(ps_string).collect(),
    };
    if ids.is_empty() {
        return Err(ApiError::User("消すものにチェックを入れてください。".into()));
    }
    let hard_ok = ci_eq(&body_text(req, "hard"), "yes");
    // セーブ：'copy'（退避して、残すほうへ写す。省略したとき）か 'backup'（退避だけ）。どちらでも退避はする
    let save_mode = if ci_eq(&body_text(req, "saves"), "backup") {
        "backup"
    } else {
        "copy"
    };
    let mut touched: Vec<DedupeGroup> = Vec::new();
    for (gi, g) in st.groups.iter_mut().enumerate() {
        let sel: Vec<usize> = (0..g.items.len())
            .filter(|&ii| ids.iter().any(|x| ci_eq(x, &format!("{gi}-{ii}"))) && (hard_ok || g.items[ii].can_recycle))
            .collect();
        if sel.len() >= g.items.len() {
            return Err(ApiError::User(format!(
                "「{}」の組の全部が選ばれています。組の中で 1 つは残します。",
                g.key
            )));
        }
        for (ii, it) in g.items.iter_mut().enumerate() {
            it.delete = sel.contains(&ii);
        }
        if !sel.is_empty() {
            touched.push(g.clone());
        }
    }
    if touched.is_empty() {
        return Err(ApiError::User(
            "消すものがありません（ごみ箱が使えないものを消さないことにしたときは、ほかのものにチェックを入れてください）。".into(),
        ));
    }
    drop(st);
    // 消すもの（セーブを写すときは、写し先の残すほうも）を遊んでいる途中なら断る
    let guard: Vec<String> = touched
        .iter()
        .flat_map(|g| g.items.iter())
        .filter(|it| it.delete || save_mode == "copy")
        .map(|it| it.path.clone())
        .collect();
    app.assert_not_playing(&guard, "消してください")?;
    let no_recycle = app.args.no_recycle;
    let (log_dir, links_path, save_dir) = (
        app.paths.rename_logs.clone(),
        app.paths.links.clone(),
        app.paths.save_backups.clone(),
    );
    let id = app
        .jobs
        .start(
            "dedupe-delete",
            Box::new(move |ctx| {
                ctx.message("消しています…");
                let remover: &dedupe::Remover = if no_recycle {
                    &dedupe::no_recycle_remove
                } else {
                    &dedupe::default_remove
                };
                let r = dedupe::dedupe_delete(&touched, &log_dir, Some(&links_path), remover, save_mode, Some(&save_dir))
                    .map_err(|e| JobError::Bug(format!("消した記録を書けません: {}", fsx::error_text(&e))))?;
                ctx.keep(r);
                Ok(Value::Null)
            }),
        )
        .map_err(ApiError::User)?;
    Ok(json!({ "id": id }).into())
}

/// 消えたものを組から外し、2 つ未満になった組は外す（一覧の世代も変える）
fn drop_gone(st: &mut DedupeState) {
    for g in st.groups.iter_mut() {
        g.items.retain(|it| Path::new(&it.path).exists());
    }
    st.groups.retain(|g| g.items.len() >= 2);
    st.generation = new_gen();
}

/// 新しい版を取り込んだあと：重なった作品の一覧から、もうないものを外す
pub fn prune_dedupe(app: &App) {
    let mut st = app.dedupe();
    if st.collected {
        drop_gone(&mut st);
    }
}

fn finish_dedupe_delete(app: &App, _: Value, payload: Option<Payload>) -> Result<Value, ApiError> {
    let r = payload
        .and_then(|p| p.0.downcast::<dedupe::DeleteResult>().ok())
        .ok_or_else(|| ApiError::Bug("消した結果がありません".into()))?;
    {
        let mut st = app.dedupe();
        drop_gone(&mut st);
        for it in st.groups.iter_mut().flat_map(|g| g.items.iter_mut()) {
            it.delete = false;
        }
    }
    crate::check::clear_candidates(app);
    // ライブラリの目録からも外し、記録を残したほうへまとめる。セーブを写した残すほうは数え直す
    if !r.log.is_empty() && Path::new(&r.log).exists() {
        match rename::read_log_entries(Path::new(&r.log)) {
            Ok(entries) => {
                let f = |e: &Value, n: &str| e.as_object().and_then(|o| get_ci(o, n)).cloned().unwrap_or(Value::Null);
                let done: Vec<&Value> = entries.iter().filter(|e| truthy(&f(e, "done"))).collect();
                let removed: Vec<(String, String)> = done.iter().map(|e| (ps_string(&f(e, "path")), ps_string(&f(e, "kept")))).collect();
                let mut rescan: Vec<String> = Vec::new();
                for e in &done {
                    let copied = f(e, "savesCopied").as_f64().unwrap_or(0.0);
                    let kept = ps_string(&f(e, "kept"));
                    if copied > 0.0 && !rescan.contains(&kept) {
                        rescan.push(kept);
                    }
                }
                if !removed.is_empty() {
                    crate::library::update_after_changes(app, &[], &removed, &rescan);
                }
            }
            Err(e) => app.log(&format!("消した記録を読めませんでした（ライブラリは「調べ直す」で直ります）\n{e}")),
        }
    }
    let failed: Vec<Value> = r.failed.iter().map(|(n, why)| json!({ "name": n, "reason": why })).collect();
    Ok(json!({
        "done": r.done, "freed": r.freed, "log": r.log, "failed": failed,
        "savesBackedUp": r.saves_backed_up, "savesCopied": r.saves_copied,
        "saveBackupDir": r.save_backup_dir, "saveNotes": r.save_notes,
    }))
}

// 退避したセーブのフォルダを開く。dir（今回の退避先）を渡すとそこを、なければ save-backups を開く
fn post_save_backups_open(app: &App, req: &Req) -> ApiResult {
    open_save_backups(app, &body_text(req, "dir"))?;
    Ok(json!({ "ok": true }).into())
}

/// セーブの退避先（dir。空なら退避先の置き場）をエクスプローラーで開く。退避先の外は断る
pub fn open_save_backups(app: &App, dir: &str) -> Result<(), ApiError> {
    let mut dir = dir.to_string();
    let root = app.paths.save_backups.to_string_lossy().into_owned();
    if !dir.is_empty() {
        if !fsx::path_under_dirs(&dir, std::slice::from_ref(&root)) {
            return Err(ApiError::User("セーブの退避先の中だけ開けます。".into()));
        }
        if !Path::new(&dir).is_dir() {
            return Err(ApiError::User(format!("見つかりません: {dir}")));
        }
    } else {
        std::fs::create_dir_all(&root).map_err(|e| ApiError::Bug(fsx::error_text(&e)))?;
        dir = root;
    }
    crate::winsys::shell_open("explorer.exe", Some(&format!("\"{dir}\"")));
    Ok(())
}

pub fn register(app: &mut App) {
    app.route("POST", "/api/rename/collect", post_rename_collect);
    app.finisher("rename-collect", finish_rename_collect);
    app.route("POST", "/api/rename/search", post_rename_search);
    app.finisher("rename-search", finish_rename_search);
    app.route("POST", "/api/rename/titles", post_rename_titles);
    app.finisher("rename-titles", finish_rename_titles);
    app.route("GET", "/api/rename", get_rename);
    // apply・undo は {id} より先に足す（先に足したものが先に合う）
    app.route("POST", "/api/rename/apply", post_rename_apply);
    app.route("POST", "/api/rename/undo", post_rename_undo);
    app.route("POST", "/api/rename/{id}/code", post_rename_code);
    app.route("POST", "/api/rename/{id}/manual", post_rename_manual);
    app.route("POST", "/api/dedupe/collect", post_dedupe_collect);
    app.finisher("dedupe-collect", finish_dedupe_collect);
    app.route("GET", "/api/dedupe", get_dedupe);
    app.route("POST", "/api/dedupe/delete", post_dedupe_delete);
    app.finisher("dedupe-delete", finish_dedupe_delete);
    app.route("POST", "/api/save-backups/open-folder", post_save_backups_open);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    fn row(code: &str, path: &str, state: &str) -> RenameRow {
        RenameRow::new(
            code,
            path,
            path.rsplit(owned_core::pathsep::SEP).next().unwrap(),
            false,
            "",
            state,
            "inside",
            true,
        )
    }

    #[test]
    fn states_and_search_results() {
        let d = temp_dir("tools-states");
        std::fs::create_dir_all(d.join("RJ01000003 もうある")).unwrap();
        let p = |n: &str| d.join(n).to_string_lossy().into_owned();
        let mut rows = vec![
            row("RJ01000001", &p("a"), "pending"),
            row("rj01000001", &p("b"), "pending"),
            row("RJ01000002", &p("c"), "skip"),
            row("RJ01000003", &p("d"), "pending"),
            row("RJ01000004", &p("e"), "pending"),
            row("", &p("f"), "nocode"),
        ];
        let mut titles = TitleMap::new();
        titles.insert(ci_key("RJ01000001"), "x".into());
        titles.insert(ci_key("RJ01000003"), "もうある".into());
        rename::update_target_states(&mut rows, &titles);
        let states: Vec<&str> = rows.iter().map(|r| r.state.as_str()).collect();
        assert_eq!(states, ["dupcode", "dupcode", "skip", "exists", "notitle", "nocode"]);

        // 検索の結果：ゲームの中の作品名で、整えた作品名が同じものが 1 つだけなら自動で決める
        rows[5].term = "架空の館".into();
        rows[5].from_inner_title = true;
        rows[5].choices = vec![("RJ01000009".into(), String::new())];
        let mut cache = SearchCache::default();
        let hit = |c: &str, t: &str| identify::Hit {
            code: c.into(),
            title: t.into(),
            floor: "maniax".into(),
        };
        cache.set(
            "架空の館",
            SearchEntry {
                ok: true,
                at: "2026-12-12".into(),
                hits: vec![
                    hit("rj01000009", "別"),
                    hit("RJ01000010", "架空の館"),
                    hit("RJ01000010", "架空の館"),
                ],
                v: 2,
            },
        );
        rename::set_search_results(&mut rows, &cache);
        assert_eq!(
            (rows[5].code.as_str(), rows[5].clue.as_str(), rows[5].state.as_str()),
            ("RJ01000010", "search-exact", "pending")
        );
        // 前からある候補（大文字小文字を区別しない）は足さず、検索結果の中の重なりも 1 つにする
        let codes: Vec<&str> = rows[5].choices.iter().map(|(c, _)| c.as_str()).collect();
        assert_eq!(codes, ["RJ01000009", "RJ01000010"]);
    }

    #[test]
    fn search_cache_and_fallback() {
        let d = temp_dir("tools-cache");
        let path = d.join("dlsite-search-cache.json");
        let mut c = SearchCache::default();
        c.set(
            "Abc",
            SearchEntry {
                ok: true,
                at: "2026-12-12".into(),
                hits: vec![],
                v: 1,
            },
        );
        c.set(
            "ok",
            SearchEntry {
                ok: true,
                at: "x".into(),
                hits: vec![],
                v: 2,
            },
        );
        c.set(
            "ABC",
            SearchEntry {
                ok: false,
                at: "y".into(),
                hits: vec![],
                v: 2,
            },
        );
        identify::save_search_cache(&path, &c).unwrap();
        let back = identify::read_search_cache(&path);
        assert_eq!(back.len(), 2);
        assert!(identify::search_needed(&back, "abc"));
        assert!(!identify::search_needed(&back, "OK"));
        assert!(identify::search_needed(&back, "ない"));
        std::fs::write(&path, "{ 壊れた").unwrap();
        assert!(identify::read_search_cache(&path).is_empty());
        assert!(
            std::fs::read_dir(&d)
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().contains(".broken-"))
        );

        // 0 件なら短くした言葉で検索し直す（日本語を含む言葉だけ）
        struct Count(std::sync::Mutex<Vec<String>>);
        impl SearchFetch for Count {
            fn fetch(&self, urls: &[String]) -> Vec<Option<String>> {
                self.0.lock().unwrap().push(urls[0].clone());
                let hit = urls[0].ends_with(&format!("/keyword/{}/", identify::escape_data_string("かくう")));
                urls.iter()
                    .map(|_| {
                        Some(if hit {
                            json!({ "search_result": r#"<dd class="work_name"><a href="/product_id/RJ01000001.html" title="館">x</a></dd>"# }).to_string()
                        } else {
                            r#"{"search_result":""}"#.to_string()
                        })
                    })
                    .collect()
            }
        }
        let f = Count(std::sync::Mutex::new(Vec::new()));
        let r = identify::search_dlsite_with_fallback("かくう ん", &f, 0, &|| false);
        assert!(r.ok);
        assert_eq!((r.used_term.as_str(), r.hits.len()), ("かくう", 2));
        assert_eq!(f.0.lock().unwrap().len(), 2);
        let r = identify::search_dlsite_with_fallback("abc def", &f, 0, &|| false);
        assert!(r.ok && r.hits.is_empty());
        assert_eq!(f.0.lock().unwrap().len(), 3);
    }

    #[test]
    fn store_codes() {
        assert_eq!(
            stores::to_store_code("https://www.dlsite.com/maniax/work/=/product_id/rj01000001.html"),
            "RJ01000001"
        );
        assert_eq!(
            stores::to_store_code("https://store.steampowered.com/agecheck/app/1234560/"),
            "Steam 1234560"
        );
        assert_eq!(stores::to_store_code(" STEAM 5 "), "Steam 5");
        assert_eq!(
            stores::to_store_code("https://www.dmm.co.jp/dc/doujin/-/detail/=/cid=D_123/"),
            "FANZA d_123"
        );
        assert_eq!(stores::to_store_code("https://circle.booth.pm/items/42"), "BOOTH 42");
        assert_eq!(stores::to_store_code("https://www.getchu.com/item/55/"), "Getchu 55");
        assert_eq!(
            stores::to_store_code("https://www.digiket.com/work/show/_data/ID=itm0099/"),
            "DiGiket ITM0099"
        );
        assert_eq!(stores::to_store_code("なにか"), "");
        let m = stores::manual_code(" 店 ", " 題 ");
        assert_eq!(
            (stores::code_prefix(&m), stores::manual_title(&m)),
            ("店".to_string(), "題".to_string())
        );
        assert_eq!(code_label(&m, ""), "（自分で入れた）店 題");
        assert_eq!(code_label("RJ01000001", "館"), "RJ01000001 館");
    }
}
