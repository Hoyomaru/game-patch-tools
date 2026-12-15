// DLsite 以外のお店（Steam・FANZA・BOOTH・Getchu・DiGiket・メロンブックス・とらのあな・Gyutto・Fantia）の番号と、
// ネットから取る部品（owned-stores.ps1 と、owned-library.ps1 の Get-CoverWebText・Get-WebBytes）。
// 番号の読み取り・作品のページ・作品名（まとめて取るものも）・表紙の画像の URL。
// ネットに送るのは作品の番号だけ（作品名の取得と同じ所）

use crate::values::{get_ci, items, ps_string, truthy};
use crate::wishlist::html_decode;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;
use std::time::Duration;

/// お店の番号の頭（名前の頭に付ける形。大文字小文字もこのとおり）
pub const STORE_PREFIXES: [&str; 9] = [
    "Steam",
    "FANZA",
    "BOOTH",
    "Getchu",
    "DiGiket",
    "Melonbooks",
    "Toranoana",
    "Gyutto",
    "Fantia",
];

/// 番号のわかる DLsite 以外のお店の番号か（大文字小文字を区別する）
pub fn is_store_code(code: &str) -> bool {
    code.split_once(' ').is_some_and(|(p, _)| STORE_PREFIXES.contains(&p))
}

static PAGE_RES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (
            r"(?i)^((?:RJ|VJ|BJ|RE)\d+)$",
            "https://www.dlsite.com/maniax/work/=/product_id/$1.html",
        ),
        (r"(?i)^Steam (\d+)$", "https://store.steampowered.com/app/$1/"),
        (r"(?i)^FANZA (d_\d+)$", "https://www.dmm.co.jp/dc/doujin/-/detail/=/cid=$1/"),
        (r"(?i)^FANZA ([a-z0-9_]+)$", "https://dlsoft.dmm.co.jp/detail/$1/"),
        (r"(?i)^BOOTH (\d+)$", "https://booth.pm/ja/items/$1"),
        (r"(?i)^Getchu (\d+)$", "https://www.getchu.com/soft.phtml?id=$1"),
        (r"(?i)^DiGiket (ITM\d+)$", "https://www.digiket.com/work/show/_data/ID=$1/"),
        (
            r"(?i)^Melonbooks (\d+)$",
            "https://www.melonbooks.co.jp/detail/detail.php?product_id=$1",
        ),
        // 本も電子版も、この URL からその作品のページへ移る
        (r"(?i)^Toranoana (\d+)$", "https://ec.toranoana.jp/tora_r/ec/item/$1/"),
        (r"(?i)^Gyutto (\d+)$", "https://gyutto.com/i/item$1"),
        (r"(?i)^Fantia (\d+)$", "https://fantia.jp/products/$1"),
    ]
    .into_iter()
    .map(|(p, u)| (Regex::new(p).unwrap(), u))
    .collect()
});

/// 作品のページを開くリンク（ボタンの名前, URL）。RJ番号は DLsite、お店の番号はそのお店。番号の形でなければ None
pub fn page_link(code: &str) -> Option<(&'static str, String)> {
    let url = store_page_url(code);
    if url.is_empty() {
        return None;
    }
    let p = first_word(code);
    let name = match STORE_PREFIXES.iter().find(|x| x.eq_ignore_ascii_case(p)) {
        Some(&"Melonbooks") => "メロンブックス",
        Some(&"Toranoana") => "とらのあな",
        Some(x) => x,
        None => "DLsite",
    };
    Some((name, url))
}

/// 作品のページの URL。番号の形でなければ空
pub fn store_page_url(code: &str) -> String {
    for (re, url) in PAGE_RES.iter() {
        if let Some(c) = re.captures(code) {
            return url.replace("$1", &c[1]);
        }
    }
    String::new()
}

// ---------- 番号の読み取り ----------

