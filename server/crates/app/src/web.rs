// 画面なしの判定（owned-web-core.ps1 から）：合言葉、要求の確かめ、表紙の場所。HTTP で受ける 3 本は server::dispatch

use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// 起動のたびに作る合言葉（32 バイトの乱数の 16 進）
pub fn new_token() -> String {
    hex(&random_bytes::<32>())
}

pub use ludifolio_core::ids::{hex, random_bytes};

#[derive(Debug, PartialEq, Eq)]
pub struct Rejection {
    pub status: u16,
    pub reason: &'static str,
}

/// 要求を受けてよいか（Test-WebRequest）。
///   Host は 127.0.0.1:<port> だけ（DNS rebinding 対策。localhost も受けない）
///   どの要求も合言葉が要る。Origin は自分のもの（または Origin なし）だけ。
///   /api/as-results は AS Patch Finder（anime-sharing.com のページ）から来るので Origin は見ず、合言葉で受ける
pub fn check_request(host: &str, origin: &str, token: &str, path: &str, port: u16, expected: &str) -> Result<(), Rejection> {
    let me = format!("127.0.0.1:{port}");
    if host != me {
        return Err(Rejection {
            status: 403,
            reason: "Host が違います",
        });
    }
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
    Ok(())
}

static COVER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^/covers/((?:(?:RJ|VJ|BJ|RE)\d{6,8}|Steam_\d+|FANZA_[a-z0-9_]+|BOOTH_\d+|Getchu_\d+|DiGiket_ITM\d+|(?:Melonbooks|Toranoana|Gyutto|Fantia)_\d+)\.(?:jpg|png|webp))$",
    )
    .unwrap()
});

/// 目録の表紙の欄のパス /covers/<番号>.(jpg|png|webp) を、表紙の置き場の中のファイルにする。
/// 形が違う・ないものは None（名前の形を決めてあるので、.. や index.json は通らない）
pub fn resolve_cover_file(cover_dir: &Path, url_path: &str) -> Option<PathBuf> {
    let c = COVER_RE.captures(url_path)?;
    let full = cover_dir.join(&c[1]);
    full.is_file().then_some(full)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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
        let ok = |h, o, t, p| check_request(h, o, t, p, 18731, T);
        assert!(ok("127.0.0.1:18731", "", T, "/api/ping").is_ok());
        assert!(ok("127.0.0.1:18731", "http://127.0.0.1:18731", T, "/api/ping").is_ok());
        assert_eq!(ok("localhost:18731", "", T, "/api/ping").unwrap_err().reason, "Host が違います");
        assert_eq!(ok("127.0.0.1:18731", "", "", "/api/ping").unwrap_err().reason, "合言葉が違います");
        assert_eq!(ok("127.0.0.1:18731", "", "ABC", "/api/ping").unwrap_err().status, 403);
        assert_eq!(
            ok("127.0.0.1:18731", "https://evil.invalid", T, "/api/ping").unwrap_err().reason,
            "ほかのページからの要求です"
        );
        assert!(ok("127.0.0.1:18731", "https://www.anime-sharing.com", T, "/api/as-results").is_ok());
        // 画面のファイルはもうないので、/api/ の外も合言葉が要る
        assert_eq!(ok("127.0.0.1:18731", "", "", "/").unwrap_err().status, 403);
        // 合言葉がまだない（空）ときは、空の合言葉でも通さない
        assert!(check_request("127.0.0.1:1", "", "", "/api/ping", 1, "").is_err());
    }

    #[test]
    fn covers_only_known_names() {
        let d = std::env::temp_dir().join(format!("owned-web-test-covers-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        for n in [
            "RJ01000001.jpg",
            "Steam_1234560.png",
            "FANZA_d_123456.webp",
            "Fantia_123456.jpg",
            "index.json",
        ] {
            fs::write(d.join(n), "x").unwrap();
        }
        assert!(resolve_cover_file(&d, "/covers/RJ01000001.jpg").is_some());
        assert!(resolve_cover_file(&d, "/covers/rj01000001.JPG").is_some());
        assert!(resolve_cover_file(&d, "/covers/Steam_1234560.png").is_some());
        assert!(resolve_cover_file(&d, "/covers/FANZA_d_123456.webp").is_some());
        assert!(resolve_cover_file(&d, "/covers/Fantia_123456.jpg").is_some());
        assert!(resolve_cover_file(&d, "/covers/index.json").is_none());
        assert!(resolve_cover_file(&d, "/covers/../x.jpg").is_none());
        assert!(resolve_cover_file(&d, "/covers/RJ01000002.jpg").is_none());
        let _ = fs::remove_dir_all(&d);
    }
}
