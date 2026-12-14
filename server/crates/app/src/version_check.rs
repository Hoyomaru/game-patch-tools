// Ludifolio 自身の新しい版を知らせる道順（data\update-check.json）。中身は crates/core の version_check.rs。
// 道順は 1 つずつ順に動く（serial）ので、GitHub に尋ねる所（fetch_latest）は道順の中では呼ばない。
// 画面が裏のスレッドで尋ね、結果を POST /api/version-check の record で書く

pub use owned_core::version_check::*;

use crate::fsx;
use crate::server::{ApiError, ApiResult, App};
use crate::settings::read_json;
use serde_json::{Value, json};

/// 今の Ludifolio の版（server/Cargo.toml の workspace の版。edge-extension/manifest.json の版とそろえる）
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// 状態を読む。ないときは空。壊れていたら横に写しを残して空から続ける
fn read_state(app: &App) -> State {
    let path = &app.paths.version_check;
    if !path.exists() {
        return State::default();
    }
    match read_json(path).ok().and_then(|v| serde_json::from_value(v).ok()) {
        Some(s) => s,
        None => {
            let _ = fsx::save_broken_copy(path);
            State::default()
        }
    }
}

fn save_state(app: &App, s: &State) -> Result<(), ApiError> {
    let text = serde_json::to_string_pretty(s).map_err(|e| ApiError::Bug(e.to_string()))?;
    fsx::write_text_safely(&app.paths.version_check, &text)
        .map_err(|e| ApiError::Bug(format!("新しい版の知らせの状態を保存できません: {e}")))
}

fn answer(s: &State) -> ApiResult {
    Ok(json!(view(s, CURRENT, now())).into())
}

fn post(app: &App, b: &Value) -> ApiResult {
    let mut s = read_state(app);
    match b["action"].as_str().unwrap_or("") {
        "allow" => s.allow = Some(true),
        "deny" => s.allow = Some(false),
        // 帯を閉じる：今の最新の版は、もう帯に出さない
        "dismiss" => s.dismissed = s.latest.clone(),
        // 「更新しました」を見た
        "seen" => s.last_run = Some(CURRENT.to_string()),
        // 画面が GitHub に尋ねた結果
        "record" => {
            let result = match (b["version"].as_str(), b["error"].as_str()) {
                (Some(v), _) if parse_version(v).is_some() => {
                    let v = v.trim_start_matches(['v', 'V']).to_string();
                    let url = b["url"]
                        .as_str()
                        .filter(|u| u.starts_with("https://github.com/"))
                        .map_or_else(|| release_page(&v), str::to_string);
                    Ok((v, url))
                }
                (_, Some(e)) => Err(e.to_string()),
                _ => return Err(ApiError::User("確かめた結果がありません".into())),
            };
            record(&mut s, now(), result);
        }
        other => return Err(ApiError::User(format!("知らない操作です（{other}）"))),
    }
    save_state(app, &s)?;
    answer(&s)
}

pub fn register(app: &mut App) {
    app.route("GET", "/api/version-check", |app, _| {
        let mut s = read_state(app);
        // 初めて動いたとき（前の版の記録がない）は、今の版を覚えるだけ（「更新しました」は出さない）
        if s.last_run.is_none() {
            s.last_run = Some(CURRENT.to_string());
            save_state(app, &s)?;
        }
        answer(&s)
    });
    app.route("POST", "/api/version-check", |app, req| {
        post(app, req.body.as_ref().unwrap_or(&Value::Null))
    });
}