/// ConvertTo-StoreCode の式（PowerShell の -match。大文字小文字を区別しない）と、番号の作り方
static STORE_CODE_RES: LazyLock<Vec<(fancy_regex::Regex, &'static str)>> = LazyLock::new(|| {
    let w = crate::title::NET_W;
    [
        (r"store\.steampowered\.com/(?:agecheck/)?app/(\d+)".to_string(), "Steam"),
        (r"^\s*steam\s*(\d+)\s*$".into(), "Steam"),
        (r"dlsoft\.dmm\.co\.jp/detail/([a-z0-9_]+)".into(), "FANZA"),
        (r"dmm\.co\.jp/.*[/?&]cid=([a-z0-9_]+)".into(), "FANZA"),
        (r"^\s*(d_\d+)\s*$".into(), "FANZA"),
        // 一覧の「FANZA 番号」をそのまま入れたとき
        (r"^\s*fanza\s+([a-z0-9_]+)\s*$".into(), "FANZA"),
        // BOOTH：booth.pm/ja/items/<番号>、<サークル>.booth.pm/items/<番号>
        (r"booth\.pm/(?:[a-z-]+/)?items/(\d+)".into(), "BOOTH"),
        (r"^\s*booth\s+(\d+)\s*$".into(), "BOOTH"),
        // Getchu：soft.phtml?id=<番号>、item/<番号>/
        (r"getchu\.com/(?:soft\.phtml\?(?:[^#\s]*&)?id=|item/)(\d+)".into(), "Getchu"),
        (r"^\s*getchu\s+(\d+)\s*$".into(), "Getchu"),
        // DiGiket：…/ID=ITM0123456/、ITM の番号だけ（\b は .NET の語の文字で見る）
        (format!(r"digiket\.com/.*?(?<![{w}\x{{200c}}\x{{200d}}])id=(itm\d+)"), "DiGiket"),
        (r"^\s*(?:digiket\s+)?(itm\d+)\s*$".into(), "DiGiket"),
        // メロンブックス：detail.php?product_id=<番号>
        (r"melonbooks\.co\.jp/.*?[?&]product_id=(\d+)".into(), "Melonbooks"),
        (r"^\s*melonbooks\s+(\d+)\s*$".into(), "Melonbooks"),
        // とらのあな：ec.toranoana.jp/tora_r/ec/item/<番号>/、…/tora_rd/digi/item/<番号>/ など
        (r"toranoana\.(?:jp|shop)/[a-z_]+/(?:ec|digi)/item/(\d+)".into(), "Toranoana"),
        (r"^\s*toranoana\s+(\d+)\s*$".into(), "Toranoana"),
        // Gyutto：gyutto.com/i/item<番号>
        (r"gyutto\.com/(?:i/)?item(\d+)".into(), "Gyutto"),
        (r"^\s*gyutto\s+(\d+)\s*$".into(), "Gyutto"),
        // Fantia：fantia.jp/products/<番号>
        (r"fantia\.jp/products/(\d+)".into(), "Fantia"),
        (r"^\s*fantia\s+(\d+)\s*$".into(), "Fantia"),
    ]
    .into_iter()
    .map(|(p, s)| (crate::title::ci_regex(&p), s))
    .collect()
});

/// 貼られた URL や文字から番号を読む（ConvertTo-StoreCode）。RJ番号を最初に見る。読めなければ空
pub fn to_store_code(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    if let Some(c) = crate::title::find_code(text) {
        return c;
    }
    for (re, store) in STORE_CODE_RES.iter() {
        if let Some(n) = crate::title::ci_capture1(re, text) {
            let n = match *store {
                "FANZA" => crate::title::lower_invariant(&n),
                "DiGiket" => crate::title::upper_invariant(&n),
                _ => n,
            };
            return format!("{store} {n}");
        }
    }
    String::new()
}

/// 文の中の URL（空白・引用符・かっこで切る）
static URL_IN_TEXT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)https?://[^\s"'<>()\[\]（）「」『』【】]+"#).unwrap());

/// 文（readme・.url など）の中の、お店の作品ページの URL から番号を全部（見つけた順・重なりなし）。RJ番号は見ない（title::find_codes が見る）
pub fn find_store_codes(text: &str, found: &mut Vec<String>) {
    for m in URL_IN_TEXT_RE.find_iter(text) {
        let c = to_store_code(m.as_str());
        if is_store_code(&c) && !found.contains(&c) {
            found.push(c);
        }
    }
}

/// 自分で入れた作品名の番号（New-ManualCode）
pub fn manual_code(store: &str, title: &str) -> String {
    format!("Manual:{}:{}", store.trim(), title.trim())
}

/// 名前の頭に付けるもの。自分で入れたものはお店の名前（空もあり）（Get-CodePrefix：-match '^Manual:([^:]*):'）
pub fn code_prefix(code: &str) -> String {
    match manual_rest(code).and_then(|r| r.split_once(':')) {
        Some((store, _)) => store.to_string(),
        None => code.to_string(),
    }
}

/// 自分で入れた作品名（Get-ManualTitle：-match '^Manual:[^:]*:(.*)$'）。自分で入れたものでなければ空
pub fn manual_title(code: &str) -> String {
    let Some((_, title)) = manual_rest(code).and_then(|r| r.split_once(':')) else {
        return String::new();
    };
    // .NET の (.*) は改行の前で止まり、$ は終わりか最後の改行の前で合う
    let title = title.strip_suffix('\n').unwrap_or(title);
    if title.contains('\n') { String::new() } else { title.to_string() }
}

/// 「Manual:」の後ろ（PowerShell の -match なので大文字小文字は区別しない）
fn manual_rest(code: &str) -> Option<&str> {
    crate::rename::strip_prefix_ci(code, "Manual:")
}

/// 数字だけ（.NET の \d は Unicode の数字）
static DIGITS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+$").unwrap());

