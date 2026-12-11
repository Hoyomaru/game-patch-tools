// 設定（owned-gui-settings.json。前の画面のときからの名前のまま）と、ブラウザのブックマーク（owned-web-routes.ps1 の設定の道順、
// owned-core.ps1 の Find-BrowserBookmarks・Get-BookmarkFolderPaths・Test-BookmarksFile）

use crate::fsx;
use crate::server::{ApiError, ApiResult, App};
use crate::values::{fold_ordinal, get_ci, is_path_rooted, items, ps_string, set_ci, strict_bool, truthy};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// 「見る深さ」の範囲
pub const DEPTH_RANGE: (i32, i32) = (1, 6);
/// 「判定の厳しさ」の範囲
pub const THRESHOLD_RANGE: (f64, f64) = (0.3, 0.95);

/// 画面と裏の処理に渡す形
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub sources: Vec<String>,
    pub game_dirs: Vec<String>,
    pub depth: i32,
    pub threshold: f64,
    pub bookmark_folder: String,
    pub extension_ready: bool,
}

/// ファイルを UTF-8 で読む（Get-Content -Encoding UTF8 と同じく、頭の BOM を外し、読めない並びは置き換える。
/// UTF-16 の BOM があれば UTF-16 として読む）
pub fn read_text(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    let utf16 = |rest: &[u8], le: bool| {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| if le { u16::from_le_bytes(c) } else { u16::from_be_bytes(c) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    Ok(match bytes.as_slice() {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false),
        _ => {
            let text = String::from_utf8_lossy(&bytes);
            text.strip_prefix('\u{feff}').unwrap_or(&text).to_string()
        }
    })
}

/// JSON のファイルを読む。空のファイルは null（ConvertFrom-Json と同じ）。読めなければ Err
pub fn read_json(path: &Path) -> Result<Value, String> {
    let text = read_text(path).map_err(|e| e.to_string())?;
    if text.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

/// ファイルの中身（知らない項目も残すため、読んだままの形）。ないときは初回の形（見つかったブラウザのブックマークを 1 つ）
fn read_raw(app: &App) -> Value {
    let path = &app.paths.settings;
    if path.exists() {
        // 読めない（壊れている）ときは、横に写しを残して初回の形で続ける（画面から設定し直せるように。写しは帯で知らせる）
        match read_json(path) {
            Ok(v) => return v,
            Err(_) => {
                let _ = fsx::save_broken_copy(path);
            }
        }
    }
    let first: Vec<String> = find_browser_bookmarks().into_iter().take(1).map(|b| b.path).collect();
    json!({ "Sources": first, "GameDirs": [], "Depth": 2, "Threshold": 0.6, "BookmarkFolder": "", "ExtensionReady": false })
}

/// [int]$x（数か、数字の文字。小数は偶数への丸め）
fn ps_int(v: &Value) -> Result<i32, ApiError> {
    let f = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        Value::Bool(b) => Some(*b as i32 as f64),
        _ => None,
    };
    match f {
        Some(f) if f.is_finite() && f.abs() < 2_147_483_648.0 => Ok(f.round_ties_even() as i32),
        _ => Err(ApiError::Bug(format!("設定の値を整数にできません: {v}"))),
    }
}

fn ps_double(v: &Value) -> Result<f64, ApiError> {
    let f = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        Value::Bool(b) => Some(*b as i32 as f64),
        _ => None,
    };
    f.ok_or_else(|| ApiError::Bug(format!("設定の値を数にできません: {v}")))
}

/// @($o.Sources | Where-Object { $_ } | ForEach-Object { [string]$_ })
fn string_list(v: Option<&Value>) -> Vec<String> {
    v.map(|v| items(v).into_iter().filter(|x| truthy(x)).map(ps_string).collect())
        .unwrap_or_default()
}

fn to_dto(raw: &Value) -> Result<Settings, ApiError> {
    let empty = Map::new();
    let o = raw.as_object().unwrap_or(&empty);
    let get = |name: &str| get_ci(o, name);
    let depth = match get("Depth") {
        Some(v) if truthy(v) => ps_int(v)?,
        _ => 2,
    };
    let threshold = match get("Threshold") {
        Some(v) if truthy(v) => ps_double(v)?,
        _ => 0.6,
    };
    Ok(Settings {
        sources: string_list(get("Sources")),
        game_dirs: string_list(get("GameDirs")),
        depth,
        threshold,
        bookmark_folder: get("BookmarkFolder").map(ps_string).unwrap_or_default(),
        extension_ready: get("ExtensionReady").is_some_and(truthy),
    })
}

/// 今の設定（道順と裏の処理の両方から使う）
pub fn current(app: &App) -> Result<Settings, ApiError> {
    to_dto(&read_raw(app))
}

