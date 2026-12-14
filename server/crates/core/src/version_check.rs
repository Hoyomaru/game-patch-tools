// Ludifolio 自身の新しい版を知らせる（知らせるだけ。入れ替えはしない）。
// GitHub の releases/latest を 7 日に 1 回まで読み、tag_name と自分の版を比べる。確かめてよいかは最初に尋ねる。
// 状態は data\update-check.json に置く。ここは比べる・決める・読むだけで、ネットに出るのは fetch_latest だけ
// （「更新」の画面（updates.rs）は AS の作品の新しい版のことで、別のもの）

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// 最新の Release を読む所（GitHub の API）
pub const LATEST_URL: &str = "https://api.github.com/repos/Hoyomaru/ludifolio/releases/latest";
/// ある版の Release のページ
pub fn release_page(version: &str) -> String {
    format!("https://github.com/Hoyomaru/ludifolio/releases/tag/v{version}")
}
/// 自分から確かめに行く間（秒。7 日）
pub const EVERY_SECS: i64 = 7 * 24 * 60 * 60;

/// data\update-check.json の中身
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    /// 確かめてよいか（None はまだ尋ねていない）
    pub allow: Option<bool>,
    /// 最後に確かめた時（UNIX 秒）。うまくいかなかったときも入れる（すぐに何度も確かめに行かないため）
    pub last_check: Option<i64>,
    /// 最後に確かめたときの最新の版（"3.2.0"）と、その Release のページ
    pub latest: Option<String>,
    pub latest_url: Option<String>,
    /// 最後に確かめたときに失敗したわけ（うまくいけば None）
    pub last_error: Option<String>,
    /// 「閉じる」を押した新しい版（これより新しい版が出るまで、帯を出さない）
    pub dismissed: Option<String>,
    /// 前に動いた Ludifolio の版（上がっていたら「更新しました」を 1 回出す）
    pub last_run: Option<String>,
}

/// 画面に出すもの
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// 今の Ludifolio の版
    pub current: String,
    /// 確かめてよいかを尋ねる
    pub ask: bool,
    pub allow: Option<bool>,
    /// 帯に出す新しい版（閉じたものは出さない）
    pub newer: Option<String>,
    pub newer_url: Option<String>,
    /// 最後に確かめたときの最新（帯を閉じていても、設定の画面に出す）
    pub latest: Option<String>,
    /// 前に動いたのより版が上がっていたら、その版（「更新しました」を出す）
    pub updated: Option<String>,
    pub last_check: Option<i64>,
    pub last_error: Option<String>,
    /// 自分から確かめに行く時か（確かめてよい・7 日たった）
    pub due: bool,
}

/// "v3.1.0"・"3.1.0" を (3, 1, 0) に。足りない所は 0（"3.1" → (3, 1, 0)）。数でなければ None
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim();
    let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
    let mut parts = s.split('.');
    let mut n = [0u64; 3];
    for (i, slot) in n.iter_mut().enumerate() {
        match parts.next() {
            Some(p) => *slot = p.parse().ok()?,
            None if i > 0 => break,
            None => return None,
        }
    }
    if parts.next().is_some() {
        return None;
    }
    Some((n[0], n[1], n[2]))
}

/// a が b より新しいか（どちらかが読めなければ false）
pub fn is_newer(a: &str, b: &str) -> bool {
    matches!((parse_version(a), parse_version(b)), (Some(x), Some(y)) if x > y)
}

/// "v3.1.0" → "3.1.0"
fn bare(v: &str) -> String {
    let v = v.trim();
    v.strip_prefix(['v', 'V']).unwrap_or(v).to_string()
}

/// 自分から確かめに行く時か
pub fn due(s: &State, now: i64) -> bool {
    s.allow == Some(true) && s.last_check.is_none_or(|t| now - t >= EVERY_SECS || now < t)
}

pub fn view(s: &State, current: &str, now: i64) -> View {
    let newer = s
        .latest
        .clone()
        .filter(|l| is_newer(l, current) && !s.dismissed.as_deref().is_some_and(|d| !is_newer(l, d)));
    View {
        current: current.to_string(),
        ask: s.allow.is_none(),
        allow: s.allow,
        newer_url: newer.as_ref().map(|v| s.latest_url.clone().unwrap_or_else(|| release_page(v))),
        newer,
        latest: s.latest.clone(),
        updated: s.last_run.as_deref().filter(|r| is_newer(current, r)).map(|_| current.to_string()),
        last_check: s.last_check,
        last_error: s.last_error.clone(),
        due: due(s, now),
    }
}

/// GitHub の答え（releases/latest の JSON）から (版, ページ)。tag_name が版の形でなければ Err
pub fn parse_latest(body: &str) -> Result<(String, String), String> {
    let v: Value = serde_json::from_str(body).map_err(|_| "GitHub の答えを読めません".to_string())?;
    let tag = v["tag_name"].as_str().unwrap_or("");
    if parse_version(tag).is_none() {
        return Err(format!("GitHub の答えに版がありません（{tag}）"));
    }
    let version = bare(tag);
    let url = v["html_url"]
        .as_str()
        .filter(|u| u.starts_with("https://github.com/"))
        .map_or_else(|| release_page(&version), str::to_string);
    Ok((version, url))
}

/// 確かめた結果を状態に入れる（うまくいかなくても、確かめた時は入れる）
pub fn record(s: &mut State, now: i64, result: Result<(String, String), String>) {
    s.last_check = Some(now);
    match result {
        Ok((version, url)) => {
            s.latest = Some(version);
            s.latest_url = Some(url);
            s.last_error = None;
        }
        Err(e) => s.last_error = Some(e),
    }
}