/// Steam 版の印：path\steam_appid.txt か、直下のフォルダの steam_appid.txt の中身が数字だけならその数字（Find-SteamAppId）。ほかは空
pub fn find_steam_app_id(path: &str) -> String {
    if !std::path::Path::new(path).is_dir() {
        return String::new();
    }
    let mut dirs = vec![path.to_string()];
    if let Ok(rd) = std::fs::read_dir(path) {
        // read_dir は EnumerateDirectories と同じく FindFirstFile の順
        dirs.extend(
            rd.flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.path().to_string_lossy().into_owned()),
        );
    }
    for d in dirs {
        let f = std::path::Path::new(&d).join("steam_appid.txt");
        let Ok(bytes) = std::fs::read(&f) else { continue };
        let s = crate::identify::read_all_text(&bytes);
        let s = s.trim();
        if DIGITS_RE.is_match(s) {
            return s.to_string();
        }
    }
    String::new()
}

fn first_word(code: &str) -> &str {
    code.split(' ').next().unwrap_or("")
}

// ---------- 作品名・表紙の画像を読む ----------

static OG_TITLE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)<meta\s+property="og:title"\s+content="([^"]*)""#).unwrap());
static OG_IMAGE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)<meta\s+property="og:image"\s+content="([^"]*)""#).unwrap());
static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
static SPACES_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// タグを外し、空白をまとめ、&amp; などを戻す
pub fn html_text(html: &str) -> String {
    let s = TAG_RE.replace_all(html, "");
    html_decode(&SPACES_RE.replace_all(&s, " ")).trim().to_string()
}

fn og(re: &Regex, html: &str) -> String {
    re.captures(html).map(|c| html_decode(&c[1]).trim().to_string()).unwrap_or_default()
}

pub fn og_title(html: &str) -> String {
    og(&OG_TITLE_RE, html)
}

pub fn og_image(html: &str) -> String {
    og(&OG_IMAGE_RE, html)
}

/// JSON を読む（読めなければ None）
fn parse_json(text: &str) -> Option<Value> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

fn field<'a>(v: &'a Value, name: &str) -> Option<&'a Value> {
    v.as_object().and_then(|o| get_ci(o, name))
}

/// Steam の appdetails の返事の、その appid の data（success が偽なら None）
fn steam_data<'a>(v: &'a Value, app_id: &str) -> Option<&'a Value> {
    let o = field(v, app_id)?;
    field(o, "success").filter(|s| truthy(s))?;
    field(o, "data")
}

/// Steam の appdetails の返事から作品名。success が偽・形が違えば空
pub fn steam_title(json: &str, app_id: &str) -> String {
    parse_json(json)
        .and_then(|v| {
            steam_data(&v, app_id)
                .and_then(|d| field(d, "name"))
                .filter(|n| truthy(n))
                .map(ps_string)
        })
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

static H1_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<h1([^>]*)>(.*?)</h1>").unwrap());
static PRODUCT_TITLE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)productTitle").unwrap());
static ELLIPSIS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\.\.\.|…)\s*$").unwrap());

/// FANZA の作品ページの作品名。見出し（h1）のうち、class に productTitle があるもの、または og:title（末尾の「...」を除く）と
/// 同じ書き出しのもの。なければ og:title。どちらもなければ空（年齢確認のページなど）
pub fn fanza_title(html: &str) -> String {
    let og = og_title(html);
    let stem = ELLIPSIS_RE.replace(&og, "").trim().to_string();
    let mut by_stem = String::new();
    for c in H1_RE.captures_iter(html) {
        let t = html_decode(&SPACES_RE.replace_all(&TAG_RE.replace_all(&c[2], ""), " "))
            .trim()
            .to_string();
        if t.is_empty() {
            continue;
        }
        if PRODUCT_TITLE_RE.is_match(&c[1]) {
            return t;
        }
        if by_stem.is_empty() && !stem.is_empty() && t.starts_with(&stem) {
            by_stem = t;
        }
    }
    if by_stem.is_empty() { og } else { by_stem }
}

/// BOOTH の商品の JSON の name。形が違えば空
pub fn booth_title(json: &str) -> String {
    parse_json(json)
        .and_then(|v| field(&v, "name").filter(|n| truthy(n)).map(ps_string))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

static GETCHU_H2_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<h2[^>]*id="soft-title"[^>]*>(.*?)</h2>"#).unwrap());
static GETCHU_DROP_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<nobr>.*?</nobr>|<a\b.*?</a>").unwrap());
static PIPE_TAIL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\|[^|]*$").unwrap());

/// Getchu の商品ページの作品名。見出し（id="soft-title"）の中のリンクを外したもの。なければ og:title から「 | ブランド」を外したもの
pub fn getchu_title(html: &str) -> String {
    if let Some(c) = GETCHU_H2_RE.captures(html) {
        let t = html_text(&GETCHU_DROP_RE.replace_all(&c[1], ""));
        if !t.is_empty() {
            return t;
        }
    }
    PIPE_TAIL_RE.replace(&og_title(html), "").trim().to_string()
}

static DIGIKET_H1_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<h1[^>]*class="[^"]*works-page-title[^"]*"[^>]*>(.*?)</h1>"#).unwrap());
static DIGIKET_TAIL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s*\|\s*DiGiket\s*$").unwrap());
static BRACKET_TAIL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\[[^\]]*\]\s*$").unwrap());

