// 画面なしの判定（owned-web-core.ps1 と同じ）：合言葉、要求の確かめ、画面のファイル・表紙の場所、種類、304 の判定

use owned_core::pathsep::{SEP, SEP_STR};
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

/// 起動のたびに作る合言葉（32 バイトの乱数の 16 進）
pub fn new_token() -> String {
    hex(&random_bytes::<32>())
}

pub use owned_core::ids::{hex, random_bytes};

#[derive(Debug, PartialEq, Eq)]
pub struct Rejection {
    pub status: u16,
    pub reason: &'static str,
}

/// 要求を受けてよいか（Test-WebRequest）。
///   Host は 127.0.0.1:<port> だけ（DNS rebinding 対策。localhost も受けない）
///   /api/ は合言葉が要る。画面からの要求は Origin が自分のもの（または Origin なし）だけ。
///   /api/as-results は AS Patch Finder（anime-sharing.com のページ）から来るので Origin は見ず、合言葉で受ける
///   それ以外（画面のファイル）は GET・HEAD だけ、合言葉なしで受ける
pub fn check_request(host: &str, origin: &str, token: &str, path: &str, method: &str, port: u16, expected: &str) -> Result<(), Rejection> {
    let me = format!("127.0.0.1:{port}");
    if host != me {
        return Err(Rejection {
            status: 403,
            reason: "Host が違います",
        });
    }
    if path.starts_with("/api/") {
        if token.is_empty() || expected.is_empty() || token != expected {
            return Err(Rejection {
                status: 403,
                reason: "合言葉が違います",
            });
        }
        if path != "/api/as-results" && !origin.is_empty() && origin != format!("http://{me}") {
            return Err(Rejection {
                status: 403,
                reason: "ほかのページからの要求です",
            });
        }
        return Ok(());
    }
    if method != "GET" && method != "HEAD" {
        return Err(Rejection {
            status: 405,
            reason: "GET だけです",
        });
    }
    Ok(())
}

/// HTTP で受ける道順（ほかは 404）。画面（GPUI）は同じプロセスの中で dispatch を呼ぶので、ここは通らない。
///   POST /api/as-results：拡張機能（AS Patch Finder）が結果を送る
///   POST /api/show：2 つ目の起動が「窓を前に出して」と頼む
///   GET /api/ping：-NoBrowser（テスト）のとき、動いているか確かめ、合図にする
/// テストで exe を HTTP から操作するときは -TestApi を付ける（全部受ける）
const OPEN_OVER_HTTP: &[(&str, &str)] = &[("POST", "/api/as-results"), ("POST", "/api/show"), ("GET", "/api/ping")];

pub fn open_over_http(method: &str, path: &str) -> bool {
    OPEN_OVER_HTTP.iter().any(|&(m, p)| m == method && p == path)
}

/// %XX をほどく（Uri.UnescapeDataString）。UTF-8 にならないところは � にする
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// URL のパスを web/ の中のファイルにする。web/ の外・ないファイル・フォルダは None
pub fn resolve_web_file(web_root: &Path, url_path: &str) -> Option<PathBuf> {
    let mut rel = percent_decode(url_path);
    if rel.is_empty() || rel == "/" {
        rel = "/index.html".into();
    }
    let rel = rel.replace(['/', '\\'], SEP_STR);
    let rel = rel.trim_start_matches(SEP);
    let root = std::path::absolute(web_root).ok()?;
    let root_text = format!("{}{SEP}", root.to_string_lossy().trim_end_matches(SEP));
    let full = std::path::absolute(Path::new(&root_text).join(rel)).ok()?;
    let full_text = full.to_string_lossy();
    if !full_text.to_lowercase().starts_with(&root_text.to_lowercase()) {
        return None;
    }
    full.is_file().then_some(full)
}

static COVER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^/covers/((?:(?:RJ|VJ|BJ|RE)\d{6,8}|Steam_\d+|FANZA_[a-z0-9_]+|BOOTH_\d+|Getchu_\d+|DiGiket_ITM\d+)\.(?:jpg|png|webp))$",
    )
    .unwrap()
});

/// URL のパス /covers/<番号>.(jpg|png|webp) を表紙の置き場の中のファイルにする。形が違う・ないものは None
/// （名前の形を決めてあるので、.. や index.json は通らない）
pub fn resolve_cover_file(cover_dir: &Path, url_path: &str) -> Option<PathBuf> {
    let c = COVER_RE.captures(url_path)?;
    let full = cover_dir.join(&c[1]);
    full.is_file().then_some(full)
}

/// If-Modified-Since（RFC 1123 の日時）より後に変わっていなければ true。読めない・ないときは false（全部返す）
pub fn not_modified(if_modified_since: &str, last_write: SystemTime) -> bool {
    let s = if_modified_since.trim();
    if s.is_empty() {
        return false;
    }
    let Ok(since) = httpdate::parse_http_date(s) else { return false };
    // Last-Modified は秒までなので、秒未満を切り捨てて比べる
    let secs = last_write.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let since_secs = since.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    secs <= since_secs
}