/// GitHub に最新の Release を尋ねる（送るのはこの要求だけ。Ludifolio の版や作品のことは送らない）
pub fn fetch_latest() -> Result<(String, String), String> {
    let f = net::http_get(LATEST_URL, Duration::from_secs(15), None, None).map_err(|e| format!("GitHub に尋ねられませんでした（{e}）"))?;
    parse_latest(&String::from_utf8_lossy(&f.bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 60 * 60;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v3.1.0"), Some((3, 1, 0)));
        assert_eq!(parse_version("3.10"), Some((3, 10, 0)));
        assert_eq!(parse_version(" V12 "), Some((12, 0, 0)));
        for bad in ["", "v", "3.1.0-beta", "3.1.0.1", "a.b.c", "3..1"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
        assert!(is_newer("3.10.0", "3.9.9"));
        assert!(is_newer("v4.0.0", "3.99.0"));
        assert!(!is_newer("3.1.0", "v3.1.0"));
        assert!(!is_newer("3.0.9", "3.1.0"));
        assert!(!is_newer("x", "3.1.0"));
    }

    #[test]
    fn due_only_when_allowed_and_seven_days_passed() {
        let mut s = State::default();
        assert!(!due(&s, 100), "まだ尋ねていない");
        s.allow = Some(false);
        assert!(!due(&s, 100), "確かめない");
        s.allow = Some(true);
        assert!(due(&s, 100), "まだ一度も確かめていない");
        s.last_check = Some(100);
        assert!(!due(&s, 100 + 7 * DAY - 1));
        assert!(due(&s, 100 + 7 * DAY));
        assert!(due(&s, 50), "時計が戻ったときは確かめ直す");
    }

    #[test]
    fn view_newer_dismissed_and_updated() {
        let mut s = State {
            allow: Some(true),
            ..State::default()
        };
        let v = view(&s, "3.1.0", 0);
        assert!(!v.ask && v.newer.is_none() && v.updated.is_none());
        assert!(view(&State::default(), "3.1.0", 0).ask);

        record(
            &mut s,
            10,
            Ok(("3.2.0".into(), "https://github.com/Hoyomaru/ludifolio/releases/tag/v3.2.0".into())),
        );
        let v = view(&s, "3.1.0", 20);
        assert_eq!(v.newer.as_deref(), Some("3.2.0"));
        assert_eq!(
            v.newer_url.as_deref(),
            Some("https://github.com/Hoyomaru/ludifolio/releases/tag/v3.2.0")
        );
        assert!(!v.due);
        assert!(view(&s, "3.2.0", 20).newer.is_none(), "同じ版なら出さない");

        // 閉じたら、それより新しい版が出るまで出さない（最新は設定の画面のために残る）
        s.dismissed = Some("3.2.0".into());
        let v = view(&s, "3.1.0", 20);
        assert!(v.newer.is_none());
        assert_eq!(v.latest.as_deref(), Some("3.2.0"));
        record(&mut s, 30, Ok(("3.3.0".into(), "https://github.com/x".into())));
        assert_eq!(view(&s, "3.1.0", 40).newer.as_deref(), Some("3.3.0"));

        // 前に動いたのより上がっていたら「更新しました」
        s.last_run = Some("3.0.0".into());
        assert_eq!(view(&s, "3.1.0", 40).updated.as_deref(), Some("3.1.0"));
        s.last_run = Some("3.1.0".into());
        assert!(view(&s, "3.1.0", 40).updated.is_none());
    }

    #[test]
    fn failed_check_keeps_latest_and_waits() {
        let mut s = State {
            allow: Some(true),
            ..State::default()
        };
        record(&mut s, 10, Ok(("3.2.0".into(), "https://github.com/a".into())));
        record(&mut s, 20, Err("つながりません".into()));
        assert_eq!(s.latest.as_deref(), Some("3.2.0"));
        assert_eq!(s.last_error.as_deref(), Some("つながりません"));
        assert!(!due(&s, 21), "失敗しても 7 日は待つ");
        record(&mut s, 30, Ok(("3.2.0".into(), "https://github.com/a".into())));
        assert_eq!(s.last_error, None);
    }

    #[test]
    fn github_answer() {
        let body = r#"{"tag_name":"v3.2.0","html_url":"https://github.com/Hoyomaru/ludifolio/releases/tag/v3.2.0","draft":false}"#;
        assert_eq!(
            parse_latest(body),
            Ok(("3.2.0".into(), "https://github.com/Hoyomaru/ludifolio/releases/tag/v3.2.0".into()))
        );
        // ページが github.com でなければ、自分で作る
        assert_eq!(
            parse_latest(r#"{"tag_name":"v3.2.0","html_url":"https://evil.invalid/"}"#)
                .unwrap()
                .1,
            release_page("3.2.0")
        );
        assert!(parse_latest(r#"{"message":"Not Found"}"#).is_err());
        assert!(parse_latest("<html>").is_err());
    }

    /// 本物の GitHub に尋ねる（ネットが要るので CI では回さない。cargo test -- --ignored で回す）
    #[test]
    #[ignore]
    fn real_github_latest() {
        let (version, url) = fetch_latest().unwrap();
        assert!(parse_version(&version).is_some(), "{version}");
        assert!(url.starts_with("https://github.com/Hoyomaru/ludifolio/releases/"), "{url}");
    }

    #[test]
    fn state_file_shape() {
        let s: State = serde_json::from_str(r#"{"allow":true,"lastCheck":5,"unknown":1}"#).unwrap();
        assert_eq!(s.allow, Some(true));
        assert_eq!(s.last_check, Some(5));
        assert_eq!(serde_json::from_str::<State>("{}").unwrap(), State::default());
    }
}
