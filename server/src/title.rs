// 作品名を比べるための形と、似かたの計算（owned-core.ps1 の Normalize-Title・Get-Bigrams・OwnedMatch2）、RJ 番号の式（$script:CodeRe）。
// PowerShell 版と同じ答えになるようにしてある。ちがいが出やすい所：
//   - 小文字にする表：.NET Framework の ToLowerInvariant は Rust の to_lowercase と 494 字ちがう → .NET の表（dotnet_tables.rs）を使う
//   - NFKC：Windows の表は Rust の unicode-normalization より古く、新しい文字（㋿ など 239 字）を変えない → NFKC_KEEP の文字は変えない
//   - 長さと 2 文字ずつの区切り：.NET の文字（UTF-16 の単位）で数える（絵文字などは 2 単位）
//   - 最後の「文字と数字だけ残す」：.NET は BMP の外の文字（𠮷・絵文字など）と、.NET が知らない新しい文字を消す → .NET の表で残す
//   - \b：.NET の「語の文字」（.NET の \w と ZWJ・ZWNJ）で見る
//   - 大文字小文字を区別しない -match：.NET は文字を小文字にしてから比べる → 同じく小文字にしてから、小文字の式で探す
// 確かめ方：下の ps_diff のテストが、同じ作品名を PowerShell と Rust の両方に通して比べる

use crate::dotnet_tables::{LETTER_OR_NUMBER, LOWER, UPPER, WORD};
use crate::patterns;
use fancy_regex::{Captures, Regex};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use unicode_normalization::UnicodeNormalization;

fn re(p: &str) -> Regex {
    Regex::new(p).unwrap_or_else(|e| panic!("正規表現をつくれません（{p}）: {e}"))
}

fn in_ranges(table: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    table
        .binary_search_by(|&(a, b)| {
            if b < c {
                std::cmp::Ordering::Less
            } else if a > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// .NET の \b で見る語の文字（\w と ZWJ・ZWNJ）を、正規表現の文字の組にしたもの。\b の代わりに、前の文字がこれでないことを見る
static NET_WORD: LazyLock<String> = LazyLock::new(|| {
    let mut s = String::from(r"[\x{200C}\x{200D}");
    for &(a, b) in WORD.iter() {
        s.push_str(&format!(r"\x{{{a:X}}}-\x{{{b:X}}}"));
    }
    s.push(']');
    s
});

/// RJ 番号など。PowerShell の -match（大文字小文字を区別しない）と同じく、小文字にした名前を小文字の式で探す
static CODE_RE: LazyLock<Regex> = LazyLock::new(|| {
    // 小文字にして意味が変わる書き方（\D・\S・\W・\P など）がないこと
    assert!(
        !patterns::CODE
            .as_bytes()
            .windows(2)
            .any(|w| w[0] == b'\\' && w[1].is_ascii_uppercase())
    );
    re(&patterns::CODE.to_lowercase())
});
static SEQUEL_RE: LazyLock<Regex> = LazyLock::new(|| re(patterns::SEQUEL_MARK));
/// 「| DLsite …」から後ろ。.NET の $ は「終わり」か「最後の改行の前」
static DLSITE_TAIL_RE: LazyLock<Regex> = LazyLock::new(|| re(r"\s*[|｜]\s*dlsite.*(?=\n?\z)"));
static BRACKET_RE: LazyLock<Regex> = LazyLock::new(|| re(r"\[[^\]]*\]|【[^】]*】|\([^)]*\)|〔[^〕]*〕"));
static VERSION_RE: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r"(?:(?<!{w})ver(?:sion)?\.?\s*|(?<!{w})v)\d+(?:[._\-]\d+)*[a-z]?",
        w = *NET_WORD
    ))
});
static EDITION_RE: LazyLock<Regex> = LazyLock::new(|| re(patterns::EDITION_WORDS));
static ROMAN_RE: LazyLock<Regex> = LazyLock::new(|| re(r"(?<![a-z])(viii|vii|iii|ii|ix|iv|vi)(?![a-z])"));

/// 名前の中の RJ 番号など（大文字にして返す）。なければ None
pub fn find_code(s: &str) -> Option<String> {
    let lower = CiView::new(&lower_invariant(s)).view;
    let caps = CODE_RE.captures(&lower).ok()??;
    Some(caps.get(1)?.as_str().to_ascii_uppercase())
}

