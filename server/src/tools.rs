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
    Ok(r)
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
    let mut dir = body_text(req, "dir");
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
    Ok(json!({ "ok": true }).into())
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
    use crate::patterns;
    use crate::testutil::temp_dir;

    /// PowerShell のファイルから $script:名前 = '…'（+ でつないだ 2 行目も）を読む
    fn ps_literal(file: &str, var: &str) -> String {
        let text = std::fs::read_to_string(crate::testutil::repo().join(file)).unwrap();
        let head = format!("$script:{var} = '");
        let start = text.find(&head).unwrap_or_else(|| panic!("{var} がありません")) + head.len();
        let rest = &text[start..];
        let end = rest.find('\'').unwrap();
        let mut lit = rest[..end].to_string();
        let after = &rest[end + 1..];
        if let Some(next) = after.strip_prefix(" +").map(str::trim_start).and_then(|s| s.strip_prefix('\'')) {
            lit.push_str(&next[..next.find('\'').unwrap()]);
        }
        lit
    }

    #[test]
    fn patterns_are_copied_from_powershell() {
        for (file, var, copied) in [
            ("owned-dedupe.ps1", "PatchNameRe", patterns::PATCH_NAME),
            ("owned-dedupe.ps1", "SplitArchiveRe", patterns::SPLIT_ARCHIVE),
            ("owned-dedupe.ps1", "EditionRe", patterns::WORK_EDITION),
            ("owned-dedupe.ps1", "TrialRe", patterns::TRIAL),
            ("owned-identify.ps1", "ReadmeNameRe", patterns::README_NAME),
            ("owned-identify.ps1", "ReadmeLabelRe", patterns::README_LABEL),
            ("owned-identify.ps1", "ReadmeDecoRe", patterns::README_DECO),
            ("owned-rename.ps1", "PlainExeRe", patterns::PLAIN_EXE),
        ] {
            assert_eq!(
                ps_literal(file, var),
                copied,
                "{file} の {var} が変わりました。patterns.rs を作り直してください"
            );
        }
        let identify = std::fs::read_to_string(crate::testutil::repo().join("owned-identify.ps1")).unwrap();
        assert!(
            identify.contains(&format!("$s = $s -replace '{}', ' '", patterns::SEARCH_EDITION)),
            "owned-identify.ps1 の New-SearchTerm の式が変わりました。patterns.rs を作り直してください"
        );
    }

    fn row(code: &str, path: &str, state: &str) -> RenameRow {
        RenameRow::new(code, path, path.rsplit('\\').next().unwrap(), false, "", state, "inside", true)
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
        // 前からある候補（大文字小文字を区別しない）は足さず、検索結果の中の重なりはそのまま足す
        assert_eq!(rows[5].choices.len(), 3);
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

#[cfg(test)]
mod ps_diff {
    // 段 6 の部品（owned-dedupe.ps1・owned-identify.ps1・owned-stores.ps1・owned-rename.ps1）に同じものを通して、
    // PowerShell 版と答えが同じかを比べる。powershell.exe（5.1）を使う
    use super::*;
    use crate::testutil::{Lcg, long_temp_dir, run_ps};

    /// 記録の区切り（文字に出てこないもの）
    const SEP: &str = "\u{1}";

    const SCRIPT: &str = r#"param([string]$Root, [string]$In, [string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Web
foreach ($f in 'owned-core', 'owned-identify', 'owned-stores', 'owned-dedupe', 'owned-library', 'owned-rename') { . (Join-Path $Root "$f.ps1") }
$inp = ConvertFrom-Json ([IO.File]::ReadAllText($In, [Text.Encoding]::UTF8))
$SEP = [string][char]1
$names = @(foreach ($n in @($inp.names)) {
  $n = [string]$n
  $t = New-SearchTerm $n $false
  ((Get-WorkNameKey $n), (Get-WorkEdition $n), [int](Test-TrialName $n), [int](Test-PatchName $n), $t, (New-SearchTerm "$n.zip" $true),
    (@(Get-SearchFallbacks $t) -join '|'), (ConvertTo-StoreCode $n), (Get-CodePrefix $n), (Get-ManualTitle $n), (Get-WorkCode $n), (Get-FolderVersion $n)) -join $SEP
})
$versions = @(foreach ($v in @($inp.versions)) { $c = Compare-WorkVersion ([string]$v.a) ([string]$v.b); if ($null -eq $c) { 'null' } else { "$c" } })
$readmes = @(foreach ($x in @($inp.readmes)) { Get-ReadmeTitleFromText ([string]$x) })
$newnames = @(foreach ($x in @($inp.newnames)) { New-RenameName ([string]$x.code) ([string]$x.title) ([string]$x.old) ([bool]$x.archive) ([string]$x.parent) ([int]$x.inner) })
$searches = @(foreach ($x in @($inp.searches)) { [pscustomobject]@{ lines = [string[]]@(ConvertFrom-DLsiteSearch ([string]$x) | ForEach-Object { $_.Code + $SEP + $_.Title }) } })
$urls = @(foreach ($x in @($inp.urls)) { Get-DLsiteSearchUrl 'maniax' ([string]$x) })
$groups = @(foreach ($set in @($inp.groups)) {
  $items = @(foreach ($x in @($set)) {
    $name = [string]$x.name
    [pscustomobject]@{ Path = "C:\g\$name"; Name = $name; IsArchive = [bool]$x.archive; Code = (Get-WorkCode $name); NameKey = (Get-WorkNameKey $name)
      Version = (Get-FolderVersion $name); Modified = ([datetime]'2026-01-01').AddDays([int]$x.day); Size = [long]-1; CanRecycle = $false; Keep = $false; Delete = $false; Saves = $null }
  })
  $gs = @(Get-DuplicateGroups $items)
  foreach ($g in $gs) { Set-DefaultKeep $g }
  [pscustomobject]@{ lines = [string[]]@($gs | ForEach-Object { $g = $_; ($g.Key, $g.How, (@($g.Items | ForEach-Object { "$($_.Name):$([int]$_.Keep):$([int]$_.Delete)" }) -join '|')) -join $SEP }) }
})
$cands = Get-GameCandidates @($inp.unknown.dirs) 3 (New-Object System.Collections.Generic.List[string])
$unknown = @(Get-UnknownTargets $cands @($inp.unknown.exclude) @($inp.unknown.dirs) | ForEach-Object {
  ($_.Path, $_.Code, $_.State, $_.Clue, [int]$_.Auto, (@($_.Choices | ForEach-Object { "$($_.Code)=$($_.Title)" }) -join '|'), $_.Term, [int]$_.FromInnerTitle,
    $_.InnerTitle, (@($_.Exes) -join '|'), (@($_.Readmes) -join '|'), (@($_.Words | ForEach-Object { "$($_.Kind)=$($_.Text)=$($_.Term)" }) -join '|')) -join $SEP
})
$o = [ordered]@{ names = [string[]]$names; versions = [string[]]$versions; readmes = [string[]]$readmes; newnames = [string[]]$newnames; searches = @($searches)
  urls = [string[]]$urls; groups = @($groups); unknown = [string[]]$unknown }
[IO.File]::WriteAllText($Out, (ConvertTo-Json -InputObject $o -Compress -Depth 5), (New-Object Text.UTF8Encoding $false))
"#;

    fn make_text(r: &mut Lcg, parts: &[&str], max: usize) -> String {
        (0..1 + r.next(max)).map(|_| *r.pick(parts)).collect()
    }

    fn strs(v: &Value) -> Vec<String> {
        match v {
            Value::Null => Vec::new(),
            v => items(v).into_iter().map(ps_string).collect(),
        }
    }

    fn sorted(mut v: Vec<String>) -> Vec<String> {
        v.sort();
        v
    }

    fn put(p: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    #[test]
    fn same_as_powershell() {
        let d = long_temp_dir("tools-diff");
        let mut r = Lcg(20261212);

        // 名前（番号・比べる形・版の種類・検索する言葉・お店の番号）
        let parts = [
            "RJ01000001",
            "rj123456",
            " ",
            "  ",
            "[",
            "]",
            "【サークル】",
            "(",
            ")",
            "作品",
            "冒険",
            "の",
            "館",
            "ABC",
            "game",
            "Steam 1234",
            "FANZA d_12",
            "BOOTH 9",
            "Getchu 77",
            "DiGiket ITM0123",
            "Manual:店:題",
            "manual::x",
            " v1.02",
            " Ver.2.1",
            " ver 3",
            "_v1.0a",
            " 1.2.3EA",
            " 23.11.13",
            " Win64",
            " Fixed",
            " early access",
            "製品版",
            "完全版",
            "日本語版",
            "英語版",
            "簡体",
            "English",
            " eng ",
            "trial",
            "Demo",
            "Demonic",
            " patch",
            "Patchwork",
            "翻訳",
            "パッチ",
            "OST",
            "dlc",
            ".part2",
            "１２",
            "ｱｲｳ",
            "Ⅱ",
            "～",
            "：",
            "♥",
            "\u{3000}",
            "x",
            "-",
            "_",
            ".",
            "https://store.steampowered.com/app/1234560/",
            "https://dlsoft.dmm.co.jp/detail/ABC_001/",
            "https://www.dmm.co.jp/dc/?cid=d_9",
            "https://booth.pm/ja/items/42",
            "https://x.booth.pm/items/43",
            "https://www.getchu.com/soft.phtml?a=1&id=55",
            "https://www.digiket.com/work/show/_data/ID=itm0099/",
            "steam 5",
            "d_77",
            "itm0042",
        ];
        let mut names: Vec<String> = (0..500).map(|_| make_text(&mut r, &parts, 5)).collect();
        names.push(String::new());

        // 版の比べ方
        let vers = [
            "",
            "1",
            "1.0",
            "1.0.0",
            "1.02",
            "1.10",
            "1.2a",
            "1.2B",
            "1a.2",
            "2023.11.13",
            "23.11.13",
            "23.02.30",
            "10.2.5",
            "1..2",
            "x",
            "2.0",
            "01.0",
        ];
        let versions: Vec<Value> = (0..300).map(|_| json!({ "a": r.pick(&vers), "b": r.pick(&vers) })).collect();

        // readme の文字
        let lines = [
            "作品名：架空の館",
            "【タイトル】 架空の島",
            "■■ 架空の塔 ■■",
            "=== Readme ===",
            "はじめに",
            "https://example.com",
            "2026/01/02",
            "作品番号 RJ01000001",
            "Title: Fake Game",
            "# 見出し",
            "「架空の森」",
            "",
            "  ",
            "x",
            "12345",
            "★☆★",
            "ゲームタイトル】架空",
            "game title : 英語の題",
            "【架空の街】",
        ];
        let readmes: Vec<String> = (0..120)
            .map(|_| {
                let n = 1 + r.next(6);
                (0..n)
                    .map(|_| *r.pick(&lines))
                    .collect::<Vec<_>>()
                    .join(if r.next(2) == 0 { "\r\n" } else { "\n" })
            })
            .collect();

        // 新しい名前
        let titles = [
            "架空の館",
            "架空の館 Ver2.0",
            "a/b:c*?",
            "  ",
            "(体)",
            "【】 空 ()",
            &"長い名前".repeat(40),
            "x.",
            "空 v1.1",
        ];
        let olds = ["作品A", "作品 v1.02", "包み v2.0.zip", "abc.ZIP", &"古".repeat(70)];
        let codes = ["RJ01000020", "Steam 1", "", "店:名", "a|b"];
        let parents = [r"C:\g", r"C:\g\", &format!(r"C:\{}", "深".repeat(150))];
        let newnames: Vec<Value> = (0..200)
            .map(|_| {
                let old = *r.pick(&olds);
                json!({ "code": r.pick(&codes), "title": r.pick(&titles), "old": old, "archive": old.to_ascii_lowercase().ends_with(".zip"),
                        "parent": r.pick(&parents), "inner": r.pick(&[0usize, 10, 100, 200]) })
            })
            .collect();

        // DLsite の検索の返事
        let item = |c: &str, t: &str| {
            format!(r#"<dd class="work_name"><a href="https://www.dlsite.com/maniax/work/=/product_id/{c}.html" title="{t}">x</a></dd>"#)
        };
        let searches = vec![
            json!({ "search_result": ([item("RJ01000001", "架空 &amp; 館"), item("RJ01000001", "重なり"), item("rj01000002", "小文字"), item("VJ0100003", "&#9829;")].concat()) }).to_string(),
            json!({ "search_result": ((1..9).map(|i| item(&format!("RJ0100000{i}"), "x")).collect::<String>()) }).to_string(),
            json!({ "search_result": "" }).to_string(),
            "壊れた".to_string(),
            "{}".to_string(),
        ];
        let urls = ["架空 の館", "a+b", "x/y?z&", "~._-", "１２", "♥"];

        // 組を作る・残すものを決める
        let gnames = [
            "[RJ01000030] 架空の冒険 v1.02",
            "[RJ01000030] 架空の冒険 v1.10",
            "RJ01000030 架空の冒険 体験",
            "RJ01000030 架空の冒険 trial",
            "架空の冒険",
            "RJ01000030 架空の冒険 English",
            "RJ01000031 架空の冒険",
            "名前だけの作品",
            "名前だけの作品 v2",
            "game",
            "Steam 12 空の島",
            "steam 12 空の島 v1.1",
            "RJ01000032 x.part1",
            "RJ01000032 x.part2",
            "RJ01000030 パッチ",
            "[RJ01000033] 日付 23.11.13",
            "[RJ01000033] 日付 2023.12.01",
            "[RJ01000034] 版なし",
        ];
        let groups: Vec<Value> = (0..150)
            .map(|_| {
                let n = 2 + r.next(5);
                let v: Vec<Value> = (0..n)
                    .map(|_| json!({ "name": r.pick(&gnames), "archive": r.next(3) == 0, "day": r.next(3) }))
                    .collect();
                json!(v)
            })
            .collect();

        // ブックマークにない作品（中の番号・ゲームの中の作品名・readme・exe・steam_appid.txt）
        let g = d.join("ゲーム");
        let sj = |s: &[u8]| s.to_vec();
        put(&g.join("中に番号\\Game.exe"), b"x");
        put(&g.join("中に番号\\readme.txt"), "作品番号 RJ01000020 です".as_bytes());
        put(&g.join("番号ふたつ\\Game.exe"), b"x");
        put(&g.join("番号ふたつ\\a.txt"), b"RJ01000021 RJ01000022");
        put(&g.join("番号ふたつ\\RJ01000023.url"), b"x");
        put(&g.join("ツクール\\Game.exe"), b"x");
        put(
            &g.join("ツクール\\www\\data\\System.json"),
            "{\"gameTitle\":\" 架空の館 v1.2 \"}".as_bytes(),
        );
        put(&g.join("VX\\Game.exe"), b"x");
        put(&g.join("VX\\Game.ini"), &sj(b"[Game]\r\nTitle=\x83\x65\x83\x58\x83\x67\r\n"));
        put(
            &g.join("VX\\Readme.txt"),
            &sj(b"\x8D\xEC\x95\x69\x96\xBC\x81\x46\x83\x65\x83\x58\x83\x67\r\n"),
        );
        put(&g.join("NW\\nw.exe"), b"x");
        put(&g.join("NW\\Sakuhin.exe"), b"x");
        put(
            &g.join("NW\\package.json"),
            "{\"window\":{\"title\":\"架空の窓\"},\"name\":\"pkg\"}".as_bytes(),
        );
        put(&g.join("Unity作品\\Fake.exe"), b"x");
        put(&g.join("Unity作品\\Fake_Data\\app.info"), "会社\n架空の Unity\n".as_bytes());
        put(&g.join("Steam版\\Game.exe"), b"x");
        put(&g.join("Steam版\\steam_appid.txt"), b" 1234560 \r\n");
        put(&g.join("Steam版\\README.md"), "# 架空の Steam\n".as_bytes());
        put(&g.join("包み v1.0.zip"), b"x");
        put(&g.join("[RJ01000024] 番号付き\\Game.exe"), b"x");
        put(&g.join("外した作品\\Game.exe"), b"x");
        let gs = g.to_string_lossy().into_owned();
        let unknown = json!({ "dirs": [gs], "exclude": [format!("{gs}\\外した作品")] });

        let input = json!({
            "names": names, "versions": versions, "readmes": readmes, "newnames": newnames, "searches": searches, "urls": urls,
            "groups": groups, "unknown": unknown,
        });
        let ps = run_ps(SCRIPT, &input);

        for (i, n) in names.iter().enumerate() {
            let t = identify::new_search_term(n, false);
            let got = [
                dedupe::work_name_key(n),
                dedupe::work_edition(n),
                i32::from(dedupe::is_trial_name(n)).to_string(),
                i32::from(dedupe::is_patch_name(n)).to_string(),
                t.clone(),
                identify::new_search_term(&format!("{n}.zip"), true),
                identify::search_fallbacks(&t).join("|"),
                stores::to_store_code(n),
                stores::code_prefix(n),
                stores::manual_title(n),
                identify::work_code(n),
                crate::updates::folder_version(n),
            ]
            .join(SEP);
            assert_eq!(got, ps_string(&ps["names"][i]), "名前 {n:?}");
        }
        for (i, v) in versions.iter().enumerate() {
            let got = dedupe::compare_work_version(&ps_string(&v["a"]), &ps_string(&v["b"])).map_or("null".to_string(), |c| c.to_string());
            assert_eq!(got, ps_string(&ps["versions"][i]), "版 {v}");
        }
        for (i, x) in readmes.iter().enumerate() {
            assert_eq!(identify::readme_title_from_text(x), ps_string(&ps["readmes"][i]), "readme {x:?}");
        }
        for (i, x) in newnames.iter().enumerate() {
            let got = rename::new_rename_name(
                &ps_string(&x["code"]),
                &ps_string(&x["title"]),
                &ps_string(&x["old"]),
                truthy(&x["archive"]),
                &ps_string(&x["parent"]),
                x["inner"].as_u64().unwrap() as usize,
            );
            assert_eq!(got, ps_string(&ps["newnames"][i]), "新しい名前 {x}");
        }
        for (i, x) in searches.iter().enumerate() {
            let got: Vec<String> = identify::parse_dlsite_search(x)
                .iter()
                .map(|(c, t)| format!("{c}{SEP}{t}"))
                .collect();
            assert_eq!(got, strs(&ps["searches"][i]["lines"]), "DLsite の検索 {x}");
        }
        for (i, x) in urls.iter().enumerate() {
            assert_eq!(
                identify::dlsite_search_url("maniax", x),
                ps_string(&ps["urls"][i]),
                "検索の URL {x}"
            );
        }
        for (i, set) in groups.iter().enumerate() {
            let its: Vec<DedupeItem> = items(set)
                .into_iter()
                .map(|x| {
                    let name = ps_string(&x["name"]);
                    let day = x["day"].as_u64().unwrap();
                    DedupeItem {
                        path: format!(r"C:\g\{name}"),
                        code: identify::work_code(&name),
                        name_key: dedupe::work_name_key(&name),
                        version: crate::updates::folder_version(&name),
                        modified: Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_767_225_600 + day * 86_400)),
                        name,
                        is_archive: truthy(&x["archive"]),
                        size: -1,
                        can_recycle: false,
                        keep: false,
                        delete: false,
                        saves: None,
                    }
                })
                .collect();
            let mut gs = dedupe::duplicate_groups(its);
            for g in gs.iter_mut() {
                dedupe::set_default_keep(g);
            }
            let got: Vec<String> = gs
                .iter()
                .map(|g| {
                    let its: Vec<String> = g
                        .items
                        .iter()
                        .map(|it| format!("{}:{}:{}", it.name, i32::from(it.keep), i32::from(it.delete)))
                        .collect();
                    [g.key.as_str(), &g.how, &its.join("|")].join(SEP)
                })
                .collect();
            assert_eq!(got, strs(&ps["groups"][i]["lines"]), "組 {set}");
        }
        let (cands, _) = owned::game_candidates(std::slice::from_ref(&gs), 3).unwrap();
        let got: Vec<String> = rename::unknown_targets(&cands.list, &strs(&unknown["exclude"]), std::slice::from_ref(&gs), &|_, _| {})
            .iter()
            .map(|t| {
                let choices: Vec<String> = t.choices.iter().map(|(c, ti)| format!("{c}={ti}")).collect();
                let words: Vec<String> = t.words.iter().map(|w| format!("{}={}={}", w.kind, w.text, w.term)).collect();
                [
                    t.path.as_str(),
                    &t.code,
                    &t.state,
                    &t.clue,
                    &i32::from(t.auto).to_string(),
                    &choices.join("|"),
                    &t.term,
                    &i32::from(t.from_inner_title).to_string(),
                    &t.inner_title,
                    &t.exes.join("|"),
                    &t.readmes.join("|"),
                    &words.join("|"),
                ]
                .join(SEP)
            })
            .collect();
        // 並びは PowerShell 版では @{} の順で決まらないので、並べ替えて比べる
        assert_eq!(sorted(got.clone()), sorted(strs(&ps["unknown"])), "ブックマークにない作品");
        println!(
            "PowerShell と同じ：名前 {} 件・版 {} 組・readme {} 件・新しい名前 {} 件・検索の返事 {} 件・組 {} 回・ブックマークにない作品 {} 件",
            names.len(),
            versions.len(),
            readmes.len(),
            newnames.len(),
            searches.len() + urls.len(),
            groups.len(),
            got.len()
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