/// DiGiket の作品ページの作品名。見出し（class に works-page-title）。なければ og:title から「 [サークル] | DiGiket」を外したもの
pub fn digiket_title(html: &str) -> String {
    if let Some(c) = DIGIKET_H1_RE.captures(html) {
        let t = html_text(&c[1]);
        if !t.is_empty() {
            return t;
        }
    }
    let og = og_title(html);
    if !DIGIKET_TAIL_RE.is_match(&og) {
        return String::new();
    }
    let s = DIGIKET_TAIL_RE.replace(&og, "");
    BRACKET_TAIL_RE.replace(&s, "").trim().to_string()
}

/// 見出し（h1）のうち、class に name を含むものの文字。なければ空
fn h1_with_class(html: &str, name: &str) -> String {
    for c in H1_RE.captures_iter(html) {
        let has = CLASS_RE.captures(&c[1]).is_some_and(|k| k[1].split_whitespace().any(|x| x == name));
        if has {
            let t = html_text(&c[2]);
            if !t.is_empty() {
                return t;
            }
        }
    }
    String::new()
}

static CLASS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\bclass="([^"]*)""#).unwrap());
static MELON_TAIL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:（[^（）]*）)?の通販・購入はメロンブックス\s*$").unwrap());

/// メロンブックスの作品ページの作品名。見出し（class に page-header）。なければ og:title から「（サークル）の通販・購入はメロンブックス」を外したもの
pub fn melonbooks_title(html: &str) -> String {
    let t = h1_with_class(html, "page-header");
    if !t.is_empty() {
        return t;
    }
    let og = og_title(html);
    if !MELON_TAIL_RE.is_match(&og) {
        return String::new();
    }
    MELON_TAIL_RE.replace(&og, "").trim().to_string()
}

/// とらのあなの作品ページの作品名。見出し（class に product-detail-desc-title）。なければ og:title
pub fn toranoana_title(html: &str) -> String {
    let t = h1_with_class(html, "product-detail-desc-title");
    if t.is_empty() { og_title(html) } else { t }
}

/// Fantia の商品ページの作品名。見出し（class に product-title）。なければ空（og:title はファンクラブの名前が混ざる）
pub fn fantia_title(html: &str) -> String {
    h1_with_class(html, "product-title")
}

/// Gyutto の作品ページの作品名。og:title（見出しには印の飾りが付く）。「 - Gyutto.com」があれば外す
pub fn gyutto_title(html: &str) -> String {
    let og = og_title(html);
    og.strip_suffix(" - Gyutto.com").unwrap_or(&og).trim().to_string()
}

static LD_PRODUCT_IMAGE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)"@type"\s*:\s*"Product".*?"image"\s*:\s*\[?\s*"([^"]+)""#).unwrap());

/// 作品ページの商品の情報（ld+json の Product）の最初の画像。なければ空
fn ld_product_image(html: &str) -> String {
    LD_PRODUCT_IMAGE_RE
        .captures(html)
        .map(|c| c[1].replace("\\/", "/").trim().to_string())
        .unwrap_or_default()
}

static STEAM_CODE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^Steam (\d+)$").unwrap());

/// お店の作品情報（store_source で取ったもの）から作品名。なければ空
pub fn store_source_title(code: &str, body: &str) -> String {
    if body.is_empty() {
        return String::new();
    }
    if let Some(c) = STEAM_CODE_RE.captures(code) {
        return steam_title(body, &c[1]);
    }
    match first_word(code).to_ascii_lowercase().as_str() {
        "fanza" => fanza_title(body),
        "booth" => booth_title(body),
        "getchu" => getchu_title(body),
        "digiket" => digiket_title(body),
        "melonbooks" => melonbooks_title(body),
        "toranoana" => toranoana_title(body),
        "gyutto" => gyutto_title(body),
        "fantia" => fantia_title(body),
        _ => String::new(),
    }
}

/// 表紙の画像として受け取る所（https で、このホストか、その下のホスト）
fn cover_hosts(store: &str) -> &'static [&'static str] {
    match store.to_ascii_lowercase().as_str() {
        "steam" => &["steamstatic.com", "akamaihd.net"],
        "fanza" => &["dmm.co.jp", "dmm.com"],
        "booth" => &["pximg.net", "booth.pm"],
        "getchu" => &["getchu.com"],
        "digiket" => &["digiket.net", "digiket.com"],
        "melonbooks" => &["melonbooks.akamaized.net", "melonbooks.co.jp"],
        "toranoana" => &["toranoana.jp"],
        "gyutto" => &["gyutto.com"],
        "fantia" => &["fantia.jp"],
        _ => &[],
    }
}

/// URL の scheme・ホスト・その後ろ（ホストは小文字）。形が違えば None
pub fn split_url(url: &str) -> Option<(String, String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    // 利用者名・port は外す
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    if host.is_empty() {
        return None;
    }
    Some((scheme.to_ascii_lowercase(), host.to_lowercase(), rest[end..].to_string()))
}

