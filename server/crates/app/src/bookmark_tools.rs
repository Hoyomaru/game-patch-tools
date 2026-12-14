// ブックマークを書き換える道順（owned-web-tools.ps1 の後半）：まとめて追加（/api/bulk-add/*）・AS で見つかった作品をまとめる（/api/as-move/*）・
// バックアップから戻す（/api/backups/*）。部品は owned-core.ps1 の Add-BookmarksToFolder・Move-BookmarksToSubfolder・New-BookmarkOpUrls・
// Read-WishlistFromText。下見はサーバーのメモリに持つ（起動し直したら下見からやり直す）。
// 戻すのは裏の処理「restore」。Edge のブックマークは、Edge が全部終わるのを待ってから戻す（edge_restore.rs）

use crate::bookmark_file::{self, escape_data_string, folder_nodes, ps_compact_json};
use crate::check::{self, WriteResult, results_reply};
use crate::fsx;
use crate::jobs::{JobCtx, JobError, JobId, JobResult, Payload};
use crate::owned;
use crate::server::{ApiError, ApiResult, App, Req};
use crate::settings::{self, is_bookmarks_file, read_json};
use crate::title::{ci_eq, ci_is_match, ci_key, ci_regex, find_code};
use crate::updates::{body_get, body_text};
use crate::values::{get_ci, get_ci_mut, items, ps_sort, ps_string, strict_bool, truthy};
use crate::wishlist::{Wish, read_wishlist};
use chrono::{Local, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

const NO_TITLE: &str = "(タイトル不明)";

static DLSITE_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"dlsite\.com"));
static BARE_CODE_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"^(?:RJ|VJ|BJ|RE)\d+$"));
static BACKUP_AT_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(\d{8})-(\d{6})(?:-(\d+))?").unwrap());
static BACKUP_BROWSER_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^Bookmarks-([^-]+)-").unwrap());
static BACKUP_FROM_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"^bookmarks-(edge|chrome)-"));

// ---------- Bookmarks ファイルの部品 ----------

fn field<'a>(node: &'a Value, name: &str) -> Option<&'a Value> {
    node.as_object().and_then(|o| get_ci(o, name))
}

fn text_of(node: &Value, name: &str) -> String {
    field(node, name).map(ps_string).unwrap_or_default()
}

fn is_type(node: &Value, want: &str) -> bool {
    ci_eq(&text_of(node, "type"), want)
}

/// @($node.children)（なければ空）
fn children_of(node: &Value) -> Vec<&Value> {
    field(node, "children").map(items).unwrap_or_default()
}

/// [long]::TryParse("$($x.id)")（前後の空白と + / - を受ける）
fn id_number(node: &Value) -> Option<i64> {
    let s = text_of(node, "id");
    let t = s.trim_matches(|c: char| matches!(c, '\t' | '\n' | '\u{B}' | '\u{C}' | '\r' | ' '));
    t.parse::<i64>().ok()
}

/// Chrome / Edge の時刻（1601-01-01 からのマイクロ秒）
fn chrome_time() -> String {
    let since_unix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    (since_unix.as_micros() + 11_644_473_600_000_000).to_string()
}

/// [guid]::NewGuid().ToString()（版 4 の形）
fn new_guid() -> String {
    let mut b = crate::web::random_bytes::<16>();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = crate::web::hex(&b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// 道順（「ブックマーク バー / 架空の棚」）に一致する最初のフォルダの場所（ルートの鍵と、children の番号の並び）
fn first_folder(json: &Value, folder: &str) -> Option<(String, Vec<usize>)> {
    fn find(node: &Value, target: &Value, path: &mut Vec<usize>) -> bool {
        if std::ptr::eq(node, target) {
            return true;
        }
        if let Some(Value::Array(a)) = field(node, "children") {
            for (i, c) in a.iter().enumerate() {
                path.push(i);
                if find(c, target, path) {
                    return true;
                }
                path.pop();
            }
        }
        false
    }
    let target = *folder_nodes(json, folder).first()?;
    for (k, r) in field(json, "roots")?.as_object()? {
        let mut path = Vec::new();
        if find(r, target, &mut path) {
            return Some((k.clone(), path));
        }
    }
    None
}

fn node_mut<'a>(json: &'a mut Value, root: &str, path: &[usize]) -> &'a mut Value {
    let mut n = json
        .as_object_mut()
        .and_then(|o| get_ci_mut(o, "roots"))
        .and_then(Value::as_object_mut)
        .and_then(|r| r.get_mut(root))
        .expect("first_folder で見つけた");
    for &i in path {
        n = n
            .as_object_mut()
            .and_then(|o| get_ci_mut(o, "children"))
            .and_then(Value::as_array_mut)
            .and_then(|a| a.get_mut(i))
            .expect("first_folder で見つけた");
    }
    n
}

/// $x.children = @(@($x.children) + $more | Where-Object { $null -ne $_ })
fn append_children(node: &mut Value, more: Vec<Value>) {
    let Some(o) = node.as_object_mut() else { return };
    let old = match get_ci_mut(o, "children").map(std::mem::take) {
        Some(Value::Array(a)) => a,
        Some(Value::Null) | None => Vec::new(),
        Some(other) => vec![other],
    };
    let list: Vec<Value> = old.into_iter().chain(more).filter(|v| !v.is_null()).collect();
    match get_ci_mut(o, "children") {
        Some(c) => *c = Value::Array(list),
        None => {
            o.insert("children".into(), Value::Array(list));
        }
    }
}

fn read_bookmarks(path: &Path) -> Result<(PathBuf, Value), String> {
    if !path.exists() {
        return Err(format!("ブックマークのファイルが見つかりません: {}", path.display()));
    }
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let json = read_json(&full).map_err(|e| format!("ブックマークのファイルを読めません（{}）: {e}", full.display()))?;
    Ok((full, json))
}