/// 大文字小文字を区別しない .NET の正規表現は、文字を国の設定（CultureInfo）の ToLower で小文字にしてから比べる。
/// ToLowerInvariant のあとでも、さらに変わる文字（ja-JP と en-US で同じ。PowerShell 5.1 で BMP の全部の文字を試した）
const CULTURE_LOWER_EXTRA: [(char, char); 13] = [
    ('\u{130}', 'i'),
    ('\u{1C5}', '\u{1C6}'),
    ('\u{1C8}', '\u{1C9}'),
    ('\u{1CB}', '\u{1CC}'),
    ('\u{1F2}', '\u{1F3}'),
    ('\u{3D2}', '\u{3C5}'),
    ('\u{3D3}', '\u{3CD}'),
    ('\u{3D4}', '\u{3CB}'),
    ('\u{3F4}', '\u{3B8}'),
    ('\u{1E9E}', '\u{DF}'),
    ('\u{2126}', '\u{3C9}'),
    ('\u{212A}', 'k'),
    ('\u{212B}', '\u{E5}'),
];

fn culture_extra(c: char) -> Option<char> {
    CULTURE_LOWER_EXTRA.iter().find(|&&(from, _)| from == c).map(|&(_, to)| to)
}

/// 大文字小文字を区別しない比べ方で見る形（小文字にしてある名前に、さらに CULTURE_LOWER_EXTRA をかけたもの）。
/// 見つけた場所を元の名前の場所に戻せるよう、文字ごとの位置を覚えておく（その文字がなければ、元の名前のまま）
struct CiView {
    view: String,
    /// (見る形の位置, 元の位置)。文字の境目ごと（最後は長さ）
    map: Option<Vec<(usize, usize)>>,
}

impl CiView {
    fn new(s: &str) -> CiView {
        if !s.chars().any(|c| culture_extra(c).is_some()) {
            return CiView {
                view: s.to_string(),
                map: None,
            };
        }
        let mut view = String::with_capacity(s.len());
        let mut map = Vec::new();
        for (i, c) in s.char_indices() {
            map.push((view.len(), i));
            view.push(culture_extra(c).unwrap_or(c));
        }
        map.push((view.len(), s.len()));
        CiView { view, map: Some(map) }
    }

    /// 小文字にしていない名前から作る（1 文字ずつ ToLowerInvariant と CULTURE_LOWER_EXTRA をかける）
    fn raw(s: &str) -> CiView {
        let mut view = String::with_capacity(s.len());
        let mut map = Vec::new();
        let mut moved = false;
        for (i, c) in s.char_indices() {
            map.push((view.len(), i));
            let l = lower_char(c);
            moved |= l.len_utf8() != c.len_utf8();
            view.push(l);
        }
        map.push((view.len(), s.len()));
        CiView {
            view,
            map: moved.then_some(map),
        }
    }

    fn orig(&self, pos: usize) -> usize {
        match &self.map {
            None => pos,
            Some(m) => m[m.binary_search_by_key(&pos, |&(v, _)| v).expect("文字の境目")].1,
        }
    }
}

/// 大文字小文字を区別しない比べ方で見る 1 文字（ToLowerInvariant のあとに CULTURE_LOWER_EXTRA）
fn lower_char(c: char) -> char {
    let l = match LOWER.binary_search_by_key(&(c as u32), |&(from, _)| from) {
        Ok(i) => char::from_u32(LOWER[i].1).unwrap_or(c),
        Err(_) => c,
    };
    culture_extra(l).unwrap_or(l)
}

/// 小文字の式を、小文字にしていない文字に、PowerShell の -match（大文字小文字を区別しない）と同じく当てる。
/// 式は小文字で書く（\D・\S などの大文字の書き方は使わない）
pub fn ci_is_match(re: &Regex, s: &str) -> bool {
    re.is_match(&CiView::raw(s).view).unwrap_or(false)
}

