// 画面のファイルにも API の答えにも付ける、安全のための見出し（owned-web.ps1 の Send-Response と同じもの）。
// Content-Security-Policy: ほかのサイトに埋め込ませない・この画面のファイル以外のスクリプトを動かさない（style 属性は画面の部品が使う）
pub const SECURITY_HEADERS: [(&str, &str); 3] = [
    ("X-Content-Type-Options", "nosniff"),
    (
        "Content-Security-Policy",
        "default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
    ),
    ("Referrer-Policy", "no-referrer"),
];