fn backup_and_save(full: &Path, json: &mut Value, backup_dir: &Path) -> Result<PathBuf, String> {
    let backup = bookmark_file::backup_file(full, backup_dir, "").map_err(|e| format!("ブックマークのバックアップを取れません: {e}"))?;
    bookmark_file::save_json(full, json).map_err(|e| format!("ブックマークを書き換えられません（{}）: {e}", full.display()))?;
    Ok(backup)
}

/// 作品のブックマークの名前（作品名。なければ番号）
fn bookmark_name(w: &Wish) -> String {
    if !w.title.is_empty() && w.title != NO_TITLE {
        w.title.clone()
    } else {
        w.code.clone()
    }
}

pub struct Added {
    /// 足したブックマークの名前
    pub added: Vec<String>,
    /// フォルダ（サブフォルダ含む）にもうあった数
    pub skipped: usize,
    pub backup: Option<PathBuf>,
}

/// フォルダに作品のブックマークを足す（Add-BookmarksToFolder）。フォルダの中（サブフォルダ含む）にもうある作品は足さない
pub fn add_to_folder(path: &Path, folder: &str, wishes: &[Wish], backup_dir: &Path, dry_run: bool) -> Result<Added, String> {
    let (full, mut json) = read_bookmarks(path)?;
    let Some((root, at)) = first_folder(&json, folder) else {
        return Err(format!("ブックマークのフォルダが見つかりません: {folder}"));
    };
    // すでにフォルダにある番号と、全体で使われている最大の id を調べる（フォルダは id で見分ける）
    let target_id = text_of(node_mut(&mut json, &root, &at), "id");
    let mut have: HashSet<String> = HashSet::new();
    let mut max: i64 = 0;
    fn scan(node: &Value, in_target: bool, target_id: &str, have: &mut HashSet<String>, max: &mut i64) {
        for c in children_of(node) {
            if let Some(n) = id_number(c)
                && n > *max
            {
                *max = n;
            }
            let inside = in_target || (is_type(c, "folder") && ci_eq(&text_of(c, "id"), target_id));
            if inside
                && is_type(c, "url")
                && let Some(code) = find_code(&text_of(c, "url"))
            {
                have.insert(code);
            }
            if is_type(c, "folder") {
                scan(c, inside, target_id, have, max);
            }
        }
    }
    for r in field(&json, "roots")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|o| o.values())
    {
        if r.is_object() {
            if let Some(n) = id_number(r)
                && n > max
            {
                max = n;
            }
            scan(r, false, &target_id, &mut have, &mut max);
        }
    }
    let mut added = Vec::new();
    let mut nodes = Vec::new();
    let mut skipped = 0;
    let now = chrome_time();
    for w in wishes {
        let code = w.code.to_uppercase();
        if have.contains(&code) {
            skipped += 1;
            continue;
        }
        have.insert(code);
        max += 1;
        let name = bookmark_name(w);
        nodes.push(json!({
            "date_added": now, "date_last_used": "0", "guid": new_guid(),
            "id": max.to_string(), "name": name, "type": "url", "url": w.url,
        }));
        added.push(name);
    }
    if dry_run || added.is_empty() {
        return Ok(Added {
            added,
            skipped,
            backup: None,
        });
    }
    append_children(node_mut(&mut json, &root, &at), nodes);
    let backup = backup_and_save(&full, &mut json, backup_dir)?;
    Ok(Added {
        added,
        skipped,
        backup: Some(backup),
    })
}

pub struct Moved {
    /// 移したブックマークの名前
    pub moved: Vec<String>,
    /// サブフォルダを作ったか
    pub created: bool,
    pub backup: Option<PathBuf>,
}

