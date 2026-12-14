// 画面から App の操作を呼ぶ。Web 版と同じ道順（/api/…）を、HTTP を通さずに同じプロセスの中の dispatch で呼ぶ
// （docs/dev/gpui-migration-design.md：最初は JSON のまま。あとで型のある操作に置き換える）。
// dispatch は待つことがある（フォルダを選ぶ窓など）ので、画面のスレッドでは呼ばず、裏のスレッドから呼ぶ

use owned_app::server::{self, App, Incoming};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone)]
pub struct Api {
    app: Arc<App>,
}

impl Api {
    pub fn new(app: Arc<App>) -> Api {
        Api { app }
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    /// 道順を呼ぶ。path には ?a=b を付けてよい。失敗（400 以上）は、画面に出す文言を Err で返す
    pub fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let incoming = Incoming {
            method: method.to_string(),
            path: path.to_string(),
            query: server::parse_query(query),
            // 合言葉と待ち受けの場所は本物と同じに付ける（dispatch の確かめをそのまま通す）
            host: format!("127.0.0.1:{}", self.app.port),
            origin: String::new(),
            token: self.app.token.clone(),
            body: body.map(|b| serde_json::to_vec(b).unwrap_or_default()).unwrap_or_default(),
        };
        let out = server::dispatch(&self.app, incoming);
        let v: Value = serde_json::from_slice(&out.body).unwrap_or(Value::Null);
        if out.status >= 400 {
            Err(v["error"]
                .as_str()
                .map_or_else(|| format!("失敗しました（{}）", out.status), str::to_string))
        } else {
            Ok(v)
        }
    }

    pub fn get(&self, path: &str) -> Result<Value, String> {
        self.call("GET", path, None)
    }
}

/// AS のページを Edge で開く（AS Patch Finder は Edge の拡張機能）。Edge で開けなければ、ふだんのブラウザで開く
pub fn open_in_edge(url: String) {
    std::thread::spawn(move || {
        if !owned_app::winsys::shell_open("msedge.exe", Some(&url)) {
            owned_app::winsys::shell_open(&url, None);
        }
    });
}

/// ふだんのブラウザで開く（Release のページなど）
pub fn open_url(url: String) {
    std::thread::spawn(move || {
        owned_app::winsys::shell_open(&url, None);
    });
}

/// GitHub に最新の Release を尋ね、結果を書く（POST /api/version-check の record）。答えは新しい知らせの状態。
/// 尋ねる間（最大 15 秒）はほかの道順を止めないよう、尋ねるのは道順の外で行う。裏のスレッドから呼ぶ
pub fn check_version_now(api: &Api) -> Result<Value, String> {
    let body = match owned_app::version_check::fetch_latest() {
        Ok((version, url)) => serde_json::json!({ "action": "record", "version": version, "url": url }),
        Err(e) => serde_json::json!({ "action": "record", "error": e }),
    };
    api.call("POST", "/api/version-check", Some(&body))
}

/// URL の ?a=b の値にする（%XX にする）
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_like_encode_uri_component() {
        assert_eq!(encode("C:\\a b\\Bookmarks"), "C%3A%5Ca%20b%5CBookmarks");
        assert_eq!(encode("日"), "%E6%97%A5");
        assert_eq!(encode("a-_.~"), "a-_.~");
    }
}
