// 設定（owned-gui-settings.json。前の画面のときからの名前のまま）と、ブラウザのブックマーク（owned-web-routes.ps1 の設定の道順、
// owned-core.ps1 の Find-BrowserBookmarks・Get-BookmarkFolderPaths・Test-BookmarksFile）
// 中身（App を使わない所）は crates/core の settings.rs にある。ここは道順など App を使う所だけ

pub use owned_core::settings::*;

use crate::fsx;
use crate::server::{ApiError, ApiResult, App};
use crate::values::{get_ci, ps_string, set_ci, strict_bool, truthy};
use serde_json::{Map, Value, json};
use std::path::Path;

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

/// 今の設定（道順と裏の処理の両方から使う）
pub fn current(app: &App) -> Result<Settings, ApiError> {
    to_dto(&read_raw(app))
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