/// フォルダの中にある、codes の作品のブックマークを、その直下のサブフォルダ sub へ移す（Move-BookmarksToSubfolder。なければ作る）。
/// すでに sub の中にあるものはそのまま。DLsite 以外のブックマークやフォルダには触れない
pub fn move_to_subfolder(
    path: &Path,
    folder: &str,
    sub: &str,
    codes: &[String],
    backup_dir: &Path,
    dry_run: bool,
) -> Result<Moved, String> {
    if sub.trim().is_empty() {
        return Err("移す先のフォルダ名が空です。".into());
    }
    let code_set: HashSet<String> = codes.iter().map(|c| c.to_uppercase()).collect();
    let (full, mut json) = read_bookmarks(path)?;
    let Some((root, at)) = first_folder(&json, folder) else {
        return Err(format!("ブックマークのフォルダが見つかりません: {folder}"));
    };
    let find_sub = |target: &Value| {
        children_of(target)
            .iter()
            .position(|c| is_type(c, "folder") && ci_eq(&text_of(c, "name"), sub))
    };
    let sub_at = find_sub(node_mut(&mut json, &root, &at));
    // 移す先のサブフォルダ（なければ作る。id は全体の最大の次）
    let mut new_sub = None;
    if sub_at.is_none() {
        fn scan_id(node: &Value, max: &mut i64) {
            if let Some(n) = id_number(node)
                && n > *max
            {
                *max = n;
            }
            for c in children_of(node) {
                if !c.is_null() {
                    scan_id(c, max);
                }
            }
        }
        let mut max = 0;
        for r in field(&json, "roots")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|o| o.values())
        {
            if r.is_object() {
                scan_id(r, &mut max);
            }
        }
        let now = chrome_time();
        new_sub = Some(json!({
            "children": [], "date_added": now, "date_last_used": "0", "date_modified": now,
            "guid": new_guid(), "id": (max + 1).to_string(), "name": sub, "type": "folder",
        }));
    }
    // サブフォルダにもうある作品
    let mut have: HashSet<String> = HashSet::new();
    {
        let target = node_mut(&mut json, &root, &at);
        let sub_node: &Value = match sub_at {
            Some(i) => children_of(target)[i],
            None => new_sub.as_ref().expect("作った"),
        };
        for c in children_of(sub_node) {
            if is_type(c, "url")
                && let Some(code) = find_code(&text_of(c, "url"))
            {
                have.insert(code);
            }
        }
    }
    // フォルダの中（サブフォルダの中は除く）から、対象の作品のブックマークを抜き出す
    fn pull(node: &mut Value, skip: Option<usize>, set: &HashSet<String>, have: &mut HashSet<String>, moved: &mut Vec<Value>) {
        let Some(children) = node.as_object_mut().and_then(|o| get_ci_mut(o, "children")) else {
            return;
        };
        if children.is_null() {
            return;
        }
        let list = match std::mem::take(children) {
            Value::Array(a) => a,
            other => vec![other],
        };
        let mut keep = Vec::with_capacity(list.len());
        for (i, mut c) in list.into_iter().enumerate() {
            if is_type(&c, "url") {
                let url = text_of(&c, "url");
                if ci_is_match(&DLSITE_RE, &url)
                    && let Some(code) = find_code(&url)
                    && set.contains(&code)
                    && !have.contains(&code)
                {
                    // サブフォルダにもうある作品（同じ作品のブックマークが 2 つある）は、移さずにそのまま残す
                    have.insert(code);
                    moved.push(c);
                    continue;
                }
            }
            if is_type(&c, "folder") && skip != Some(i) {
                pull(&mut c, None, set, have, moved);
            }
            keep.push(c);
        }
        *children = Value::Array(keep);
    }
    let mut moved = Vec::new();
    pull(node_mut(&mut json, &root, &at), sub_at, &code_set, &mut have, &mut moved);
    let names: Vec<String> = moved.iter().map(|m| text_of(m, "name")).collect();
    let created = new_sub.is_some();
    if dry_run || moved.is_empty() {
        return Ok(Moved {
            moved: names,
            created,
            backup: None,
        });
    }
    let target = node_mut(&mut json, &root, &at);
    match new_sub {
        Some(mut s) => {
            append_children(&mut s, moved);
            append_children(target, vec![s]);
        }
        None => {
            // 抜き出してもフォルダの並びは変わらないので、もう一度探せば同じサブフォルダ
            let i = find_sub(target).expect("サブフォルダはある");
            let arr = target
                .as_object_mut()
                .and_then(|o| get_ci_mut(o, "children"))
                .and_then(Value::as_array_mut)
                .expect("children は並び");
            append_children(&mut arr[i], moved);
        }
    }
    let backup = backup_and_save(&full, &mut json, backup_dir)?;
    Ok(Moved {
        moved: names,
        created,
        backup: Some(backup),
    })
}

/// 足す作品（拡張機能に渡す形）
pub struct OpItem {
    pub code: String,
    pub title: String,
    pub url: String,
}

/// 拡張機能に渡す URL を作る（New-BookmarkOpUrls の add と move）。1 本が max_len を超えるなら、items（move は codes）を分けて何本かにする
pub fn op_urls(op: &str, folder: &str, root: i64, codes: &[String], add: &[OpItem], sub: &str, max_len: usize) -> Vec<String> {
    let list: Vec<Value> = if op == "add" {
        add.iter()
            .map(|it| json!({ "code": it.code, "title": it.title, "url": it.url }))
            .collect()
    } else {
        codes.iter().filter(|c| !c.is_empty()).map(|c| json!(c)).collect()
    };
    let make = |part: &[Value]| {
        let (c, i) = if op == "add" {
            (vec![], part.to_vec())
        } else {
            (part.to_vec(), vec![])
        };
        let o = json!({ "v": 1, "op": op, "folder": folder, "root": root, "codes": c, "items": i, "sub": sub });
        format!(
            "https://www.dlsite.com/maniax/#gpt-bookmarks={}",
            escape_data_string(&ps_compact_json(&o))
        )
    };
    let mut urls = Vec::new();
    let mut cur: Vec<Value> = Vec::new();
    for x in list {
        cur.push(x.clone());
        if cur.len() > 1 && make(&cur).len() > max_len {
            cur.pop();
            urls.push(make(&cur));
            cur = vec![x];
        }
    }
    if !cur.is_empty() || urls.is_empty() {
        urls.push(make(&cur));
    }
    urls
}

/// 文字列（URL の羅列、Session Buddy のテキストなど）から DLsite の作品を取り出す（Read-WishlistFromText。一時ファイルに書いて読む）
pub fn read_wishlist_from_text(text: &str) -> Result<Vec<Wish>, String> {
    let tmp = std::env::temp_dir().join(format!("owned-paste-{}.txt", new_guid()));
    std::fs::write(&tmp, text).map_err(|e| fsx::error_text(&e))?;
    let r = read_wishlist(&[tmp.to_string_lossy().into_owned()], "");
    let _ = std::fs::remove_file(&tmp);
    r
}

// ---------- 書き込み先と書き換え ----------

/// 書き込み先：気になるリストの Bookmarks ファイルが 1 つならそれ、複数なら target（その中にあるもの）
fn resolve_target(app: &App, target: &str) -> Result<String, ApiError> {
    let files = check::bookmark_sources(&settings::current(app)?);
    if files.is_empty() {
        return Err(ApiError::User(
            "気になるリストに、ブラウザ（Chrome / Edge）のブックマークを足してください。".into(),
        ));
    }
    if !target.is_empty() {
        return files
            .into_iter()
            .find(|f| ci_eq(f, target))
            .ok_or_else(|| ApiError::User("その書き込み先は、気になるリストのブックマークではありません。".into()));
    }
    if files.len() == 1 {
        return Ok(files[0].clone());
    }
    Err(ApiError::User("ブックマークが複数あるので、書き込み先を選んでください。".into()))
}

