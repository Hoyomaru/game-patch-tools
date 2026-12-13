// ブックマークを書き換える道順（owned-web-tools.ps1 の後半）：まとめて追加（/api/bulk-add/*）・AS で見つかった作品をまとめる（/api/as-move/*）・
// バックアップから戻す（/api/backups/*）。部品は owned-core.ps1 の Add-BookmarksToFolder・Move-BookmarksToSubfolder・New-BookmarkOpUrls・
// Read-WishlistFromText。下見はサーバーのメモリに持つ（起動し直したら下見からやり直す）。
// Edge のブックマークを戻すときは、この画面も Edge で開いているので、別プロセス（自分の exe を -Restore 付きで。restore.rs）が Edge の終わるのを待って戻す。
// その様子は restore-status.json（「やめる」の印は restore-status.json.cancel）

use crate::bookmark_file::{self, escape_data_string, folder_nodes, ps_compact_json};
use crate::check;
use crate::fsx;
use crate::jobs::{JobError, Payload};
use crate::owned;
use crate::server::{ApiError, ApiResult, App, Req};
use crate::settings::{self, is_bookmarks_file, read_json};
use crate::title::{ci_eq, ci_is_match, ci_key, ci_regex, find_code};
use crate::updates::{body_get, body_text};
use crate::values::{get_ci, get_ci_mut, items, ps_sort, ps_string, strict_bool, truthy};
use crate::wishlist::{Wish, read_wishlist};
use chrono::{Local, NaiveDateTime};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const NO_TITLE: &str = "(タイトル不明)";
const RESTORE_TIMEOUT_SECONDS: u64 = 600;