/// PowerShell の -match・-replace（大文字小文字を区別しない）に使う式を作る（ci_is_match・ci_replace などに渡す）。
/// 頭の (?i) は外し、小文字にする。小文字にして意味が変わる書き方（\D・\S・\W・\P など）は使えない
pub fn ci_regex(p: &str) -> Regex {
    let p = p.strip_prefix("(?i)").unwrap_or(p);
    assert!(
        !p.as_bytes().windows(2).any(|w| w[0] == b'\\' && w[1].is_ascii_uppercase()),
        "小文字にできない式です: {p}"
    );
    re(&p.to_lowercase())
}

/// ci_is_match の置き換え（PowerShell の -replace）
pub fn ci_replace(re: &Regex, s: &str, rep: &str) -> String {
    let v = CiView::raw(s);
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    for m in re.find_iter(&v.view).filter_map(|m| m.ok()) {
        let (a, b) = (v.orig(m.start()), v.orig(m.end()));
        out.push_str(&s[last..a]);
        out.push_str(rep);
        last = b;
    }
    out.push_str(&s[last..]);
    out
}

/// ci_is_match の最初に合ったところ（( ) の 1 つ目。元の文字で返す）
pub fn ci_capture1(re: &Regex, s: &str) -> Option<String> {
    let v = CiView::raw(s);
    let caps = re.captures(&v.view).ok()??;
    let g = caps.get(1)?;
    Some(s[v.orig(g.start())..v.orig(g.end())].to_string())
}

/// ci_is_match の最初に合ったところの、( ) の group 番目の場所（元の文字での位置）
pub fn ci_group(re: &Regex, s: &str, group: usize) -> Option<(usize, usize)> {
    let v = CiView::raw(s);
    let caps = re.captures(&v.view).ok()??;
    let g = caps.get(group)?;
    Some((v.orig(g.start()), v.orig(g.end())))
}

/// .NET の \w に合う文字を、正規表現の [ ] の中に書く形にしたもの（[{NET_W}.] のように使う）
pub static NET_W: LazyLock<String> = LazyLock::new(|| WORD.iter().map(|&(a, b)| format!(r"\x{{{a:X}}}-\x{{{b:X}}}")).collect());

/// .NET Framework の ToUpperInvariant（1 文字ずつ。表にない文字はそのまま）
pub fn upper_invariant(s: &str) -> String {
    s.chars()
        .map(|c| match UPPER.binary_search_by_key(&(c as u32), |&(from, _)| from) {
            Ok(i) => char::from_u32(UPPER[i].1).unwrap_or(c),
            Err(_) => c,
        })
        .collect()
}

/// 文字に合わせた正規表現の式（PowerShell の [regex]::Escape の文字を、大文字小文字を区別しない比べ方の形にしたもの）
pub fn ci_literal(s: &str) -> String {
    fancy_regex::escape(&CiView::raw(s).view).into_owned()
}

/// 大文字小文字を区別しない等しさ（PowerShell の -eq に近いもの。1 文字ずつ小文字にして比べる）
pub fn ci_eq(a: &str, b: &str) -> bool {
    a.chars().map(lower_char).eq(b.chars().map(lower_char))
}

/// 大文字小文字をそろえた形（覚えておく表の鍵に使う）
pub fn ci_key(s: &str) -> String {
    s.chars().map(lower_char).collect()
}

/// 「| DLsite …」から後ろを外す（Read-Wishlist の作品名。-replace '\s*[|｜]\s*DLsite.*$'）
pub fn strip_dlsite_tail(s: &str) -> String {
    ci_replace(&DLSITE_TAIL_RE, s, "")
}

/// PowerShell の -replace（大文字小文字を区別しない）と同じ置き換え
fn replace_ci(re: &Regex, s: &str, rep: &str) -> String {
    let v = CiView::new(s);
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    for m in re.find_iter(&v.view).filter_map(|m| m.ok()) {
        let (a, b) = (v.orig(m.start()), v.orig(m.end()));
        out.push_str(&s[last..a]);
        out.push_str(rep);
        last = b;
    }
    out.push_str(&s[last..]);
    out
}

/// PowerShell の -match（大文字小文字を区別しない）
fn is_match_ci(re: &Regex, s: &str) -> bool {
    re.is_match(&CiView::new(s).view).unwrap_or(false)
}

/// .NET Framework の ToLowerInvariant（1 文字ずつ。表にない文字はそのまま）
pub fn lower_invariant(s: &str) -> String {
    s.chars()
        .map(|c| match LOWER.binary_search_by_key(&(c as u32), |&(from, _)| from) {
            Ok(i) => char::from_u32(LOWER[i].1).unwrap_or(c),
            Err(_) => c,
        })
        .collect()
}