/// 1 つのファイルへの書き換え（Invoke-BookmarkWrite。消すと同じ決まり）。direct は直接書き換える処理（数とバックアップを返す）
fn bookmark_write(
    app: &App,
    file: &str,
    folder: &str,
    edge_urls: Vec<String>,
    direct: impl FnOnce() -> Result<(usize, Option<PathBuf>), String>,
) -> Result<WriteResult, ApiError> {
    let s = settings::current(app)?;
    let p = Path::new(file);
    let profile = bookmark_file::edge_profile_dir(file);
    if !profile.is_empty() {
        if !s.extension_ready {
            let dir = app.paths.extension.to_string_lossy().into_owned();
            return Ok(WriteResult::NeedExtension {
                file: file.to_string(),
                extension_dir: dir,
            });
        }
        return check::new_op(app, p, profile, edge_urls, folder);
    }
    if bookmark_file::is_synced(p) {
        return Ok(WriteResult::Skipped {
            file: file.to_string(),
            reason: check::SYNCED_OTHER_BROWSER.into(),
        });
    }
    let running = if app.args.skip_browser_check {
        Vec::new()
    } else {
        bookmark_file::running_browsers(p)
    };
    if !running.is_empty() {
        return Ok(WriteResult::BrowserRunning {
            file: file.to_string(),
            browsers: running,
        });
    }
    let (count, backup) = direct().map_err(ApiError::User)?;
    let backup = backup.map(|b| b.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(WriteResult::Done {
        file: file.to_string(),
        removed: None,
        count: Some(count),
        backup,
    })
}

/// 下見（id → 何をするか）。鍵は大文字小文字を区別しない
#[derive(Default)]
pub struct Plans(HashMap<String, Plan>);

pub struct Plan {
    file: String,
    folder: String,
    what: PlanWhat,
}

enum PlanWhat {
    Add(Vec<Wish>),
    Move { codes: Vec<String>, sub: String },
}

fn new_plan_id() -> String {
    crate::web::hex(&crate::web::random_bytes::<6>())
}

fn no_plan() -> ApiError {
    ApiError::User("その下見はもうありません。もう一度、下見からやり直してください。".into())
}

/// 書き換えが済んだ（か拡張機能に渡した）ら、下見を捨てる
fn drop_plan_if_done(app: &App, id: &str, r: &WriteResult) {
    if r.handed_over() {
        app.plans().0.remove(&ci_key(id));
    }
}

// ---------- まとめて追加 ----------

struct BulkOutput {
    file: String,
    items: Vec<Wish>,
    added: usize,
    skipped: usize,
    owned: usize,
    no_title: usize,
    title_failed: usize,
    title_error: String,
    missing: Vec<String>,
}

/// まとめて追加の下見に渡すもの
#[derive(Debug, Clone, Default)]
pub struct BulkAdd {
    /// 貼り付けた文（DLsite の作品 URL を含む）
    pub text: String,
    /// 作品名がわからないものを DLsite に尋ねる（送るのは RJ 番号だけ）
    pub fetch_titles: bool,
    /// 持っている作品は足さない
    pub skip_owned: bool,
    /// 書き込み先（ブックマークが 1 つなら空でよい）
    pub target: String,
}

fn post_bulk_preview(app: &App, req: &Req) -> ApiResult {
    let s = settings::current(app)?;
    if s.bookmark_folder.is_empty() {
        return Err(no_folder_to_add());
    }
    let target = resolve_target(app, &body_text(req, "target"))?;
    let b = BulkAdd {
        text: body_text(req, "text"),
        fetch_titles: strict_bool(body_get(req, "fetchTitles"), "fetchTitles", Some(false))?,
        skip_owned: strict_bool(body_get(req, "skipOwned"), "skipOwned", Some(false))?,
        target,
    };
    let id = start_bulk_preview(app, &b)?;
    Ok(json!({ "id": id }).into())
}

fn no_folder_to_add() -> ApiError {
    ApiError::User("先に設定で「ブックマークのフォルダ」（追加先）を選んでください。".into())
}

/// まとめて追加の下見（裏の処理 bulk-preview の結果）。plan_id を bulk_apply に渡すと足す
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkPreview {
    pub plan_id: String,
    /// 追加先のフォルダ
    pub folder: String,
    pub added: usize,
    /// フォルダにすでにあるので足さない数
    pub skipped_in_folder: usize,
    /// 持っているので足さない数
    pub owned: usize,
    /// 作品名がわからず、番号を名前にする数
    pub no_title: usize,
    pub title_failed: usize,
    pub title_error: String,
    pub missing_dirs: Vec<String>,
}

impl JobResult for BulkPreview {}

/// まとめて追加の下見をする裏の処理を始める。答えは処理の id（結果は BulkPreview）
pub fn start_bulk_preview(app: &App, b: &BulkAdd) -> Result<JobId<BulkPreview>, ApiError> {
    let s = settings::current(app)?;
    if s.bookmark_folder.is_empty() {
        return Err(no_folder_to_add());
    }
    let file = resolve_target(app, &b.target)?;
    let (text, fetch_titles, skip_owned) = (b.text.clone(), b.fetch_titles, b.skip_owned);
    let fake = crate::tools::read_fake_dlsite(app)?;
    // 照らし合わせで集めた候補が今の設定のものなら使い回す（空なら集め直す）
    let cands = check::cached_candidates(app, &s).filter(|c| !c.is_empty());
    let links_path = app.paths.links.clone();
    let backup_dir = app.paths.backups.clone();
    let folder = s.bookmark_folder.clone();
    let id = app
        .jobs
        .start_for(
            "bulk-preview",
            Box::new(move |ctx| {
                let mut items = read_wishlist_from_text(&text)?;
                if items.is_empty() {
                    return Err(JobError::User("DLsite の作品URL（RJ番号入り）が見つかりませんでした。".into()));
                }
                let (mut title_failed, mut title_error) = (0, String::new());
                if fetch_titles {
                    let need: Vec<String> = items.iter().filter(|w| w.title.is_empty()).map(|w| w.code.clone()).collect();
                    if !need.is_empty() {
                        ctx.message(format!("作品名を取っています…（送るのは RJ 番号だけ・{} 件）", need.len()));
                        let titles: HashMap<String, String> = match &fake {
                            Some(f) => need
                                .iter()
                                .filter_map(|c| get_ci(&f.titles, c).filter(|v| truthy(v)).map(|v| (ci_key(c), ps_string(v))))
                                .collect(),
                            None => {
                                let t = crate::stores::dlsite_titles(&need);
                                title_failed = t.failed;
                                title_error = t.last_error;
                                t.titles
                            }
                        };
                        for w in items.iter_mut().filter(|w| w.title.is_empty()) {
                            if let Some(t) = titles.get(&ci_key(&w.code)).filter(|t| !t.is_empty()) {
                                w.title = t.clone();
                            }
                        }
                    }
                }
                let (mut owned_n, mut missing) = (0, Vec::new());
                if skip_owned && !s.game_dirs.is_empty() {
                    ctx.message("ゲームフォルダと照らし合わせています…");
                    missing = s.game_dirs.iter().filter(|d| !Path::new(d).exists()).cloned().collect();
                    let cands = match cands {
                        Some(c) => c,
                        None => std::sync::Arc::new(owned::game_candidates(&s.game_dirs, s.depth)?.0),
                    };
                    let links = owned::read_links(&links_path);
                    let owned: HashSet<String> = owned::compare_owned(&items, &cands, s.threshold, Some(&links))
                        .into_iter()
                        .filter(|r| r.status == "owned")
                        .map(|r| ci_key(&r.code))
                        .collect();
                    owned_n = owned.len();
                    items.retain(|w| !owned.contains(&ci_key(&w.code)));
                }
                let plan = add_to_folder(Path::new(&file), &folder, &items, &backup_dir, true)?;
                let no_title = plan.added.iter().filter(|n| ci_is_match(&BARE_CODE_RE, n)).count();
                ctx.keep(BulkOutput {
                    file,
                    items,
                    added: plan.added.len(),
                    skipped: plan.skipped,
                    owned: owned_n,
                    no_title,
                    title_failed,
                    title_error,
                    missing,
                });
                Ok(Value::Null)
            }),
        )
        .map_err(ApiError::User)?;
    Ok(id)
}

fn finish_bulk_preview(app: &App, _: Value, payload: Option<Payload>) -> Result<Value, ApiError> {
    let out = payload
        .and_then(|p| p.0.downcast::<BulkOutput>().ok())
        .ok_or_else(|| ApiError::Bug("まとめて追加の下見の結果がありません".into()))?;
    let s = settings::current(app)?;
    let plan_id = new_plan_id();
    app.plans().0.insert(
        ci_key(&plan_id),
        Plan {
            file: out.file,
            folder: s.bookmark_folder.clone(),
            what: PlanWhat::Add(out.items),
        },
    );
    Ok(BulkPreview {
        plan_id,
        folder: s.bookmark_folder,
        added: out.added,
        skipped_in_folder: out.skipped,
        owned: out.owned,
        no_title: out.no_title,
        title_failed: out.title_failed,
        title_error: out.title_error,
        missing_dirs: out.missing,
    }
    .into_value())
}

fn post_bulk_apply(app: &App, req: &Req) -> ApiResult {
    results_reply(bulk_apply(app, &body_text(req, "planId"))?)
}

/// まとめて追加の下見（plan_id）のとおりに足す
pub fn bulk_apply(app: &App, id: &str) -> Result<Vec<WriteResult>, ApiError> {
    let (file, folder, wishes) = match app.plans().0.get(&ci_key(id)) {
        Some(Plan {
            file,
            folder,
            what: PlanWhat::Add(w),
        }) => (file.clone(), folder.clone(), w.clone()),
        _ => return Err(no_plan()),
    };
    let send: Vec<OpItem> = wishes
        .iter()
        .map(|w| OpItem {
            code: w.code.clone(),
            title: bookmark_name(w),
            url: w.url.clone(),
        })
        .collect();
    let p = Path::new(&file);
    let urls = op_urls("add", &folder, bookmark_file::root_index(p, &folder), &[], &send, "", 30000);
    let backups = app.paths.backups.clone();
    let r = bookmark_write(app, &file, &folder, urls, || {
        let x = add_to_folder(p, &folder, &wishes, &backups, false)?;
        Ok((x.added.len(), x.backup))
    })?;
    drop_plan_if_done(app, id, &r);
    Ok(vec![r])
}

// ---------- AS で見つかった作品をまとめる ----------

/// AS で見つかった作品をまとめる下見の答え
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovePreview {
    pub plan_id: String,
    /// ブックマークのフォルダ（この中にサブフォルダを作る）
    pub folder: String,
    /// まとめる先のサブフォルダ
    pub name: String,
    /// 移す数
    pub moved: usize,
    /// サブフォルダを新しく作る
    pub created: bool,
    /// 「見送り」の印を付けたので移さない数
    pub skipped_mark: usize,
}

fn post_as_move_preview(app: &App, req: &Req) -> ApiResult {
    Ok(json!(as_move_preview(app, &body_text(req, "name"), &body_text(req, "target"))?).into())
}

/// 「持っていない作品を AS で検索」で見つかった作品を、ブックマークのフォルダの中のサブフォルダ（name）へ移す下見（変えない）
pub fn as_move_preview(app: &App, name: &str, target: &str) -> Result<MovePreview, ApiError> {
    let s = settings::current(app)?;
    let results = check::results(app).filter(|r| !r.is_empty());
    let Some(results) = results else {
        return Err(ApiError::User("先に「照らし合わせる」を押してください。".into()));
    };
    if s.bookmark_folder.is_empty() {
        return Err(ApiError::User(
            "先に設定で「ブックマークのフォルダ」を選んでください（その中にサブフォルダを作ります）。".into(),
        ));
    }
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::User("まとめる先のフォルダ名を入れてください。".into()));
    }
    let file = resolve_target(app, target)?;
    let info = crate::updates::as_info_for_check(app);
    // 持っている作品は消す対象なので除く。「見送り」の印を付けた作品も除く
    let rows: Vec<_> = results
        .iter()
        .filter(|r| !ci_eq(r.status, "owned") && info.get(&r.code).is_some_and(|i| i.found))
        .collect();
    let skip_n = rows
        .iter()
        .filter(|r| info.get(&r.code).is_some_and(|i| i.mark == "見送り"))
        .count();
    let codes: Vec<String> = rows
        .iter()
        .filter(|r| info.get(&r.code).is_some_and(|i| i.mark != "見送り"))
        .map(|r| r.code.clone())
        .collect();
    if codes.is_empty() {
        return Err(ApiError::User("まとめる作品がありません（AS で見つかった「持っていない」「たぶん」の作品がありません。AS の結果を読み込んだか確かめてください）。".into()));
    }
    let plan = move_to_subfolder(Path::new(&file), &s.bookmark_folder, &name, &codes, &app.paths.backups, true).map_err(ApiError::User)?;
    if plan.moved.is_empty() {
        return Err(ApiError::User(format!(
            "まとめるものはありません（どれもすでに「{name}」の中にあります）。"
        )));
    }
    let plan_id = new_plan_id();
    app.plans().0.insert(
        ci_key(&plan_id),
        Plan {
            file,
            folder: s.bookmark_folder.clone(),
            what: PlanWhat::Move { codes, sub: name.clone() },
        },
    );
    Ok(MovePreview {
        plan_id,
        folder: s.bookmark_folder.clone(),
        name,
        moved: plan.moved.len(),
        created: plan.created,
        skipped_mark: skip_n,
    })
}

