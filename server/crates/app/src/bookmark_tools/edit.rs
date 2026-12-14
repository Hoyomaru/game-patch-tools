// Bookmarks ファイルを書き換える部品（owned-core.ps1 の Add-BookmarksToFolder・Move-BookmarksToSubfolder・New-BookmarkOpUrls・
// Read-WishlistFromText から）：フォルダへ足す・下のフォルダへまとめる・拡張機能に頼む URL を作る・貼った文から気になるリストを読む。

use crate::bookmark_file::{self, escape_data_string, folder_nodes, ps_compact_json};
use crate::fsx;
use crate::settings::read_json;
use crate::title::{ci_eq, ci_is_match, ci_regex, find_code};
use crate::values::{get_ci, get_ci_mut, items, ps_string};
use crate::wishlist::{Wish, read_wishlist};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

const NO_TITLE: &str = "(タイトル不明)";

static DLSITE_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"dlsite\.com"));
pub(super) static BARE_CODE_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"^(?:RJ|VJ|BJ|RE)\d+$"));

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
pub(super) fn bookmark_name(w: &Wish) -> String {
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
}