/// base（作品のページ）から見た url の絶対の URL（[Uri]::TryCreate(base, url) のうち、よく使う形だけ）
pub fn resolve_url(base: &str, url: &str) -> Option<String> {
    let url = url.trim();
    if split_url(url).is_some() {
        return Some(url.to_string());
    }
    let (scheme, host, path) = split_url(base)?;
    if let Some(rest) = url.strip_prefix("//") {
        return Some(format!("{scheme}://{rest}"));
    }
    if url.starts_with('/') {
        return Some(format!("{scheme}://{host}{url}"));
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    let dir = path.rfind('/').map_or("/", |i| &path[..=i]);
    Some(format!("{scheme}://{host}{dir}{url}"))
}

/// 画像の URL を、作品ページから見た https の URL にする。お店の所でなければ空
pub fn resolve_store_cover_url(code: &str, url: &str) -> String {
    if url.is_empty() || !code.contains(' ') {
        return String::new();
    }
    let hosts = cover_hosts(first_word(code));
    if hosts.is_empty() {
        return String::new();
    }
    let Some(abs) = resolve_url(&store_page_url(code), url) else {
        return String::new();
    };
    let Some((scheme, host, rest)) = split_url(&abs) else {
        return String::new();
    };
    if scheme != "https" {
        return String::new();
    }
    if hosts.iter().any(|h| host == *h || host.ends_with(&format!(".{h}"))) {
        return format!("https://{host}{}", if rest.is_empty() { "/" } else { &rest });
    }
    String::new()
}

/// お店の作品情報から表紙の画像の URL。Steam は header_image、BOOTH は最初の画像、とらのあな・Fantia は商品の情報（ld+json）の
/// 最初の画像（og:image はお店の共通の画像や、ぼかした画像）、Gyutto は og:image を https にしたもの、ほかは作品ページの og:image。
/// なければ空
pub fn store_source_cover(code: &str, body: &str) -> String {
    if body.is_empty() {
        return String::new();
    }
    let img = if let Some(c) = STEAM_CODE_RE.captures(code) {
        parse_json(body)
            .and_then(|v| steam_data(&v, &c[1]).and_then(|d| field(d, "header_image")).map(ps_string))
            .unwrap_or_default()
    } else if first_word(code).eq_ignore_ascii_case("booth") {
        parse_json(body)
            .and_then(|v| {
                let imgs = field(&v, "images").cloned().unwrap_or(Value::Null);
                items(&imgs).first().and_then(|i| field(i, "original")).map(ps_string)
            })
            .unwrap_or_default()
    } else {
        match first_word(code).to_ascii_lowercase().as_str() {
            "toranoana" | "fantia" => ld_product_image(body),
            // Gyutto の og:image は http（https でも取れる）
            "gyutto" => {
                let og = og_image(body);
                match crate::rename::strip_prefix_ci(&og, "http://") {
                    Some(rest) => format!("https://{rest}"),
                    None => og,
                }
            }
            _ => og_image(body),
        }
    };
    resolve_store_cover_url(code, &img)
}

// ---------- ネットから取る ----------

pub use net::{Fetched, http_get};

/// 文字を取る（UTF-8 で読む）。取れなければ Err（表紙を取る処理が理由を出す）
pub fn http_text_utf8(url: &str, timeout: Duration) -> Result<String, String> {
    http_get(url, timeout, None, None).map(|f| String::from_utf8_lossy(&f.bytes).into_owned())
}

/// 文字コード（Windows のコードページ番号）を決めて文字を取る。取れなければ None
fn web_text(url: &str, cookie: Option<&str>, codepage: u32) -> Option<String> {
    let f = http_get(url, Duration::from_secs(10), cookie, None).ok()?;
    Some(match codepage {
        65001 => String::from_utf8_lossy(&f.bytes).into_owned(),
        cp => platform::sys::decode_codepage(&f.bytes, cp),
    })
}

/// EUC-JP（.NET の euc-jp）。Windows の 51932 は MultiByteToWideChar で読めないので 20932 で読む
const EUC_JP: u32 = 20932;
const SHIFT_JIS: u32 = 932;

/// お店の作品情報を取る（送るのは番号だけ）。Steam は appdetails、BOOTH は商品の JSON、ほかは作品ページ（年齢確認の cookie を付ける）。
/// 取れなければ None
pub fn store_source(code: &str) -> Option<String> {
    if let Some(c) = STEAM_CODE_RE.captures(code) {
        return web_text(
            &format!("https://store.steampowered.com/api/appdetails?appids={}&l=japanese", &c[1]),
            None,
            65001,
        );
    }
    match first_word(code).to_ascii_lowercase().as_str() {
        "fanza" => web_text(&store_page_url(code), Some("age_check_done=1"), 65001),
        "booth" => {
            let n = code.split_once(' ').map(|x| x.1).unwrap_or("");
            if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            web_text(&format!("https://booth.pm/ja/items/{n}.json"), None, 65001)
        }
        "getchu" => web_text(&store_page_url(code), Some("getchu_adalt_flag=getchu.com"), EUC_JP),
        "digiket" => web_text(&store_page_url(code), None, SHIFT_JIS),
        "melonbooks" => web_text(&store_page_url(code), Some("AUTH_ADULT=1"), 65001),
        "toranoana" | "fantia" => web_text(&store_page_url(code), None, 65001),
        // 端末を選ぶページへ移らないよう、選んだ印（cookie と ?select_uaflag=1）を付ける
        "gyutto" => {
            let url = store_page_url(code);
            if url.is_empty() {
                return None;
            }
            web_text(&format!("{url}?select_uaflag=1"), Some("user_agent_flag=1"), EUC_JP)
        }
        _ => None,
    }
}

/// 作品名をまとめて取った結果（鍵は ci_key した番号）
#[derive(Debug, Default)]
pub struct Titles {
    pub titles: std::collections::HashMap<String, String>,
    /// 取れなかった数
    pub failed: usize,
    /// 最後の理由（DLsite の分だけ）
    pub last_error: String,
}

static DLSITE_CODE_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| crate::title::ci_regex(r"^(?:RJ|VJ|BJ|RE)\d+$"));

