// 設定（owned-gui-settings.json。前の画面のときからの名前のまま）と、ブラウザのブックマーク（owned-web-routes.ps1 の設定の道順、
// owned-core.ps1 の Find-BrowserBookmarks・Get-BookmarkFolderPaths・Test-BookmarksFile）
// 中身（App を使わない所）は crates/core の settings.rs にある。ここは道順など App を使う所だけ

pub use owned_core::settings::*;

use crate::fsx;
use crate::server::{ApiError, App};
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

/// 設定の変える所（None は変えない）
#[derive(Debug, Clone, Default)]
pub struct SettingsPatch {
    pub sources: Option<Vec<String>>,
    pub game_dirs: Option<Vec<String>>,
    pub depth: Option<i32>,
    pub threshold: Option<f64>,
    pub bookmark_folder: Option<String>,
    pub extension_ready: Option<bool>,
}

fn depth_error() -> ApiError {
    let (lo, hi) = DEPTH_RANGE;
    ApiError::User(format!("見る深さは {lo}〜{hi} で入れてください"))
}

fn threshold_error() -> ApiError {
    let (lo, hi) = THRESHOLD_RANGE;
    ApiError::User(format!("判定の厳しさは {lo}〜{hi} で入れてください"))
}

/// 設定を変えて保存する。答えは保存したあとの設定
pub fn update(app: &App, p: &SettingsPatch) -> Result<Settings, ApiError> {
    let mut raw = read_raw(app);
    if !raw.is_object() {
        raw = Value::Object(Map::new());
    }
    let o = raw.as_object_mut().expect("上で object にした");
    if let Some(d) = p.depth {
        let (lo, hi) = DEPTH_RANGE;
        if !(lo..=hi).contains(&d) {
            return Err(depth_error());
        }
        set_ci(o, "Depth", json!(d));
    }
    if let Some(t) = p.threshold {
        let (lo, hi) = THRESHOLD_RANGE;
        if !(lo..=hi).contains(&t) {
            return Err(threshold_error());
        }
        // [Math]::Round($t, 2)（.NET は 100 倍して偶数への丸め）
        set_ci(o, "Threshold", json!((t * 100.0).round_ties_even() / 100.0));
    }
    if let Some(v) = &p.sources {
        set_ci(o, "Sources", json!(rooted(clean_list(&json!(v)), "気になるリストのファイル")?));
    }
    if let Some(v) = &p.game_dirs {
        set_ci(o, "GameDirs", json!(rooted(clean_list(&json!(v)), "ゲームフォルダ")?));
    }
    if let Some(v) = &p.bookmark_folder {
        set_ci(o, "BookmarkFolder", json!(v));
    }
    if let Some(v) = p.extension_ready {
        set_ci(o, "ExtensionReady", json!(v));
    }
    let text = serde_json::to_string_pretty(&raw).map_err(|e| ApiError::Bug(e.to_string()))?;
    fsx::write_text_safely(&app.paths.settings, &text).map_err(|e| ApiError::Bug(format!("設定を保存できません: {e}")))?;
    to_dto(&raw)
}

/// PUT /api/settings の中身を読む（項目の名前は大文字小文字を区別しない。数は文字でもよい）
fn patch_of(b: &Value) -> Result<SettingsPatch, ApiError> {
    if !truthy(b) {
        return Err(ApiError::User("変える設定がありません".into()));
    }
    let empty = Map::new();
    let b = b.as_object().unwrap_or(&empty);
    let list = |key: &str| get_ci(b, key).map(clean_list);
    Ok(SettingsPatch {
        sources: list("sources"),
        game_dirs: list("gameDirs"),
        depth: get_ci(b, "depth")
            .map(|v| parse_dotnet_int(&ps_string(v)).ok_or_else(depth_error))
            .transpose()?,
        threshold: get_ci(b, "threshold")
            .map(|v| ps_string(v).trim().parse::<f64>().map_err(|_| threshold_error()))
            .transpose()?,
        bookmark_folder: get_ci(b, "bookmarkFolder").map(ps_string),
        extension_ready: get_ci(b, "extensionReady")
            .map(|v| strict_bool(Some(v), "extensionReady", None))
            .transpose()?,
    })
}

/// ブラウザのブックマークのファイルの中のフォルダ（「バー/フォルダ」の形）。ブラウザのブックマークでなければ空
pub fn bookmark_folders(source: &str) -> Result<Vec<String>, ApiError> {
    let p = Path::new(source);
    if source.is_empty() || !p.is_file() {
        return Err(ApiError::User("そのブックマークのファイルが見つかりません".into()));
    }
    if !is_bookmarks_file(p) {
        return Ok(Vec::new());
    }
    bookmark_folder_paths(p).map_err(ApiError::Bug)
}

pub fn register(app: &mut App) {
    app.route("GET", "/api/settings", |app, _| Ok(json!(current(app)?).into()));
    app.route("PUT", "/api/settings", |app, req| {
        let p = patch_of(req.body.as_ref().unwrap_or(&Value::Null))?;
        Ok(json!(update(app, &p)?).into())
    });
    app.route("GET", "/api/browser-bookmarks", |_, _| {
        Ok(json!({ "items": find_browser_bookmarks() }).into())
    });
    app.route("GET", "/api/bookmark-folders", |_, req| {
        let src = req.query.get("source").cloned().unwrap_or_default();
        Ok(json!({ "folders": bookmark_folders(&src)? }).into())
    });
}