/// Windows の NFKC が知らない（変えない）文字。Rust の表では変わるもの（2026 年、Windows 11 の PowerShell 5.1 で調べた）
const NFKC_KEEP: [(u32, u32); 17] = [
    (0x558, 0x558),
    (0x58B, 0x58C),
    (0x209D, 0x209F),
    (0x32FF, 0x32FF),
    (0xA7F1, 0xA7F4),
    (0xAB69, 0xAB69),
    (0x10781, 0x10785),
    (0x10787, 0x107B0),
    (0x107B2, 0x107BF),
    (0x1B123, 0x1B126),
    (0x1CCD6, 0x1CCF9),
    (0x1D6A6, 0x1D6A6),
    (0x1DF95, 0x1DF95),
    (0x1DFCD, 0x1DFFF),
    (0x1E030, 0x1E06D),
    (0x1F16C, 0x1F16C),
    (0x1FBF0, 0x1FBF9),
];

fn nfkc_keep(c: char) -> bool {
    let c = c as u32;
    NFKC_KEEP.iter().any(|&(a, b)| a <= c && c <= b)
}

/// .NET の Normalize(FormKC)。NFKC_KEEP の文字はそのまま残し、その前後を別々に整える
pub fn nfkc_dotnet(s: &str) -> String {
    if !s.chars().any(nfkc_keep) {
        return s.nfkc().collect();
    }
    let mut out = String::with_capacity(s.len());
    let mut seg = String::new();
    for c in s.chars() {
        if nfkc_keep(c) {
            out.extend(seg.nfkc());
            seg.clear();
            out.push(c);
        } else {
            seg.push(c);
        }
    }
    out.extend(seg.nfkc());
    out
}

/// 同じ名前は何度も整えるので、結果を覚えて使い回す（とても多くなったら忘れて、覚え直す）
static NORM_CACHE: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
const NORM_CACHE_MAX: usize = 50_000;

/// 比較用に作品名を整える：全角半角統一・小文字化・[サークル名] や (Ver..) などの付加情報を除去・記号除去
pub fn normalize_title(title: &str) -> String {
    if title.is_empty() {
        return String::new();
    }
    if let Some(v) = NORM_CACHE.lock().unwrap_or_else(|e| e.into_inner()).get(title) {
        return v.clone();
    }
    let s = normalize_uncached(title);
    let mut cache = NORM_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if cache.len() >= NORM_CACHE_MAX {
        cache.clear();
    }
    cache.insert(title.to_string(), s.clone());
    s
}

fn normalize_uncached(title: &str) -> String {
    // PowerShell の -replace・-match は大文字小文字を区別しない（replace_ci・is_match_ci）。[regex]::Replace は区別する
    let mut s = lower_invariant(&nfkc_dotnet(title));
    s = replace_ci(&DLSITE_TAIL_RE, &s, "");
    // 括弧の中（サークル名・版・体験版・言語など）は外す。ただし続き物を見分ける印（前編・後編・第2章など）は残す。
    // 外してしまうと【前編】と【後編】が同じ名前になり、片方しか持っていなくても「持っている」になるため
    if s.contains(['[', '【', '(', '〔']) {
        s = BRACKET_RE
            .replace_all(&s, |m: &Captures<'_, str>| {
                let marks: Vec<&str> = SEQUEL_RE.find_iter(&m[0]).filter_map(|x| x.ok()).map(|x| x.as_str()).collect();
                format!(" {} ", marks.join(" "))
            })
            .into_owned();
    }
    s = replace_ci(&VERSION_RE, &s, " ");
    // 英語の語は単語のときだけ外す（Demon の demo、Patchwork の patch を消さない）
    s = replace_ci(&EDITION_RE, &s, " ");
    // ローマ数字だけの語（ii〜ix）を数字にして、「作品Ⅱ」「作品II」「作品2」をそろえる（Ⅱ は NFKC で II になっている）。
    // PowerShell 版は先に -match で確かめ、合ったときだけ置き換える（確かめは区別しない・置き換えは区別するので、İ の前などでずれる）
    if !is_match_ci(&ROMAN_RE, &s) {
        return keep_letters_and_numbers(&s);
    }
    s = ROMAN_RE
        .replace_all(&s, |m: &Captures<'_, str>| {
            match &m[0] {
                "ii" => "2",
                "iii" => "3",
                "iv" => "4",
                "vi" => "6",
                "vii" => "7",
                "viii" => "8",
                _ => "9",
            }
            .to_string()
        })
        .into_owned();
    keep_letters_and_numbers(&s)
}