/// 文字の一覧から、空と重複（大文字小文字を区別しない）を外す（Get-CleanList）
fn clean_list(v: &Value) -> Vec<String> {
    let mut seen = HashSet::new();
    items(v)
        .into_iter()
        .map(|x| ps_string(x).trim().to_string())
        .filter(|s| !s.is_empty() && seen.insert(fold_ordinal(s)))
        .collect()
}

/// パスは絶対パスだけ（相対パスは、読む場所が起動したフォルダでずれる）
fn rooted(list: Vec<String>, what: &str) -> Result<Vec<String>, ApiError> {
    if let Some(p) = list.iter().find(|p| !is_path_rooted(p)) {
        return Err(ApiError::User(format!("{what} は「C:\\…」のような絶対パスで入れてください（{p}）")));
    }
    Ok(list)
}

fn put_settings(app: &App, b: &Value) -> ApiResult {
    if !truthy(b) {
        return Err(ApiError::User("変える設定がありません".into()));
    }
    let empty = Map::new();
    let b = b.as_object().unwrap_or(&empty);
    let mut raw = read_raw(app);
    if !raw.is_object() {
        raw = Value::Object(Map::new());
    }
    let o = raw.as_object_mut().expect("上で object にした");
    if let Some(v) = get_ci(b, "depth") {
        let (lo, hi) = DEPTH_RANGE;
        let d = parse_dotnet_int(&ps_string(v)).filter(|d| (lo..=hi).contains(d));
        let Some(d) = d else {
            return Err(ApiError::User(format!("見る深さは {lo}〜{hi} で入れてください")));
        };
        set_ci(o, "Depth", json!(d));
    }
    if let Some(v) = get_ci(b, "threshold") {
        let (lo, hi) = THRESHOLD_RANGE;
        let t = ps_string(v).trim().parse::<f64>().ok().filter(|t| (lo..=hi).contains(t));
        let Some(t) = t else {
            return Err(ApiError::User(format!("判定の厳しさは {lo}〜{hi} で入れてください")));
        };
        // [Math]::Round($t, 2)（.NET は 100 倍して偶数への丸め）
        set_ci(o, "Threshold", json!((t * 100.0).round_ties_even() / 100.0));
    }
    if let Some(v) = get_ci(b, "sources") {
        set_ci(o, "Sources", json!(rooted(clean_list(v), "気になるリストのファイル")?));
    }
    if let Some(v) = get_ci(b, "gameDirs") {
        set_ci(o, "GameDirs", json!(rooted(clean_list(v), "ゲームフォルダ")?));
    }
    if let Some(v) = get_ci(b, "bookmarkFolder") {
        set_ci(o, "BookmarkFolder", json!(ps_string(v)));
    }
    if let Some(v) = get_ci(b, "extensionReady") {
        set_ci(o, "ExtensionReady", json!(strict_bool(Some(v), "extensionReady", None)?));
    }
    let text = serde_json::to_string_pretty(&raw).map_err(|e| ApiError::Bug(e.to_string()))?;
    fsx::write_text_safely(&app.paths.settings, &text).map_err(|e| ApiError::Bug(format!("設定を保存できません: {e}")))?;
    Ok(json!(to_dto(&raw)?).into())
}

/// [int]::TryParse（前後の空白と + - を許す）
fn parse_dotnet_int(s: &str) -> Option<i32> {
    let t = s.trim();
    let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse().ok()
}

// ---------- ブラウザのブックマーク ----------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BrowserBookmarks {
    pub label: String,
    pub path: String,
}

/// このPCにある Chrome / Edge の Bookmarks ファイルを探す（プロフィール名つき）
pub fn find_browser_bookmarks() -> Vec<BrowserBookmarks> {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return Vec::new();
    };
    let local = PathBuf::from(local);
    let mut out = Vec::new();
    for (name, rel) in [("Chrome", r"Google\Chrome\User Data"), ("Edge", r"Microsoft\Edge\User Data")] {
        let root = local.join(rel);
        if !root.exists() {
            continue;
        }
        // プロフィールのフォルダ名 → 表示名（フォルダ名は大文字小文字を区別しない）
        let mut names = std::collections::HashMap::new();
        if let Ok(Value::Object(ls)) = read_json(&root.join("Local State"))
            && let Some(Value::Object(cache)) = ls.get("profile").and_then(|p| p.get("info_cache"))
        {
            for (dir, info) in cache {
                if let Some(n) = info.get("name").filter(|n| truthy(n)) {
                    names.insert(dir.to_lowercase(), ps_string(n));
                }
            }
        }
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        for e in entries.flatten() {
            let Ok(meta) = e.metadata() else { continue };
            // Get-ChildItem は隠し・システムのフォルダを出さない
            const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
            if !meta.is_dir() || meta.file_attributes() & HIDDEN_OR_SYSTEM != 0 {
                continue;
            }
            let bm = e.path().join("Bookmarks");
            if bm.exists() {
                let dir = e.file_name().to_string_lossy().into_owned();
                let label = format!("{name} - {}", names.get(&dir.to_lowercase()).cloned().unwrap_or(dir));
                out.push(BrowserBookmarks {
                    label,
                    path: bm.to_string_lossy().into_owned(),
                });
            }
        }
    }
    out
}