static DLSITE_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"dlsite\.com"));
static BARE_CODE_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"^(?:RJ|VJ|BJ|RE)\d+$"));
static BACKUP_AT_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(\d{8})-(\d{6})").unwrap());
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
) -> Result<Value, ApiError> {
    let s = settings::current(app)?;
    let p = Path::new(file);
    let profile = bookmark_file::edge_profile_dir(file);
    if !profile.is_empty() {
        if !s.extension_ready {
            let dir = app.paths.extension.to_string_lossy().into_owned();
            return Ok(json!({ "kind": "needExtension", "file": file, "extensionDir": dir }));
        }
        return check::new_op(app, p, profile, edge_urls, folder);
    }
    if bookmark_file::is_synced(p) {
        return Ok(json!({ "kind": "skipped", "file": file, "reason": check::SYNCED_OTHER_BROWSER }));
    }
    let running = if app.args.skip_browser_check {
        Vec::new()
    } else {
        bookmark_file::running_browsers(p)
    };
    if !running.is_empty() {
        return Ok(json!({ "kind": "browserRunning", "file": file, "browsers": running }));
    }
    let (count, backup) = direct().map_err(ApiError::User)?;
    let backup = backup.map(|b| b.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(json!({ "kind": "done", "file": file, "count": count, "backup": backup }))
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

fn take_plan_arg(req: &Req) -> String {
    body_text(req, "planId")
}

fn no_plan() -> ApiError {
    ApiError::User("その下見はもうありません。もう一度、下見からやり直してください。".into())
}

/// 書き換えが済んだ（か拡張機能に渡した）ら、下見を捨てる
fn drop_plan_if_done(app: &App, id: &str, r: &Value) {
    let kind = r.get("kind").and_then(Value::as_str).unwrap_or_default();
    if kind == "done" || kind == "edge" {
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

fn post_bulk_preview(app: &App, req: &Req) -> ApiResult {
    let s = settings::current(app)?;
    if s.bookmark_folder.is_empty() {
        return Err(ApiError::User(
            "先に設定で「ブックマークのフォルダ」（追加先）を選んでください。".into(),
        ));
    }
    let file = resolve_target(app, &body_text(req, "target"))?;
    let text = body_text(req, "text");
    let fetch_titles = strict_bool(body_get(req, "fetchTitles"), "fetchTitles", Some(false))?;
    let skip_owned = strict_bool(body_get(req, "skipOwned"), "skipOwned", Some(false))?;
    let fake = crate::tools::read_fake_dlsite(app)?;
    // 照らし合わせで集めた候補が今の設定のものなら使い回す（空なら集め直す）
    let cands = check::cached_candidates(app, &s).filter(|c| !c.is_empty());
    let links_path = app.paths.links.clone();
    let backup_dir = app.paths.backups.clone();
    let folder = s.bookmark_folder.clone();
    let id = app
        .jobs
        .start(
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
    Ok(json!({ "id": id }).into())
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
    Ok(json!({
        "planId": plan_id, "folder": s.bookmark_folder, "added": out.added, "skippedInFolder": out.skipped, "owned": out.owned,
        "noTitle": out.no_title, "titleFailed": out.title_failed, "titleError": out.title_error, "missingDirs": out.missing,
    }))
}

fn post_bulk_apply(app: &App, req: &Req) -> ApiResult {
    let id = take_plan_arg(req);
    let (file, folder, wishes) = match app.plans().0.get(&ci_key(&id)) {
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
    drop_plan_if_done(app, &id, &r);
    Ok(json!({ "results": [r] }).into())
}

// ---------- AS で見つかった作品をまとめる ----------

fn post_as_move_preview(app: &App, req: &Req) -> ApiResult {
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
    let name = body_text(req, "name").trim().to_string();
    if name.is_empty() {
        return Err(ApiError::User("まとめる先のフォルダ名を入れてください。".into()));
    }
    let file = resolve_target(app, &body_text(req, "target"))?;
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
    Ok(json!({
        "planId": plan_id, "folder": s.bookmark_folder, "name": name, "moved": plan.moved.len(), "created": plan.created, "skippedMark": skip_n,
    })
    .into())
}

fn post_as_move_apply(app: &App, req: &Req) -> ApiResult {
    let id = take_plan_arg(req);
    let (file, folder, codes, sub) = match app.plans().0.get(&ci_key(&id)) {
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
    drop_plan_if_done(app, &id, &r);
    Ok(json!({ "results": [r] }).into())
}

// ---------- バックアップから戻す ----------

fn status_path(app: &App) -> PathBuf {
    app.paths.data_dir.join("restore-status.json")
}

fn cancel_path(app: &App) -> PathBuf {
    app.paths.data_dir.join("restore-status.json.cancel")
}

fn now_s() -> String {
    Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// [datetime]"…"（状態ファイルの時刻。ローカルの時刻として読む）
fn parse_at(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M:%S%.f",
    ]
    .iter()
    .find_map(|f| NaiveDateTime::parse_from_str(s, f).ok())
}

fn st_text(st: &Value, name: &str) -> String {
    text_of(st, name)
}

fn read_status(app: &App) -> Option<Value> {
    let p = status_path(app);
    if !p.exists() {
        return None;
    }
    read_json(&p).ok().filter(|v| !v.is_null())
}

fn write_status(app: &App, st: &Value) -> Result<(), String> {
    fsx::write_text_safely(&status_path(app), &ps_compact_json(st)).map_err(|e| fsx::error_text(&e))
}

fn set_field(st: &mut Value, name: &str, v: Value) {
    if let Some(o) = st.as_object_mut() {
        match get_ci_mut(o, name) {
            Some(x) => *x = v,
            None => {
                o.insert(name.to_string(), v);
            }
        }
    }
}

/// 別プロセスの名前（自分の exe と同じ。終わりの .exe は外す）
fn helper_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// 状態ファイルの pid が、いまも動いている別プロセス（自分と同じ exe）なら、その pid
fn helper_process(st: Option<&Value>) -> Option<u32> {
    let st = st?;
    if !ci_eq(&st_text(st, "state"), "waiting") {
        return None;
    }
    let pid = field(st, "pid").filter(|v| truthy(v)).map(ps_string)?.trim().parse::<u32>().ok()?;
    if !crate::winsys::process_name(pid).is_some_and(|n| ci_eq(&n, &helper_name())) {
        return None;
    }
    // 再起動のあとなどで pid がほかのプロセスに使い回されていたら、別プロセスではない。
    // 別プロセスは起動してから waiting を書くので、起動した時刻は状態の時刻より前になる
    let at = parse_at(&st_text(st, "at"))?;
    let started = crate::winsys::process_created(pid)?.naive_local();
    if started > at + chrono::Duration::seconds(5) {
        return None;
    }
    Some(pid)
}

/// 別プロセスを起動した直後（まだ waiting を書いていない）なら真。30 秒たっても書かなければ、起動できなかったとみなす
fn restore_starting(st: Option<&Value>) -> bool {
    let Some(st) = st else { return false };
    ci_eq(&st_text(st, "state"), "starting")
        && parse_at(&st_text(st, "at")).is_some_and(|at| (Local::now().naive_local() - at).num_milliseconds() < 30_000)
}

/// 画面に出す状態。待っているはずの別プロセスがもういなければ、途中で止まったとみなす
fn restore_status(app: &App) -> Value {
    let Some(mut st) = read_status(app) else { return Value::Null };
    let state = st_text(&st, "state");
    if (ci_eq(&state, "waiting") && helper_process(Some(&st)).is_none()) || (ci_eq(&state, "starting") && !restore_starting(Some(&st))) {
        set_field(&mut st, "state", json!("failed"));
        set_field(&mut st, "message", json!("戻す処理が途中で止まりました。"));
    }
    st
}

fn get_backups(app: &App, _: &Req) -> ApiResult {
    let dir = &app.paths.backups;
    let dir_s = dir.to_string_lossy().into_owned();
    let mut list: Vec<(String, Value)> = Vec::new();
    if dir.exists() {
        for name in crate::winsys::find_names(&dir_s, "Bookmarks-*", false) {
            if name.to_lowercase().ends_with(".tmp") {
                continue;
            }
            let meta = std::fs::metadata(dir.join(&name)).ok();
            // 日時は名前から（コピーしたファイルの更新日時は元のファイルのままなので）
            let at = match BACKUP_AT_RE.captures(&name) {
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
            list.push((at.clone(), json!({ "name": name, "at": at, "browser": browser, "size": size })));
        }
        ps_sort(&mut list, &|a, b| crate::winsys::compare_culture_ignore_case(&b.0, &a.0));
    }
    let items: Vec<Value> = list.into_iter().map(|(_, v)| v).collect();
    let targets = check::bookmark_sources(&settings::current(app)?);
    Ok(json!({ "items": items, "targets": targets, "dir": dir_s, "restore": restore_status(app) }).into())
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

fn post_restore(app: &App, req: &Req) -> ApiResult {
    let name = body_text(req, "name");
    let src = app.paths.backups.join(&name);
    let src_s = src.to_string_lossy().into_owned();
    let backups_s = app.paths.backups.to_string_lossy().into_owned();
    if name.is_empty() || name.contains(['\\', '/']) || !fsx::path_under_dirs(&src_s, std::slice::from_ref(&backups_s)) || !src.is_file() {
        return Err(ApiError::User("そのバックアップは見つかりません。".into()));
    }
    if !is_bookmarks_file(&src) {
        return Err(ApiError::User("このファイルはブックマークのバックアップではないようです。".into()));
    }
    let target = resolve_target(app, &body_text(req, "target"))?;
    if let Some(from) = backup_fits_target(&name, &target) {
        let to = bookmark_file::browser_tag(Path::new(&target));
        return Err(ApiError::User(format!(
            "このバックアップは {from} のブックマークなので、{to} には戻しません。戻し先を選び直してください。"
        )));
    }
    let tp = Path::new(&target);
    if bookmark_file::is_synced(tp) {
        return Err(ApiError::User("同期がオンなので戻せません（ファイルを戻しても、同期で今の状態に戻されます）。Edge の「お気に入り」→「削除したお気に入りの復元」を使うか、同期をオフにしてから使ってください。".into()));
    }
    if !bookmark_file::edge_profile_dir(&target).is_empty() {
        // この画面も Edge で開いているので、Edge が全部終わるのを別プロセスに待ってもらう
        let st = read_status(app);
        if helper_process(st.as_ref()).is_some() || restore_starting(st.as_ref()) {
            return Err(ApiError::User(
                "Edge のブックマークを戻す準備をしています（Edge が終わるのを待っています）。やめるときは「やめる」を押してください。"
                    .into(),
            ));
        }
        let _ = std::fs::remove_file(cancel_path(app));
        let status = |state: &str, message: &str| json!({ "state": state, "pid": 0, "source": name, "target": target, "before": "", "at": now_s(), "message": message });
        write_status(app, &status("starting", "")).map_err(ApiError::User)?;
        if let Err(e) = start_restore_helper(app, &src_s, &target) {
            let _ = write_status(app, &status("failed", &e));
            return Err(ApiError::User(format!("戻す処理を始められませんでした（{e}）。")));
        }
        return Ok(json!({ "kind": "edgeWaiting", "file": target, "timeoutMinutes": RESTORE_TIMEOUT_SECONDS / 60 }).into());
    }
    let running = if app.args.skip_browser_check {
        Vec::new()
    } else {
        bookmark_file::running_browsers(tp)
    };
    if !running.is_empty() {
        return Ok(json!({ "kind": "browserRunning", "file": target, "browsers": running }).into());
    }
    let before = bookmark_file::backup_file(tp, &app.paths.backups, "before-restore")
        .map_err(|e| ApiError::User(format!("ブックマークのバックアップを取れません: {e}")))?;
    std::fs::copy(&src, tp).map_err(|e| ApiError::User(format!("バックアップを戻せません: {}", fsx::error_text(&e))))?;
    let before = before.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(json!({ "kind": "done", "file": target, "before": before }).into())
}

/// 自分の exe を「-Restore」付きで起動する（restore.rs。窓は出さない。画面を開かないテストのときは、知らせの窓も出さない）
fn start_restore_helper(app: &App, src: &str, target: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe().map_err(|e| fsx::error_text(&e))?;
    let wait = if app.args.skip_browser_check { "" } else { "msedge" };
    let mut args: Vec<String> = vec![
        "-Restore".into(),
        "-Source".into(),
        src.into(),
        "-Target".into(),
        target.into(),
        "-BackupDir".into(),
        app.paths.backups.to_string_lossy().into_owned(),
        "-StatusPath".into(),
        status_path(app).to_string_lossy().into_owned(),
        "-WaitProcess".into(),
        wait.into(),
        "-TimeoutSeconds".into(),
        RESTORE_TIMEOUT_SECONDS.to_string(),
    ];
    if app.args.no_browser {
        args.push("-NoUI".into());
    }
    std::process::Command::new(exe)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| fsx::error_text(&e))
}

fn post_restore_cancel(app: &App, _: &Req) -> ApiResult {
    // 先に「やめる」の印を置く。別プロセスは起動したとき・waiting を書いたあと・待つ間・戻す直前に印を見て、戻さずに終わる
    //（状態の cancelled だけだと、別プロセスが同じころに waiting を書いて上書きし、やめたのに戻すことがあった）
    fsx::write_text_safely(&cancel_path(app), "cancel").map_err(|e| ApiError::User(fsx::error_text(&e)))?;
    let mut st = read_status(app);
    // 起動した直後なら、別プロセスが動き出すのを少し待つ
    let until = Instant::now() + Duration::from_secs(5);
    while restore_starting(st.as_ref()) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(200));
        st = read_status(app);
    }
    if let Some(pid) = helper_process(st.as_ref()) {
        // 印を見て自分で終わるのを待つ（戻している途中で止めないように）。知らせの窓で止まっているなどで終わらなければ止める
        crate::winsys::wait_exit_or_kill(pid, 8000);
    }
    if let Some(mut cur) = read_status(app) {
        let state = st_text(&cur, "state");
        if !["done", "cancelled", "failed", "timeout"].iter().any(|s| ci_eq(&state, s)) {
            set_field(&mut cur, "state", json!("cancelled"));
            set_field(&mut cur, "at", json!(now_s()));
            set_field(&mut cur, "message", json!("やめたので、戻していません。"));
            write_status(app, &cur).map_err(ApiError::User)?;
        }
    }
    // 押したときにはもう戻し終わっていたら done のまま（tooLate）
    let too_late = read_status(app).is_some_and(|a| ci_eq(&st_text(&a, "state"), "done"));
    Ok(json!({ "ok": true, "tooLate": too_late }).into())
}

fn post_backups_open(app: &App, _: &Req) -> ApiResult {
    std::fs::create_dir_all(&app.paths.backups).map_err(|e| ApiError::Bug(fsx::error_text(&e)))?;
    crate::winsys::shell_open("explorer.exe", Some(&format!("\"{}\"", app.paths.backups.display())));
    Ok(json!({ "ok": true }).into())
}

pub fn register(app: &mut App) {
    app.route("POST", "/api/bulk-add/preview", post_bulk_preview);
    app.finisher("bulk-preview", finish_bulk_preview);
    app.route("POST", "/api/bulk-add/apply", post_bulk_apply);
    app.route("POST", "/api/as-move/preview", post_as_move_preview);
    app.route("POST", "/api/as-move/apply", post_as_move_apply);
    app.route("GET", "/api/backups", get_backups);
    app.route("POST", "/api/backups/restore", post_restore);
    app.route("POST", "/api/backups/restore-cancel", post_restore_cancel);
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
        assert_eq!(parse_at("2026-01-01T00:00:00").unwrap().to_string(), "2026-01-01 00:00:00");
        assert!(parse_at("x").is_none());
    }
}

/// 足す・まとめるに同じブックマークを通して、PowerShell 版（owned-core.ps1）と答えが同じかを比べる。powershell.exe（5.1）を使う
#[cfg(test)]
mod ps_diff {
    use super::*;
    use crate::testutil::{Lcg, long_temp_dir, run_ps};

    const SCRIPT: &str = r#"param([string]$Root, [string]$In, [string]$Out)
$ErrorActionPreference = 'Stop'
. (Join-Path $Root 'owned-core.ps1')
$inp = ConvertFrom-Json ([IO.File]::ReadAllText($In, [Text.Encoding]::UTF8))
$res = New-Object System.Collections.Generic.List[object]
$k = 0
foreach ($c in $inp.cases) {
  $dir = Join-Path $inp.dir ('ps' + $k); $k++
  New-Item -ItemType Directory -Force $dir | Out-Null
  $bm = Join-Path $dir 'Bookmarks'
  [IO.File]::WriteAllText($bm, [string]$c.json, (New-Object Text.UTF8Encoding $false))
  try {
    if ($c.op -eq 'add') {
      $items = @($c.items | ForEach-Object { [pscustomobject]@{ Code = [string]$_.code; Url = [string]$_.url; Title = [string]$_.title } })
      $r = Add-BookmarksToFolder $bm ([string]$c.folder) $items (Join-Path $dir 'bk')
      $o = [ordered]@{ ok = $true; names = @($r.Added); n = [int]$r.Skipped; created = $false; backup = [bool]$r.Backup }
    } else {
      $r = Move-BookmarksToSubfolder $bm ([string]$c.folder) ([string]$c.sub) @($c.codes) (Join-Path $dir 'bk')
      $o = [ordered]@{ ok = $true; names = @($r.Moved); n = 0; created = [bool]$r.Created; backup = [bool]$r.Backup }
    }
  } catch { $o = [ordered]@{ ok = $false; names = @(); n = 0; created = $false; backup = $false } }
  $o.file = [IO.File]::ReadAllText($bm)
  $res.Add($o)
}
[IO.File]::WriteAllText($Out, (ConvertTo-Json -Depth 5 -InputObject @($res.ToArray())), (New-Object Text.UTF8Encoding $false))
"#;

    const CODES: [&str; 6] = ["RJ01000001", "rj01000001", "RJ01000002", "VJ01000003", "RJ01000004", "BJ01000005"];

    fn key(r: &mut Lcg, k: &str) -> String {
        if r.next(8) == 0 { k.to_uppercase() } else { k.to_string() }
    }

    fn next_id(r: &mut Lcg, id: &mut i64) -> String {
        *id += 1;
        match r.next(12) {
            0 => format!(" {id} "),
            1 => "x".into(),
            2 => format!("+{id}"),
            3 => "900".into(),
            4 => "5".into(),
            _ => id.to_string(),
        }
    }

    fn url_node(r: &mut Lcg, id: &mut i64) -> Value {
        let url = match r.next(6) {
            0 => format!("https://example.invalid/{}", r.pick(&CODES)),
            1 => "https://www.dlsite.com/maniax/".to_string(),
            _ => format!("https://www.dlsite.com/maniax/work/=/product_id/{}.html", r.pick(&CODES)),
        };
        let mut o = serde_json::Map::new();
        o.insert("id".into(), json!(next_id(r, id)));
        o.insert("name".into(), json!(*r.pick(&["a", "b", "作品", "RJ01000009"])));
        o.insert(key(r, "type"), json!("url"));
        o.insert(key(r, "url"), json!(url));
        Value::Object(o)
    }

    fn folder_node(r: &mut Lcg, name: &str, depth: usize, id: &mut i64) -> Value {
        let mut kids = Vec::new();
        for _ in 0..r.next(5) {
            if depth < 3 && r.next(3) == 0 {
                let n = *r.pick(&["Shelf", "shelf", "AS", "as", "Inner", "棚"]);
                kids.push(folder_node(r, n, depth + 1, id));
            } else {
                kids.push(url_node(r, id));
            }
        }
        let mut o = serde_json::Map::new();
        o.insert(key(r, "children"), Value::Array(kids));
        o.insert("id".into(), json!(next_id(r, id)));
        o.insert("name".into(), json!(name));
        o.insert(key(r, "type"), json!("folder"));
        Value::Object(o)
    }

    fn tree(r: &mut Lcg) -> Value {
        let mut id = 0;
        let mut bar = folder_node(r, "Bar", 0, &mut id);
        // 探すフォルダがたいていあるように、ルートの頭に足しておく
        if r.next(4) != 0 {
            let name = *r.pick(&["Shelf", "shelf"]);
            let shelf = folder_node(r, name, 1, &mut id);
            let o = bar.as_object_mut().unwrap();
            let k = o.keys().find(|k| k.eq_ignore_ascii_case("children")).unwrap().clone();
            o[&k].as_array_mut().unwrap().insert(0, shelf);
        }
        let other = folder_node(r, "Other", 0, &mut id);
        json!({ "checksum": "x", "roots": { "bookmark_bar": bar, "other": other, "synced": { "children": [], "id": "3", "name": "Mobile", "type": "folder" } }, "version": 1 })
    }

    /// 新しく作るもの（guid・時刻）は毎回違うので、比べる前にそろえる
    fn normalize(v: &mut Value) {
        match v {
            Value::Object(o) => {
                for (k, x) in o.iter_mut() {
                    if matches!(k.as_str(), "guid" | "date_added" | "date_modified") {
                        *x = json!("*");
                    } else {
                        normalize(x);
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(normalize),
            _ => {}
        }
    }

    #[test]
    fn same_as_powershell() {
        let d = long_temp_dir("bookmark-tools-diff");
        let mut r = Lcg(20261213);
        let folders = ["Bar / Shelf", "Bar / shelf", "bar / Shelf / Inner", "Other / AS", "Bar / Nope"];
        let mut cases = Vec::new();
        for i in 0..200 {
            let json = tree(&mut r).to_string();
            let folder = *r.pick(&folders);
            if i % 2 == 0 {
                let items: Vec<Value> = (0..r.next(6))
                    .map(|_| {
                        let c = *r.pick(&CODES);
                        json!({ "code": c, "url": format!("https://www.dlsite.com/maniax/work/=/product_id/{c}.html"), "title": *r.pick(&["", NO_TITLE, "題", "RJ1"]) })
                    })
                    .collect();
                cases.push(json!({ "op": "add", "json": json, "folder": folder, "items": items }));
            } else {
                let codes: Vec<&str> = (0..r.next(5)).map(|_| *r.pick(&CODES)).collect();
                let sub = *r.pick(&["AS", "as", "Inner", "新しい", " "]);
                cases.push(json!({ "op": "move", "json": json, "folder": folder, "codes": codes, "sub": sub }));
            }
        }
        let ps = run_ps(SCRIPT, &json!({ "dir": d.join("ps").to_string_lossy(), "cases": cases }));
        let ps = ps.as_array().unwrap();
        assert_eq!(ps.len(), cases.len());
        let mut oks = [0, 0];
        for (i, c) in cases.iter().enumerate() {
            let dir = d.join(format!("rs{i}"));
            std::fs::create_dir_all(&dir).unwrap();
            let bm = dir.join("Bookmarks");
            std::fs::write(&bm, c["json"].as_str().unwrap()).unwrap();
            let folder = c["folder"].as_str().unwrap();
            let got = if c["op"] == "add" {
                let w: Vec<Wish> = c["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| Wish {
                        code: ps_string(&x["code"]),
                        url: ps_string(&x["url"]),
                        title: ps_string(&x["title"]),
                    })
                    .collect();
                add_to_folder(&bm, folder, &w, &dir.join("bk"), false)
                    .map(|a| json!({ "ok": true, "names": a.added, "n": a.skipped, "created": false, "backup": a.backup.is_some() }))
            } else {
                let codes: Vec<String> = c["codes"].as_array().unwrap().iter().map(ps_string).collect();
                move_to_subfolder(&bm, folder, c["sub"].as_str().unwrap(), &codes, &dir.join("bk"), false)
                    .map(|m| json!({ "ok": true, "names": m.moved, "n": 0, "created": m.created, "backup": m.backup.is_some() }))
            }
            .unwrap_or_else(|_| json!({ "ok": false, "names": [], "n": 0, "created": false, "backup": false }));
            let want = &ps[i];
            for k in ["ok", "names", "n", "created", "backup"] {
                assert_eq!(got[k], want[k], "{i} {k} {c}");
            }
            let mut a: Value = serde_json::from_str(&std::fs::read_to_string(&bm).unwrap()).unwrap();
            let mut b: Value = serde_json::from_str(want["file"].as_str().unwrap().trim_start_matches('\u{feff}')).unwrap();
            normalize(&mut a);
            normalize(&mut b);
            assert_eq!(a, b, "{i} {c}");
            if got["ok"] == true && got["backup"] == true {
                oks[usize::from(c["op"] == "move")] += 1;
            }
        }
        // 書き換えた例が、足す・まとめるのどちらにも十分あること
        assert!(oks[0] >= 15 && oks[1] >= 8, "{oks:?}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