fn post_as_move_apply(app: &App, req: &Req) -> ApiResult {
    results_reply(as_move_apply(app, &body_text(req, "planId"))?)
}

/// まとめる下見（plan_id）のとおりに移す
pub fn as_move_apply(app: &App, id: &str) -> Result<Vec<WriteResult>, ApiError> {
    let (file, folder, codes, sub) = match app.plans().0.get(&ci_key(id)) {
        Some(Plan {
            file,
            folder,
            what: PlanWhat::Move { codes, sub },
        }) => (file.clone(), folder.clone(), codes.clone(), sub.clone()),
        _ => return Err(no_plan()),
    };
    let p = Path::new(&file);
    let urls = op_urls("move", &folder, bookmark_file::root_index(p, &folder), &codes, &[], &sub, 30000);
    let backups = app.paths.backups.clone();
    let r = bookmark_write(app, &file, &folder, urls, || {
        let x = move_to_subfolder(p, &folder, &sub, &codes, &backups, false)?;
        Ok((x.moved.len(), x.backup))
    })?;
    drop_plan_if_done(app, id, &r);
    Ok(vec![r])
}

// ---------- バックアップから戻す ----------

/// ブックマークの画面に渡すもの（GET /api/backups の中身）
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BackupsView {
    /// バックアップ（新しい順）
    pub items: Vec<BackupView>,
    /// 書き込み先・戻し先にできるブックマークのファイル
    pub targets: Vec<String>,
    pub dir: String,
}