/// 文字と数字だけ残す（.NET の [^\p{L}\p{N}] を消すのと同じ。BMP の外の文字は .NET では合わないので消える）
fn keep_letters_and_numbers(s: &str) -> String {
    s.chars().filter(|&c| is_letter_or_number(c)).collect()
}

/// .NET の [\p{L}\p{N}] に合う文字か（BMP の外の文字は .NET では 2 つの単位に分かれるので合わない）
pub fn is_letter_or_number(c: char) -> bool {
    in_ranges(&LETTER_OR_NUMBER, c)
}

/// -replace '[^\p{L}\p{N}]+', ' '（文字と数字でないものの続きを空白 1 つにする）
pub fn letters_and_numbers_spaced(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in s.chars() {
        if is_letter_or_number(c) {
            out.push(c);
            gap = false;
        } else if !gap {
            out.push(' ');
            gap = true;
        }
    }
    out
}

/// 名前の中の RJ 番号などを全部（大文字・見つけた順・重なりなし）。OwnedInside.Add
pub fn find_codes(s: &str, found: &mut Vec<String>) {
    let lower = CiView::new(&lower_invariant(s)).view;
    for c in CODE_RE.captures_iter(&lower).filter_map(|c| c.ok()) {
        if let Some(g) = c.get(1) {
            let code = g.as_str().to_ascii_uppercase();
            if !found.contains(&code) {
                found.push(code);
            }
        }
    }
}

/// 2 文字ずつに区切った集まり（.NET の文字＝UTF-16 の単位で区切る。1 文字ならその 1 文字、空なら空）。
/// 並べて重複を外した数の列にしておき、重なりは突き合わせで数える
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bigrams(Vec<u32>);

impl Bigrams {
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

pub fn bigrams(s: &str) -> Bigrams {
    let u: Vec<u16> = s.encode_utf16().collect();
    let mut v: Vec<u32> = match u.len() {
        0 => Vec::new(),
        // 1 文字は上の 16 ビットが 0。2 文字の組の 1 文字目が U+0000 になることはない（整えた名前に残らない）
        1 => vec![u[0] as u32],
        _ => u.windows(2).map(|w| ((w[0] as u32) << 16) | w[1] as u32).collect(),
    };
    v.sort_unstable();
    v.dedup();
    Bigrams(v)
}

/// 2 文字ずつに区切った重なり具合（0〜1）
pub fn dice(a: &Bigrams, b: &Bigrams) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let (mut i, mut j, mut n) = (0, 0, 0usize);
    while i < a.0.len() && j < b.0.len() {
        match a.0[i].cmp(&b.0[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                n += 1;
                i += 1;
                j += 1;
            }
        }
    }
    2.0 * n as f64 / (a.len() + b.len()) as f64
}

/// 比べる相手（整えた名前と、その 2 文字ずつの集まり）
pub struct Cand {
    pub norm: String,
    pub bigrams: Bigrams,
    /// .NET の長さ（UTF-16 の単位）
    pub len16: usize,
}