/// Select-Object -Unique（大文字小文字を区別する。空は外す）
fn unique(codes: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in codes {
        if !c.is_empty() && !out.contains(c) {
            out.push(c.clone());
        }
    }
    out
}

/// DLsite から作品名を取る（Get-DLsiteTitles。送るのは RJ 番号だけ）。30 件ずつ、間は 800 ミリ秒
pub fn dlsite_titles(codes: &[String]) -> Titles {
    let mut out = Titles::default();
    let list = unique(codes);
    for (i, chunk) in list.chunks(30).enumerate() {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(800));
        }
        let url = format!("{}{}", crate::covers::DLSITE_INFO_URL, chunk.join(","));
        match http_text_utf8(&url, Duration::from_secs(30)).and_then(|t| crate::covers::parse_dlsite_info(&t)) {
            Ok(info) => {
                for (k, v) in info {
                    if !v.title.is_empty() {
                        out.titles.insert(crate::title::ci_key(&k), v.title);
                    }
                }
            }
            Err(e) => {
                out.failed += chunk.len();
                out.last_error = e;
            }
        }
    }
    out
}

/// 番号ごとの正式な作品名（Get-StoreTitles）。RJ はまとめて DLsite、ほかのお店は 1 件ずつ（間は 800 ミリ秒）、
/// 自分で入れたものはネットに出ない
pub fn store_titles(codes: &[String]) -> Titles {
    let list = unique(codes);
    let rj: Vec<String> = list
        .iter()
        .filter(|c| DLSITE_CODE_RE.is_match(&crate::title::ci_key(c)).unwrap_or(false))
        .cloned()
        .collect();
    let mut out = if rj.is_empty() { Titles::default() } else { dlsite_titles(&rj) };
    let mut first = true;
    for c in &list {
        if manual_rest(c).is_some() {
            out.titles.insert(crate::title::ci_key(c), manual_title(c));
            continue;
        }
        if !is_store_code(c) {
            continue;
        }
        if !first {
            std::thread::sleep(Duration::from_millis(800));
        }
        first = false;
        let t = store_source_title(c, &store_source(c).unwrap_or_default());
        if t.is_empty() {
            out.failed += 1;
        } else {
            out.titles.insert(crate::title::ci_key(c), t);
        }
    }
    out
}

/// お店の作品の表紙を取る準備
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoreCover {
    pub title: String,
    /// 画像の URL（なければ空）
    pub image: String,
    /// 作品ページ（Getchu は付けないと画像を断る）
    pub referer: String,
}