/// バックアップ 1 つ
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BackupView {
    pub name: String,
    pub at: String,
    /// 名前の頭のブラウザ（Edge・Chrome。わからなければ空）
    pub browser: String,
    pub size: u64,
}

fn get_backups(app: &App, _: &Req) -> ApiResult {
    Ok(json!(backups(app)?).into())
}

/// バックアップの一覧と、書き込み先
pub fn backups(app: &App) -> Result<BackupsView, ApiError> {
    let dir = &app.paths.backups;
    let dir_s = dir.to_string_lossy().into_owned();
    // （日時, 同じ秒の何本目か, 中身）。同じ秒に取った分は、名前の後ろの -2・-3 … で後先を決める（読んだ順まかせにしない）
    let mut list: Vec<(String, u32, BackupView)> = Vec::new();
    if dir.exists() {
        for name in crate::winsys::find_names(&dir_s, "Bookmarks-*", false) {
            if name.to_lowercase().ends_with(".tmp") {
                continue;
            }
            let meta = std::fs::metadata(dir.join(&name)).ok();
            // 日時は名前から（コピーしたファイルの更新日時は元のファイルのままなので）
            let cap = BACKUP_AT_RE.captures(&name);
            let seq = cap
                .as_ref()
                .and_then(|m| m.get(3))
                .and_then(|n| n.as_str().parse().ok())
                .unwrap_or(1);
            let at = match cap {
                Some(m) => NaiveDateTime::parse_from_str(&format!("{}{}", &m[1], &m[2]), "%Y%m%d%H%M%S")
                    .map_err(|e| ApiError::Bug(format!("バックアップの名前の日時を読めません（{name}）: {e}")))?
                    .format("%Y-%m-%dT%H:%M:%S")
                    .to_string(),
                None => meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .map(|t| chrono::DateTime::<Local>::from(t).format("%Y-%m-%dT%H:%M:%S").to_string())
                    .unwrap_or_default(),
            };
            let browser = BACKUP_BROWSER_RE.captures(&name).map(|m| m[1].to_string()).unwrap_or_default();
            let size = meta.map_or(0, |m| m.len());
            list.push((at.clone(), seq, BackupView { name, at, browser, size }));
        }
        ps_sort(&mut list, &|a, b| {
            crate::winsys::compare_culture_ignore_case(&b.0, &a.0).then(b.1.cmp(&a.1))
        });
    }
    let items = list.into_iter().map(|(_, _, v)| v).collect();
    let targets = check::bookmark_sources(&settings::current(app)?);
    Ok(BackupsView {
        items,
        targets,
        dir: dir_s,
    })
}

