// Ludifolio 自身の新しい版を知らせる道順（data\update-check.json）。中身は crates/core の version_check.rs。
// 道順は 1 つずつ順に動く（serial）ので、GitHub に尋ねる所（fetch_latest）は道順の中では呼ばない。
// 画面が裏のスレッドで尋ね、結果を POST /api/version-check の record で書く

pub use owned_core::version_check::*;

use crate::fsx;
use crate::server::{ApiError, App};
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

/// 新しい版の知らせへの操作
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// 確かめてよい
    Allow,
    /// 自分からは確かめない
    Deny,
    /// 帯を閉じる：今の最新の版は、もう帯に出さない
    Dismiss,
    /// 「更新しました」を見た
    Seen,
    /// 画面が GitHub に尋ねた結果（版・Release のページか、うまくいかなかったわけ）
    Record {
        version: Option<String>,
        url: Option<String>,
        error: Option<String>,
    },
}

impl Action {
    /// GitHub に尋ねた結果（fetch_latest の答え）
    pub fn record(fetched: Result<(String, String), String>) -> Action {
        match fetched {
            Ok((version, url)) => Action::Record {
                version: Some(version),
                url: Some(url),
                error: None,
            },
            Err(e) => Action::Record {
                version: None,
                url: None,
                error: Some(e),
            },
        }
    }
}

/// 今の状態。初めて動いたとき（前の版の記録がない）は、今の版を覚えるだけ（「更新しました」は出さない）
pub fn status(app: &App) -> Result<View, ApiError> {
    let mut s = read_state(app);
    if s.last_run.is_none() {
        s.last_run = Some(CURRENT.to_string());
        save_state(app, &s)?;
    }
    Ok(view(&s, CURRENT, now()))
}

/// 操作して保存する。答えは操作したあとの状態
pub fn act(app: &App, a: &Action) -> Result<View, ApiError> {
    let mut s = read_state(app);
    match a {
        Action::Allow => s.allow = Some(true),
        Action::Deny => s.allow = Some(false),
        Action::Dismiss => s.dismissed = s.latest.clone(),
        Action::Seen => s.last_run = Some(CURRENT.to_string()),
        Action::Record { version, url, error } => {
            let result = match (version.as_deref(), error.as_deref()) {
                (Some(v), _) if parse_version(v).is_some() => {
                    let v = v.trim_start_matches(['v', 'V']).to_string();
                    let url = url
                        .as_deref()
                        .filter(|u| u.starts_with("https://github.com/"))
                        .map_or_else(|| release_page(&v), str::to_string);
                    Ok((v, url))
                }
                (_, Some(e)) => Err(e.to_string()),
                _ => return Err(ApiError::User("確かめた結果がありません".into())),
            };
            record(&mut s, now(), result);
        }
    }
    save_state(app, &s)?;
    Ok(view(&s, CURRENT, now()))
}

/// POST /api/version-check の中身を読む
fn action_of(b: &Value) -> Result<Action, ApiError> {
    let text = |key: &str| b[key].as_str().map(str::to_string);
    Ok(match b["action"].as_str().unwrap_or("") {
        "allow" => Action::Allow,
        "deny" => Action::Deny,
        "dismiss" => Action::Dismiss,
        "seen" => Action::Seen,
        "record" => Action::Record {
            version: text("version"),
            url: text("url"),
            error: text("error"),
        },
        other => return Err(ApiError::User(format!("知らない操作です（{other}）"))),
    })
}

pub fn register(app: &mut App) {
    app.route("GET", "/api/version-check", |app, _| Ok(json!(status(app)?).into()));
    app.route("POST", "/api/version-check", |app, req| {
        let a = action_of(req.body.as_ref().unwrap_or(&Value::Null))?;
        Ok(json!(act(app, &a)?).into())
    });
}