/// お店の作品情報から、作品名・表紙の画像・Referer。取れなければ Err（次に取り直す）
pub fn store_cover(code: &str) -> Result<StoreCover, String> {
    let body = store_source(code)
        .filter(|b| !b.is_empty())
        .ok_or_else(|| format!("{code} の作品情報を取れませんでした"))?;
    Ok(StoreCover {
        title: store_source_title(code, &body),
        image: store_source_cover(code, &body),
        referer: store_page_url(code),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_pages() {
        assert!(is_store_code("Steam 1"));
        assert!(!is_store_code("steam 1"));
        assert!(!is_store_code("RJ01000001"));
        assert_eq!(store_page_url("Steam 1234560"), "https://store.steampowered.com/app/1234560/");
        assert_eq!(
            store_page_url("FANZA d_123"),
            "https://www.dmm.co.jp/dc/doujin/-/detail/=/cid=d_123/"
        );
        assert_eq!(store_page_url("FANZA abc_1"), "https://dlsoft.dmm.co.jp/detail/abc_1/");
        assert_eq!(
            store_page_url("rj01000001"),
            "https://www.dlsite.com/maniax/work/=/product_id/rj01000001.html"
        );
        assert_eq!(store_page_url("Manual::x"), "");
    }

    #[test]
    fn titles_from_pages() {
        let steam = r#"{"1234560":{"success":true,"data":{"name":" 架空の空 ","header_image":"https://shared.akamai.steamstatic.com/x/header.jpg"}}}"#;
        assert_eq!(steam_title(steam, "1234560"), "架空の空");
        assert_eq!(steam_title(r#"{"1":{"success":false}}"#, "1"), "");
        assert_eq!(
            store_source_cover("Steam 1234560", steam),
            "https://shared.akamai.steamstatic.com/x/header.jpg"
        );
        let fanza =
            r#"<meta property="og:title" content="架空の作品 &amp; 続き..."><h1>年齢認証</h1><h1 class="x">架空の作品 &amp; 続きの話</h1>"#;
        assert_eq!(fanza_title(fanza), "架空の作品 & 続きの話");
        assert_eq!(fanza_title(r#"<h1 class="productTitle">本当の <b>名前</b></h1>"#), "本当の 名前");
        let getchu = r#"<h2 id="soft-title">架空の館 <a href="x">（このタイトルの関連商品）</a></h2>"#;
        assert_eq!(getchu_title(getchu), "架空の館");
        assert_eq!(
            getchu_title(r#"<meta property="og:title" content="架空の館 | 架空ブランド">"#),
            "架空の館"
        );
        assert_eq!(
            digiket_title(r#"<meta property="og:title" content="架空の島 [架空サークル] | DiGiket">"#),
            "架空の島"
        );
        assert_eq!(digiket_title(r#"<meta property="og:title" content="ほかのサイト">"#), "");
        assert_eq!(
            booth_title(r#"{"name":"架空の本","images":[{"original":"https://booth.pximg.net/a.jpg"}]}"#),
            "架空の本"
        );
        assert_eq!(
            store_source_cover("BOOTH 1", r#"{"images":[{"original":"https://booth.pximg.net/a.jpg"}]}"#),
            "https://booth.pximg.net/a.jpg"
        );
    }

    #[test]
    fn more_stores() {
        assert!(is_store_code("Melonbooks 1"));
        assert!(is_store_code("Toranoana 040000000001"));
        assert!(is_store_code("Gyutto 1"));
        assert!(is_store_code("Fantia 1"));
        assert!(!is_store_code("Melonbooks"));
        assert!(!is_store_code("fantia 1"));
        assert_eq!(
            store_page_url("Melonbooks 1234567"),
            "https://www.melonbooks.co.jp/detail/detail.php?product_id=1234567"
        );
        assert_eq!(
            store_page_url("Toranoana 040000000001"),
            "https://ec.toranoana.jp/tora_r/ec/item/040000000001/"
        );
        assert_eq!(store_page_url("Gyutto 123456"), "https://gyutto.com/i/item123456");
        assert_eq!(store_page_url("Fantia 123456"), "https://fantia.jp/products/123456");
        assert_eq!(
            page_link("RJ01000001"),
            Some((
                "DLsite",
                "https://www.dlsite.com/maniax/work/=/product_id/RJ01000001.html".to_string()
            ))
        );
        assert_eq!(
            page_link("Toranoana 040000000001"),
            Some(("とらのあな", "https://ec.toranoana.jp/tora_r/ec/item/040000000001/".to_string()))
        );
        assert_eq!(page_link("Steam 1").map(|x| x.0), Some("Steam"));
        assert_eq!(page_link("Manual::x"), None);
        assert_eq!(page_link(""), None);
        for (text, code) in [
            (
                "https://www.melonbooks.co.jp/detail/detail.php?product_id=1234567&adult_view=1",
                "Melonbooks 1234567",
            ),
            ("melonbooks 1234567", "Melonbooks 1234567"),
            ("https://ec.toranoana.jp/tora_r/ec/item/040000000001/", "Toranoana 040000000001"),
            ("https://ec.toranoana.jp/tora_rd/digi/item/042000000001/", "Toranoana 042000000001"),
            ("https://ec.toranoana.jp/joshi_r/ec/item/040000000002", "Toranoana 040000000002"),
            ("https://gyutto.com/i/item123456?select_uaflag=1", "Gyutto 123456"),
            ("GYUTTO 123456", "Gyutto 123456"),
            ("https://fantia.jp/products/123456", "Fantia 123456"),
            ("Fantia 123456", "Fantia 123456"),
        ] {
            assert_eq!(to_store_code(text), code, "{text}");
        }
        assert_eq!(to_store_code("https://fantia.jp/posts/123456"), "");

        let readme = "Steam 版：https://store.steampowered.com/app/1234560/架空の空/\n\
            DLsite：https://www.dlsite.com/maniax/work/=/product_id/RJ01000001.html\n\
            [とらのあな](https://ec.toranoana.jp/tora_rd/digi/item/042000000001/)、支援 https://fantia.jp/fanclubs/1\n\
            もう一度 https://store.steampowered.com/app/1234560/";
        let mut found = Vec::new();
        find_store_codes(readme, &mut found);
        assert_eq!(found, vec!["Steam 1234560", "Toranoana 042000000001"]);

        let melon = r#"<meta property="og:title" content="架空の島（架空サークル）の通販・購入はメロンブックス" /><h1 class="page-header">架空の島 &amp; 海</h1>"#;
        assert_eq!(melonbooks_title(melon), "架空の島 & 海");
        assert_eq!(
            melonbooks_title(r#"<meta property="og:title" content="架空の島（架空サークル）の通販・購入はメロンブックス" />"#),
            "架空の島"
        );
        // 年齢確認のページ（見出しは h2）は空
        assert_eq!(melonbooks_title(r#"<div class="page-header"><h2>年齢認証</h2></div>"#), "");
        let tora = r#"<meta property="og:title" content="架空の本" />
            <script type="application/ld+json">{ "@type": "Product", "name": "x",
              "image": [
                "https://ecdnimg.toranoana.jp/ec/img/04/0000/00/00/040000000001-1p.jpg"
              ] }</script>
            <h1 class="product-detail-desc-title"> <span>架空の本 ２</span> </h1>"#;
        assert_eq!(toranoana_title(tora), "架空の本 ２");
        assert_eq!(toranoana_title(r#"<meta property="og:title" content="架空の本" />"#), "架空の本");
        assert_eq!(
            store_source_cover("Toranoana 040000000001", tora),
            "https://ecdnimg.toranoana.jp/ec/img/04/0000/00/00/040000000001-1p.jpg"
        );
        let gyutto = r#"<meta property="og:title" content="架空の城" /><meta property="og:image" content="http://Gyutto.com/data/item_img/1234/123456/123456.jpg" /><h1>架空の城&nbsp;<span class="Pop"></span></h1>"#;
        assert_eq!(gyutto_title(gyutto), "架空の城");
        assert_eq!(
            store_source_cover("Gyutto 123456", gyutto),
            "https://gyutto.com/data/item_img/1234/123456/123456.jpg"
        );
        let fantia = r#"<meta content="架空の絵 架空クラブ (架空)の商品｜ファンティア[Fantia]" property="og:title" /><script type="application/ld+json">[{"@type":"Product","name":"架空の絵","image":["https://c.fantia.jp/uploads/product/image/123456/a.jpg","https://c.fantia.jp/b.jpg"]}]</script><h1 class="fanclub-name">架空クラブ</h1><h1 class="product-title mb-20">架空の絵 &amp; 色</h1>"#;
        assert_eq!(fantia_title(fantia), "架空の絵 & 色");
        assert_eq!(fantia_title(r#"<h1 class="fanclub-name">架空クラブ</h1>"#), "");
        assert_eq!(
            store_source_cover("Fantia 123456", fantia),
            "https://c.fantia.jp/uploads/product/image/123456/a.jpg"
        );
        assert_eq!(
            store_source_cover(
                "Melonbooks 1",
                r#"<meta property="og:image" content="https://melonbooks.akamaized.net/user_data/packages/resize_image.php?image=1.jpg&amp;width=300" />"#
            ),
            "https://melonbooks.akamaized.net/user_data/packages/resize_image.php?image=1.jpg&width=300"
        );
        assert_eq!(
            store_source_cover("Fantia 1", r#"{"@type":"Product","image":["https://evil.example/a.jpg"]}"#),
            ""
        );
    }

    #[test]
    fn cover_urls() {
        assert_eq!(
            resolve_store_cover_url("FANZA d_1", "//pics.dmm.co.jp/a.jpg"),
            "https://pics.dmm.co.jp/a.jpg"
        );
        assert_eq!(
            resolve_store_cover_url("Getchu 1", "/brandnew/1/c1.jpg"),
            "https://www.getchu.com/brandnew/1/c1.jpg"
        );
        assert_eq!(resolve_store_cover_url("Getchu 1", "http://www.getchu.com/a.jpg"), "");
        assert_eq!(resolve_store_cover_url("Steam 1", "https://evil.example/a.jpg"), "");
        assert_eq!(resolve_store_cover_url("Steam 1", "https://notsteamstatic.com/a.jpg"), "");
        assert_eq!(resolve_store_cover_url("Manual::x", "https://booth.pm/a.jpg"), "");
    }

    /// 本物のネット（TLS・プロキシの設定）で取れるか。ふだんは回さない（cargo test real_network -- --ignored）
    #[test]
    #[ignore]
    fn real_network() {
        let body = store_source("Steam 10").expect("Steam の作品情報を取れません");
        assert!(!steam_title(&body, "10").is_empty());
        assert!(store_source_cover("Steam 10", &body).starts_with("https://"));
        let f = http_get("https://store.steampowered.com/", Duration::from_secs(30), None, None).unwrap();
        assert!(f.content_type.starts_with("text/html"));
    }

    #[test]
    fn euc_jp_reads() {
        // 「架空」の EUC-JP
        assert_eq!(platform::sys::decode_codepage(&[0xB2, 0xCD, 0xB6, 0xF5], EUC_JP), "架空");
    }
}