impl Cand {
    pub fn new(norm: String) -> Cand {
        Cand {
            bigrams: bigrams(&norm),
            len16: norm.encode_utf16().count(),
            norm,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BestMatch {
    /// いちばん似ている候補の番号（なければ None）
    pub index: Option<usize>,
    pub score: f64,
    /// 完全に一致した
    pub exact: bool,
}

/// 作品名にいちばん似ている候補を探す（OwnedMatch2.Best）
///   完全一致 → 1.0 ですぐ返す
///   片方がもう片方を含む（短い方が contain_min 文字以上）→ 少なくとも contain_score
///   skip に入っている候補は見ない（「別の作品」と確かめた候補）
pub fn best(w: &Cand, cands: &[Cand], contain_min: usize, contain_score: f64, skip: Option<&HashSet<usize>>) -> BestMatch {
    let mut out = BestMatch {
        index: None,
        score: 0.0,
        exact: false,
    };
    if w.norm.is_empty() {
        return out;
    }
    for (i, c) in cands.iter().enumerate() {
        if skip.is_some_and(|s| s.contains(&i)) || c.norm.is_empty() {
            continue;
        }
        if c.norm == w.norm {
            return BestMatch {
                index: Some(i),
                score: 1.0,
                exact: true,
            };
        }
        let mut s = dice(&w.bigrams, &c.bigrams);
        if w.len16.min(c.len16) >= contain_min && (w.norm.contains(&c.norm) || c.norm.contains(&w.norm)) {
            s = s.max(contain_score);
        }
        if s > out.score {
            out.score = s;
            out.index = Some(i);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_are_copied_from_powershell() {
        let core = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../owned-core.ps1")).unwrap();
        for p in [patterns::CODE, patterns::SEQUEL_MARK, patterns::EDITION_WORDS] {
            assert!(
                core.contains(&format!("'{p}'")),
                "owned-core.ps1 の正規表現が変わりました。patterns.rs を作り直してください"
            );
        }
        // 手で書いたもの（.NET の書き方から変えた \b・$ のほかは同じ）
        for p in [
            r"'\s*[|｜]\s*dlsite.*$'",
            r"'\[[^\]]*\]|【[^】]*】|\([^)]*\)|〔[^〕]*〕'",
            r"'(?:\bver(?:sion)?\.?\s*|\bv)\d+(?:[._\-]\d+)*[a-z]?'",
            r"'(?<![a-z])(viii|vii|iii|ii|ix|iv|vi)(?![a-z])'",
            r"'[^\p{L}\p{N}]'",
        ] {
            assert!(core.contains(p), "owned-core.ps1 の正規表現が変わりました: {p}");
        }
    }

    #[test]
    fn normalize_like_powershell_tests() {
        let n = normalize_title;
        let want = n("架空の冒険2");
        assert_eq!(n("架空の冒険Ⅱ"), want);
        assert_eq!(n("架空の冒険II"), want);
        assert_eq!(n("架空の冒険ＩＩ"), want);
        assert_eq!(n("架空の冒険 ii"), want);
        assert_ne!(n("架空の冒険II"), n("架空の冒険III"));
        assert_eq!(n("Fictional Mix"), "fictionalmix");
        assert_eq!(n("Via Fiction"), "viafiction");
        assert_eq!(n("I Am Fiction"), "iamfiction");
        assert_ne!(n("架空の冒険【前編】"), n("架空の冒険【後編】"));
        assert_eq!(n("架空の冒険（上巻）"), n("架空の冒険 上巻"));
        assert_eq!(n("Fiction Tale (Part 2)"), "fictiontalepart2");
        assert_eq!(n("Fiction Tale [Vol.3]"), "fictiontalevol3");
        assert_eq!(n("Demon Castle"), "demoncastle");
        assert_eq!(n("Patchwork Girl"), "patchworkgirl");
        assert_eq!(n("Fiction Tale English Patch"), "fictiontale");
        assert_eq!(n("Fiction Tale_trial"), "fictiontale");
        assert_eq!(n("ＦＩＣＴＩＯＮ　Ｔａｌｅ"), "fictiontale");
        assert_eq!(n("架空①"), n("架空1"));
        assert_eq!(n("架空〜物語～"), "架空物語");
        assert_eq!(n("架空の冒険 ver1.02 | DLsite 同人"), "架空の冒険");
        assert_eq!(n(""), "");
    }

    #[test]
    fn dotnet_quirks() {
        // .NET Framework は Dž・ẞ を小文字にしない。㋿ を NFKC で変えない
        assert_eq!(lower_invariant("AǅẞΣ"), "aǅẞσ");
        assert_eq!(nfkc_dotnet("㋿ＡⅡ"), "㋿AII");
    }

    #[test]
    fn codes() {
        assert_eq!(find_code("[架空] rj01000001 作品").as_deref(), Some("RJ01000001"));
        assert_eq!(find_code("xRJ123456"), None);
        assert_eq!(find_code("RJ123456789"), None);
        assert_eq!(find_code("VJ0123456").as_deref(), Some("VJ0123456"));
    }

    #[test]
    fn similarity() {
        assert_eq!(bigrams("a").len(), 1);
        assert_eq!(bigrams("").len(), 0);
        assert_eq!(bigrams("abab").len(), 2);
        assert_eq!(dice(&bigrams("abcd"), &bigrams("abce")), 2.0 * 2.0 / 6.0);
        let cands: Vec<Cand> = ["架空の冒険", "架空の冒険外伝", "ちがう名前"]
            .iter()
            .map(|s| Cand::new(s.to_string()))
            .collect();
        let w = Cand::new("架空の冒険".into());
        assert_eq!(
            best(&w, &cands, 4, 0.85, None),
            BestMatch {
                index: Some(0),
                score: 1.0,
                exact: true
            }
        );
        let skip: HashSet<usize> = [0].into();
        let m = best(&w, &cands, 4, 0.85, Some(&skip));
        assert_eq!((m.index, m.score, m.exact), (Some(1), 0.85, false));
    }
}

/// PowerShell 版（owned-core.ps1）と同じ作品名を通して、答えが同じかを比べる。powershell.exe（5.1）を使う
#[cfg(test)]
pub(crate) mod ps_diff {
    use super::*;
    use crate::testutil::{Lcg, repo, run_ps};
    use serde_json::json;

    /// 作品名の部品（すべて架空）。.NET とちがいが出やすい文字も入れる（照らし合わせの突き合わせでも使う）
    pub(crate) const PARTS: &[&str] = &[
        "架空の冒険",
        "架空の物語",
        "Fiction Tale",
        "Fictional",
        "ＦＩＣＴＩＯＮ",
        "ﾌｨｸｼｮﾝ",
        "ﾊﾟﾝ",
        "Ⅱ",
        "II",
        "ii",
        "iii",
        "Ⅳ",
        "ix",
        "vi",
        "Ⅷ",
        "ⅷ",
        "mix",
        "via",
        "Civil",
        "I",
        "X",
        "[架空サークル]",
        "【前編】",
        "【後編】",
        "【第2章】",
        "(Part 2)",
        "[Vol.3]",
        "（上巻）",
        "〔おまけ〕",
        "第2章",
        "第 十 話",
        "第三幕",
        "中編",
        "完結編",
        "下巻",
        "episode 3",
        "season2",
        "chapter.10",
        "ep1",
        "vol 2",
        "ver1.02",
        "v1.10a",
        "Version 2",
        "Ver.1.0.3",
        "V2",
        "_trial",
        "Demo",
        "Demon",
        "Patchwork",
        "English Patch",
        "translation",
        " | DLsite 同人",
        "｜DLsite",
        "①",
        "〜",
        "～",
        "・",
        "!",
        "？",
        "RJ01000001",
        "rj123456",
        "VJ0123456789",
        "xRJ123456",
        "RE1234567",
        "BJ１２３４５６",
        "㋿",
        "ǅ",
        "İ",
        "ẞ",
        "Σ",
        "ς",
        "é",
        "e\u{301}",
        "😀",
        "𠮷",
        "Ϳ",
        "Ⴀ",
        "\u{1C90}",
        "K",
        "\u{212A}",
        "\u{2126}",
        "demo\u{130}",
        "\u{130}v2",
        "Ver2\u{130}",
        "ſ",
        "١٢٣",
        "\u{939}\u{93F}v2",
        "\u{200D}v3",
        "ゔ",
        "ｶﾞ",
        "㍻",
        "㌔",
        "ﬁ",
        "²",
        "½",
        "\u{3000}",
        "\t",
        "\n",
        "-",
        "_",
        " ",
    ];

    fn titles() -> Vec<String> {
        let mut out: Vec<String> = PARTS.iter().map(|s| s.to_string()).collect();
        // 版の種類の語（owned-core.ps1 から写したもの）を、そのままと括弧つきで
        let words = patterns::EDITION_WORDS.split("|(?<!").next().unwrap();
        for w in words.split('|') {
            out.push(format!("架空の冒険 {w}"));
            out.push(format!("架空の冒険({w})"));
        }
        let fixture = std::fs::read_to_string(repo().join("tests/fixtures/normalize-titles.txt")).unwrap();
        out.extend(fixture.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from));
        let seps = ["", " ", "_", "-", "　"];
        let mut r = Lcg(20261211);
        for _ in 0..2000 {
            let n = 1 + r.next(5);
            let mut t = String::new();
            for k in 0..n {
                if k > 0 {
                    t.push_str(seps[r.next(seps.len())]);
                }
                t.push_str(PARTS[r.next(PARTS.len())]);
            }
            out.push(t);
        }
        out
    }

    const SCRIPT: &str = r#"param([string]$Root, [string]$In, [string]$Out)
$ErrorActionPreference = 'Stop'
. (Join-Path $Root 'owned-core.ps1')
$titles = ConvertFrom-Json ([IO.File]::ReadAllText($In, [Text.Encoding]::UTF8))
$norms = New-Object System.Collections.Generic.List[string]
$codes = New-Object System.Collections.Generic.List[string]
foreach ($t in $titles) {
  $norms.Add((Normalize-Title $t))
  if ($t -match $script:CodeRe) { $codes.Add($Matches[1].ToUpperInvariant()) } else { $codes.Add('') }
}
$half = [int][Math]::Floor($norms.Count / 4)
$cn = [string[]]$norms.GetRange($half, $norms.Count - $half).ToArray()
$cb = [System.Collections.Generic.HashSet[string][]]@(foreach ($n in $cn) { ,(Get-Bigrams $n) })
$skip = New-Object 'System.Collections.Generic.HashSet[int]'
foreach ($i in 1, 5, 7) { [void]$skip.Add($i) }
$best = New-Object System.Collections.Generic.List[string]
for ($i = 0; $i -lt $half; $i++) {
  $w = $norms[$i]
  foreach ($s in @($null, $skip)) {
    $m = [OwnedMatch2]::Best($w, (Get-Bigrams $w), $cn, $cb, 4, 0.85, $s)
    $best.Add(('{0} {1} {2}' -f [int]$m[0], [BitConverter]::DoubleToInt64Bits($m[1]), [int]$m[2]))
  }
}
$o = [ordered]@{ norms = $norms.ToArray(); codes = $codes.ToArray(); best = $best.ToArray() }
[IO.File]::WriteAllText($Out, (ConvertTo-Json -InputObject $o -Compress -Depth 3), (New-Object Text.UTF8Encoding $false))
"#;

    #[test]
    fn same_as_powershell() {
        let titles = titles();
        let ps = run_ps(SCRIPT, &json!(titles));
        let strs = |k: &str| -> Vec<String> { ps[k].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect() };
        let (pn, pc, pb) = (strs("norms"), strs("codes"), strs("best"));
        assert_eq!(pn.len(), titles.len());
        let norms: Vec<String> = titles.iter().map(|t| normalize_title(t)).collect();
        let mut bad = Vec::new();
        for (i, t) in titles.iter().enumerate() {
            if norms[i] != pn[i] {
                bad.push(format!("整え {t:?}: PS {:?} / Rust {:?}", pn[i], norms[i]));
            }
            let code = find_code(t).unwrap_or_default();
            if code != pc[i] {
                bad.push(format!("番号 {t:?}: PS {:?} / Rust {code:?}", pc[i]));
            }
        }
        let half = norms.len() / 4;
        let cands: Vec<Cand> = norms[half..].iter().cloned().map(Cand::new).collect();
        let skip: HashSet<usize> = [1, 5, 7].into();
        let mut k = 0;
        for w in &norms[..half] {
            let w = Cand::new(w.clone());
            for s in [None, Some(&skip)] {
                let m = best(&w, &cands, 4, 0.85, s);
                let mine = format!(
                    "{} {} {}",
                    m.index.map_or(-1, |i| i as i64),
                    m.score.to_bits() as i64,
                    m.exact as i32
                );
                if mine != pb[k] {
                    bad.push(format!("似かた {:?}: PS {} / Rust {mine}", w.norm, pb[k]));
                }
                k += 1;
            }
        }
        assert!(
            bad.is_empty(),
            "PowerShell とちがう答えが {} 件:\n{}",
            bad.len(),
            bad[..bad.len().min(20)].join("\n")
        );
        eprintln!("PowerShell と同じ：作品名 {} 件・似かた {} 回", titles.len(), k);
    }
}
