// ネットから取る（表紙・作品名）。ureq を使うのはこのクレートだけ

use std::time::Duration;

/// 取った中身と Content-Type
pub struct Fetched {
    pub bytes: Vec<u8>,
    pub content_type: String,
}

/// URL を取る（UA は Mozilla/5.0。cookie・Referer は付けるときだけ）。200 番台でなければ Err
pub fn http_get(url: &str, timeout: Duration, cookie: Option<&str>, referer: Option<&str>) -> Result<Fetched, String> {
    use ureq::tls::TlsConfig;
    // Windows は TLS も証明書も Windows のもの。ほかの OS（テスト用）は rustls と ureq が持つ証明書の一覧
    #[cfg(windows)]
    let tls = {
        use ureq::tls::{RootCerts, TlsProvider};
        TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build()
    };
    #[cfg(not(windows))]
    let tls = TlsConfig::builder().build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent("Mozilla/5.0")
        .tls_config(tls)
        .build()
        .into();
    let mut req = agent.get(url);
    if let Some(c) = cookie {
        req = req.header("Cookie", c);
    }
    if let Some(r) = referer {
        req = req.header("Referer", r);
    }
    let mut res = req.call().map_err(|e| e.to_string())?;
    let content_type = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = res
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    Ok(Fetched { bytes, content_type })
}