/// Bookmarks のファイルとして読めるか（roots がある）
pub fn is_bookmarks_file(path: &Path) -> bool {
    matches!(read_json(path), Ok(Value::Object(o)) if o.get("roots").is_some_and(|r| !r.is_null()))
}

/// Bookmarks の中のフォルダを「ブックマーク バー / DLsite気になる」のような道順つきで列挙する
pub fn bookmark_folder_paths(path: &Path) -> Result<Vec<String>, String> {
    let json = read_json(path)?;
    fn visit(node: &Value, prefix: &str, out: &mut Vec<String>) {
        let Some(children) = node.get("children") else { return };
        for c in items(children) {
            if c.get("type").map(ps_string).is_some_and(|t| t.eq_ignore_ascii_case("folder")) {
                let p = format!("{prefix} / {}", c.get("name").map(ps_string).unwrap_or_default());
                out.push(p.clone());
                visit(c, &p, out);
            }
        }
    }
    let mut out = Vec::new();
    if let Some(Value::Object(roots)) = json.get("roots") {
        for r in roots.values() {
            if r.is_object() && r.get("children").is_some_and(truthy) {
                visit(r, &r.get("name").map(ps_string).unwrap_or_default(), &mut out);
            }
        }
    }
    Ok(out)
}

pub fn register(app: &mut App) {
    app.route("GET", "/api/settings", |app, _| Ok(json!(current(app)?).into()));
    app.route("PUT", "/api/settings", |app, req| {
        put_settings(app, req.body.as_ref().unwrap_or(&Value::Null))
    });
    app.route("GET", "/api/browser-bookmarks", |_, _| {
        Ok(json!({ "items": find_browser_bookmarks() }).into())
    });
    app.route("GET", "/api/bookmark-folders", |_, req| {
        let src = req.query.get("source").cloned().unwrap_or_default();
        let p = Path::new(&src);
        if src.is_empty() || !p.is_file() {
            return Err(ApiError::User("そのブックマークのファイルが見つかりません".into()));
        }
        if !is_bookmarks_file(p) {
            return Ok(json!({ "folders": [] }).into());
        }
        let folders = bookmark_folder_paths(p).map_err(ApiError::Bug)?;
        Ok(json!({ "folders": folders }).into())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dto_from_old_file() {
        let raw = json!({ "sources": "C:\\架空\\Bookmarks", "GameDirs": ["", "D:\\架空", null], "Depth": "3", "Threshold": 0, "ExtensionReady": 1 });
        let s = to_dto(&raw).unwrap();
        assert_eq!(s.sources, vec!["C:\\架空\\Bookmarks"]);
        assert_eq!(s.game_dirs, vec!["D:\\架空"]);
        assert_eq!((s.depth, s.threshold, s.extension_ready), (3, 0.6, true));
        assert_eq!(s.bookmark_folder, "");
        let d = to_dto(&Value::Null).unwrap();
        assert_eq!((d.depth, d.threshold, d.sources.len()), (2, 0.6, 0));
    }

    #[test]
    fn clean_and_ints() {
        assert_eq!(clean_list(&json!([" C:\\a ", "", "c:\\A", "C:\\b"])), vec!["C:\\a", "C:\\b"]);
        assert_eq!(clean_list(&json!("C:\\x")), vec!["C:\\x"]);
        assert_eq!(parse_dotnet_int(" +3 "), Some(3));
        assert_eq!(parse_dotnet_int("3.5"), None);
        // 5.1 の ConvertFrom-Json は 3.0 を decimal で読み、[string] は "3.0" になる（TryParse は通らない）
        assert_eq!(parse_dotnet_int(&ps_string(&json!(3.0))), None);
    }

    #[test]
    fn folder_paths() {
        let p = std::env::temp_dir().join(format!("owned-web-test-bm-{}.json", std::process::id()));
        std::fs::write(
            &p,
            "\u{feff}{\"roots\":{\"bookmark_bar\":{\"name\":\"バー\",\"type\":\"folder\",\"children\":[{\"name\":\"棚\",\"type\":\"folder\",\"children\":[{\"name\":\"奥\",\"type\":\"Folder\"}]},{\"type\":\"url\",\"url\":\"x\"}]},\"other\":{\"name\":\"その他\",\"children\":[]},\"sync_transaction_version\":\"1\"}}",
        )
        .unwrap();
        assert!(is_bookmarks_file(&p));
        assert_eq!(bookmark_folder_paths(&p).unwrap(), vec!["バー / 棚", "バー / 棚 / 奥"]);
        let _ = std::fs::remove_file(&p);
    }
}