pub fn content_type(path: &Path) -> &'static str {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Duration;

    const T: &str = "abc";

    #[test]
    fn token_is_64_hex() {
        let t = new_token();
        assert_eq!(t.len(), 64);
        assert!(t.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(t, new_token());
    }

    #[test]
    fn request_checks_match_powershell() {
        let ok = |h, o, t, p, m| check_request(h, o, t, p, m, 18731, T);
        assert!(ok("127.0.0.1:18731", "", T, "/api/ping", "GET").is_ok());
        assert!(ok("127.0.0.1:18731", "http://127.0.0.1:18731", T, "/api/ping", "GET").is_ok());
        assert_eq!(
            ok("localhost:18731", "", T, "/api/ping", "GET").unwrap_err().reason,
            "Host が違います"
        );
        assert_eq!(
            ok("127.0.0.1:18731", "", "", "/api/ping", "GET").unwrap_err().reason,
            "合言葉が違います"
        );
        assert_eq!(ok("127.0.0.1:18731", "", "ABC", "/api/ping", "GET").unwrap_err().status, 403);
        assert_eq!(
            ok("127.0.0.1:18731", "https://evil.invalid", T, "/api/ping", "GET")
                .unwrap_err()
                .reason,
            "ほかのページからの要求です"
        );
        assert!(ok("127.0.0.1:18731", "https://www.anime-sharing.com", T, "/api/as-results", "POST").is_ok());
        assert!(ok("127.0.0.1:18731", "", "", "/index.html", "GET").is_ok());
        assert!(ok("127.0.0.1:18731", "", "", "/", "HEAD").is_ok());
        assert_eq!(ok("127.0.0.1:18731", "", "", "/", "POST").unwrap_err().status, 405);
        // 合言葉がまだない（空）ときは、空の合言葉でも通さない
        assert!(check_request("127.0.0.1:1", "", "", "/api/ping", "GET", 1, "").is_err());
    }

    #[test]
    fn only_three_paths_over_http() {
        assert!(open_over_http("POST", "/api/as-results"));
        assert!(open_over_http("POST", "/api/show"));
        assert!(open_over_http("GET", "/api/ping"));
        assert!(!open_over_http("GET", "/api/as-results"));
        assert!(!open_over_http("GET", "/api/settings"));
        assert!(!open_over_http("POST", "/api/quit"));
        assert!(!open_over_http("GET", "/"));
        assert!(!open_over_http("GET", "/api/ping/"));
    }

    #[test]
    fn decode() {
        assert_eq!(percent_decode("/a%20b/%E6%9E%B6"), "/a b/架");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz%4"), "%zz%4");
    }

    #[test]
    fn web_files_stay_inside_root() {
        let d = std::env::temp_dir().join(format!("owned-web-test-webroot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("web").join("lib")).unwrap();
        fs::write(d.join("web").join("index.html"), "<html>").unwrap();
        fs::write(d.join("web").join("lib").join("a.js"), "x").unwrap();
        fs::write(d.join("secret.txt"), "x").unwrap();
        let root = d.join("web");
        assert!(resolve_web_file(&root, "/").unwrap().ends_with("index.html"));
        assert!(resolve_web_file(&root, "/lib/a.js").is_some());
        assert!(resolve_web_file(&root, "/LIB/A.JS").is_some());
        assert!(resolve_web_file(&root, "/../secret.txt").is_none());
        assert!(resolve_web_file(&root, "/%2e%2e/secret.txt").is_none());
        assert!(resolve_web_file(&root, "/lib").is_none());
        assert!(resolve_web_file(&root, "/nope.js").is_none());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn covers_only_known_names() {
        let d = std::env::temp_dir().join(format!("owned-web-test-covers-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        for n in ["RJ01000001.jpg", "Steam_1234560.png", "FANZA_d_123456.webp", "index.json"] {
            fs::write(d.join(n), "x").unwrap();
        }
        assert!(resolve_cover_file(&d, "/covers/RJ01000001.jpg").is_some());
        assert!(resolve_cover_file(&d, "/covers/rj01000001.JPG").is_some());
        assert!(resolve_cover_file(&d, "/covers/Steam_1234560.png").is_some());
        assert!(resolve_cover_file(&d, "/covers/FANZA_d_123456.webp").is_some());
        assert!(resolve_cover_file(&d, "/covers/index.json").is_none());
        assert!(resolve_cover_file(&d, "/covers/../x.jpg").is_none());
        assert!(resolve_cover_file(&d, "/covers/RJ01000002.jpg").is_none());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn not_modified_compares_seconds() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_millis(1_700_000_000_500);
        let same = httpdate::fmt_http_date(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
        let before = httpdate::fmt_http_date(SystemTime::UNIX_EPOCH + Duration::from_secs(1_699_999_999));
        assert!(not_modified(&same, t));
        assert!(!not_modified(&before, t));
        assert!(!not_modified("", t));
        assert!(!not_modified("きのう", t));
    }

    #[test]
    fn types() {
        assert_eq!(content_type(Path::new("a.HTML")), "text/html; charset=utf-8");
        assert_eq!(content_type(Path::new("a.webp")), "image/webp");
        assert_eq!(content_type(Path::new("a")), "application/octet-stream");
    }
}