/// バックアップ（の名前）を、その戻し先に戻してよいか（Test-BackupFitsTarget）。名前の頭のブラウザと戻し先のブラウザが、
/// どちらもわかっていて違えば偽（Chrome のバックアップで Edge のブックマークを上書きしないように）
fn backup_fits_target(name: &str, target: &str) -> Option<String> {
    let from = crate::title::ci_capture1(&BACKUP_FROM_RE, name)?;
    let to = bookmark_file::browser_tag(Path::new(target));
    if to == "Other" || ci_eq(to, &from) {
        None
    } else {
        Some(name["Bookmarks-".len().."Bookmarks-".len() + from.len()].to_string())
    }
}

/// バックアップから戻した答え（裏の処理「restore」の結果）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Restored {
    /// 戻した（before：戻す前の分のバックアップの名前）
    Done { file: String, before: String },
    /// ブラウザが起動中なので戻さなかった（Edge でないとき）
    BrowserRunning { file: String, browsers: Vec<String> },
    /// minutes 分たっても Edge が終わらなかったので戻さなかった
    TimedOut { file: String, minutes: u64 },
}

impl JobResult for Restored {}

fn post_restore(app: &App, req: &Req) -> ApiResult {
    let id = restore(app, &body_text(req, "name"), &body_text(req, "target"))?;
    Ok(json!({ "id": id }).into())
}

/// 戻す処理（裏の処理「restore」）が動いているか（Edge が終わるのを待っている間など。窓を閉じる前に確かめる）
pub fn restore_running(app: &App) -> bool {
    app.jobs.current().is_some_and(|j| j.kind == RESTORE_KIND)
}

const RESTORE_KIND: &str = "restore";

/// バックアップ（name）で、ブックマークのファイル（target。1 つなら空でよい）を上書きする裏の処理を始める。答えは処理の id。
/// Edge のブックマークは、Edge が全部終わるのを待ってから戻す（edge_restore。待つ間はほかの処理を始められない）。
/// ほかのブラウザは、起動中なら戻さない（BrowserRunning）
pub fn restore(app: &App, name: &str, target: &str) -> Result<JobId<Restored>, ApiError> {
    let src = app.paths.backups.join(name);
    let src_s = src.to_string_lossy().into_owned();
    let backups_s = app.paths.backups.to_string_lossy().into_owned();
    if name.is_empty() || name.contains(['\\', '/']) || !fsx::path_under_dirs(&src_s, std::slice::from_ref(&backups_s)) || !src.is_file() {
        return Err(ApiError::User("そのバックアップは見つかりません。".into()));
    }
    if !is_bookmarks_file(&src) {
        return Err(ApiError::User("このファイルはブックマークのバックアップではないようです。".into()));
    }
    let target = resolve_target(app, target)?;
    if let Some(from) = backup_fits_target(name, &target) {
        let to = bookmark_file::browser_tag(Path::new(&target));
        return Err(ApiError::User(format!(
            "このバックアップは {from} のブックマークなので、{to} には戻しません。戻し先を選び直してください。"
        )));
    }
    let tp = PathBuf::from(&target);
    if bookmark_file::is_synced(&tp) {
        return Err(ApiError::User("同期がオンなので戻せません（ファイルを戻しても、同期で今の状態に戻されます）。Edge の「お気に入り」→「削除したお気に入りの復元」を使うか、同期をオフにしてから使ってください。".into()));
    }
    let edge = !bookmark_file::edge_profile_dir(&target).is_empty();
    let wait = app.edge_wait.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let skip_check = app.args.skip_browser_check;
    let backup_dir = app.paths.backups.clone();
    let body = move |ctx: &JobCtx| -> Result<Restored, JobError> {
        if edge {
            return crate::edge_restore::wait_and_restore(ctx, &src, &tp, &backup_dir, &wait);
        }
        let running = if skip_check {
            Vec::new()
        } else {
            bookmark_file::running_browsers(&tp)
        };
        if !running.is_empty() {
            return Ok(Restored::BrowserRunning {
                file: target,
                browsers: running,
            });
        }
        let before = bookmark_file::backup_file(&tp, &backup_dir, "before-restore")
            .map_err(|e| JobError::User(format!("ブックマークのバックアップを取れません: {e}")))?;
        std::fs::copy(&src, &tp).map_err(|e| JobError::User(format!("バックアップを戻せません: {}", fsx::error_text(&e))))?;
        let before = before.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Restored::Done { file: target, before })
    };
    app.jobs
        .start_for(RESTORE_KIND, Box::new(move |ctx| body(ctx).map(JobResult::into_value)))
        .map_err(ApiError::User)
}

fn post_backups_open(app: &App, _: &Req) -> ApiResult {
    open_backups(app)?;
    Ok(json!({ "ok": true }).into())
}

/// ブックマークのバックアップの置き場をエクスプローラーで開く
pub fn open_backups(app: &App) -> Result<(), ApiError> {
    std::fs::create_dir_all(&app.paths.backups).map_err(|e| ApiError::Bug(fsx::error_text(&e)))?;
    crate::winsys::shell_open("explorer.exe", Some(&format!("\"{}\"", app.paths.backups.display())));
    Ok(())
}

pub fn register(app: &mut App) {
    app.route("POST", "/api/bulk-add/preview", post_bulk_preview);
    app.finisher("bulk-preview", finish_bulk_preview);
    app.route("POST", "/api/bulk-add/apply", post_bulk_apply);
    app.route("POST", "/api/as-move/preview", post_as_move_preview);
    app.route("POST", "/api/as-move/apply", post_as_move_apply);
    app.route("GET", "/api/backups", get_backups);
    app.route("POST", "/api/backups/restore", post_restore);
    app.route("POST", "/api/backups/open-folder", post_backups_open);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    fn shelf() -> Value {
        let u = |id: &str, code: &str, name: &str| json!({ "id": id, "type": "url", "name": name, "url": format!("https://www.dlsite.com/maniax/work/=/product_id/{code}.html") });
        json!({
            "checksum": "x",
            "roots": {
                "bookmark_bar": { "id": "1", "name": "ブックマーク バー", "type": "folder", "children": [
                    { "id": "10", "name": "架空の棚", "type": "folder", "children": [
                        u("11", "RJ01000001", "架空の冒険2"),
                        { "id": "12", "name": "奥", "type": "folder", "children": [u("13", "RJ01000007", "夜明け")] },
                        u("14", "RJ01000008", "外の店"),
                    ] },
                    u("20", "RJ01000009", "棚の外"),
                ] },
                "other": { "id": "2", "name": "その他のブックマーク", "type": "folder", "children": [u("30", "RJ01000002", "遠く")] },
            },
            "version": 1
        })
    }

    fn wish(code: &str, title: &str) -> Wish {
        Wish {
            code: code.into(),
            url: format!("https://www.dlsite.com/maniax/work/=/product_id/{code}.html"),
            title: title.into(),
        }
    }

    #[test]
    fn add_skips_codes_in_folder_and_numbers_ids() {
        let d = temp_dir("bulk-add");
        let p = d.join("Bookmarks");
        std::fs::write(&p, shelf().to_string()).unwrap();
        let w = [
            wish("RJ01000007", "奥にある"),
            wish("RJ01000040", ""),
            wish("RJ01000041", NO_TITLE),
            wish("RJ01000042", "新しい作品"),
            wish("rj01000042", "同じ番号"),
        ];
        let dry = add_to_folder(&p, "ブックマーク バー / 架空の棚", &w, &d.join("bk"), true).unwrap();
        assert_eq!(dry.added, ["RJ01000040", "RJ01000041", "新しい作品"]);
        assert_eq!(dry.skipped, 2);
        assert!(dry.backup.is_none() && !d.join("bk").exists());
        let r = add_to_folder(&p, "ブックマーク バー / 架空の棚", &w, &d.join("bk"), false).unwrap();
        assert!(r.backup.is_some());
        let j = read_json(&p).unwrap();
        assert!(j.get("checksum").is_none());
        let kids = j["roots"]["bookmark_bar"]["children"][0]["children"].as_array().unwrap();
        assert_eq!(kids.len(), 6);
        assert_eq!(kids[3]["id"], "31");
        assert_eq!(kids[5]["id"], "33");
        assert_eq!(kids[5]["name"], "新しい作品");
        let keys: Vec<&str> = kids[5].as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys, ["date_added", "date_last_used", "guid", "id", "name", "type", "url"]);
        assert_eq!(kids[5]["guid"].as_str().unwrap().len(), 36);
        assert!(add_to_folder(&p, "ブックマーク バー / ない", &w, &d.join("bk"), true).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn move_pulls_from_folder_into_subfolder() {
        let d = temp_dir("as-move");
        let p = d.join("Bookmarks");
        std::fs::write(&p, shelf().to_string()).unwrap();
        let codes: Vec<String> = ["RJ01000007", "RJ01000001", "RJ01000009", "RJ01000002"].map(String::from).to_vec();
        let f = "ブックマーク バー / 架空の棚";
        let dry = move_to_subfolder(&p, f, "AS", &codes, &d.join("bk"), true).unwrap();
        assert_eq!(dry.moved, ["架空の冒険2", "夜明け"]);
        assert!(dry.created && dry.backup.is_none());
        let r = move_to_subfolder(&p, f, "AS", &codes, &d.join("bk"), false).unwrap();
        assert!(r.backup.is_some());
        let j = read_json(&p).unwrap();
        let shelf = &j["roots"]["bookmark_bar"]["children"][0]["children"];
        let names: Vec<&str> = shelf.as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["奥", "外の店", "AS"]);
        assert_eq!(shelf[2]["id"], "31");
        assert_eq!(shelf[2]["children"].as_array().unwrap().len(), 2);
        assert!(shelf[0]["children"].as_array().unwrap().is_empty());
        // 2 回目：サブフォルダはもうある（名前は大文字小文字を区別しない）。中にあるものは移さない
        let again = move_to_subfolder(&p, f, "as", &codes, &d.join("bk"), true).unwrap();
        assert!(again.moved.is_empty() && !again.created);
        assert!(move_to_subfolder(&p, f, " ", &codes, &d.join("bk"), true).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn op_urls_for_add_and_move() {
        let items = [OpItem {
            code: "RJ01000040".into(),
            title: "<架空>".into(),
            url: "https://www.dlsite.com/x".into(),
        }];
        let u = op_urls("add", "棚", 0, &[], &items, "", 30000);
        assert_eq!(u.len(), 1);
        let body = u[0].strip_prefix("https://www.dlsite.com/maniax/#gpt-bookmarks=").unwrap();
        assert!(body.starts_with("%7B%22v%22%3A1%2C%22op%22%3A%22add%22%2C%22folder%22"));
        assert!(body.contains("%5Cu003c"));
        let codes: Vec<String> = (0..50).map(|i| format!("RJ0100{i:04}")).collect();
        let many = op_urls("move", "棚", 1, &codes, &[], "AS", 400);
        assert!(many.len() > 1 && many.iter().all(|x| x.len() <= 400));
        assert!(many[0].contains("%22sub%22%3A%22AS%22"));
    }

    #[test]
    fn backup_names_and_targets() {
        let edge = r"C:\u\AppData\Local\Microsoft\Edge\User Data\Default\Bookmarks";
        let chrome = r"C:\u\AppData\Local\Google\Chrome\User Data\Default\Bookmarks";
        assert_eq!(
            backup_fits_target("Bookmarks-Chrome-20260101-000000", edge).as_deref(),
            Some("Chrome")
        );
        assert_eq!(
            backup_fits_target("bookmarks-edge-20260101-000000", chrome).as_deref(),
            Some("edge")
        );
        assert!(backup_fits_target("Bookmarks-Edge-20260101-000000", edge).is_none());
        assert!(backup_fits_target("Bookmarks-Other-20260101-000000", edge).is_none());
        assert!(backup_fits_target("Bookmarks-Chrome-1", r"C:\x\Bookmarks").is_none());
    }
}
