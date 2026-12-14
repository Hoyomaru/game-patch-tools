// 手元の作品の見分け・中の手がかり・DLsite の検索（owned-identify.ps1 と、owned-dedupe.ps1 の Get-WorkCode）。
// ネットに送るのは、検索する言葉（ゲームの中の作品名か、フォルダ名を整えたもの）だけ

use crate::dedupe::is_game_folder;
use crate::owned::Candidate;
use crate::pathsep::SEP;
use crate::patterns;
use crate::title::{NET_W, ci_capture1, ci_is_match, ci_key, ci_regex, ci_replace, find_code, lower_invariant, nfkc_dotnet};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

/// .NET の [IO.Path]::GetDirectoryName（\ で区切ったパス）。根（C:\・\\server\share）とそれより短いものは None
pub fn directory_name(p: &str) -> Option<String> {
    let root = root_len(p);
    if p.len() <= root {
        return None;
    }
    let cut = p.rfind(SEP)?;
    if cut < root {
        // 根のすぐ下（C:\a → C:\）
        return Some(p[..root].to_string());
    }
    // 区切りが続くとき（C:\a\\b）は、まとめて外す
    let parent = p[..cut].trim_end_matches(SEP);
    if parent.len() < root {
        return Some(p[..root].to_string());
    }
    Some(parent.to_string())
}

/// UNC の頭（\\server\share の \\。ほかの OS では //）
const UNC: &str = if SEP == '\\' { r"\\" } else { "//" };

/// 根の長さ（C:\ は 3、C: は 2、\\server\share は末尾の \ を含めない長さ。.NET の GetPathRoot）
fn root_len(p: &str) -> usize {
    let b = p.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return if b.len() >= 3 && b[2] == SEP as u8 { 3 } else { 2 };
    }
    if let Some(rest) = p.strip_prefix(UNC) {
        // \\server\share
        let mut parts = 0;
        for (i, c) in rest.char_indices() {
            if c == SEP {
                parts += 1;
                if parts == 2 {
                    return 2 + i;
                }
            }
        }
        return p.len();
    }
    usize::from(b.first() == Some(&(SEP as u8)))
}

/// パスの親を近い順に（自分は含まない。末尾の \ は外す）。OwnedMatch2.Ancestors
pub fn ancestors(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut p = directory_name(path);
    while let Some(d) = p {
        out.push(d.trim_end_matches(SEP).to_string());
        p = directory_name(&d);
    }
    out
}

/// 作品の単位（フォルダかアーカイブ）
#[derive(Debug, Clone, PartialEq)]
pub struct WorkUnit {
    pub path: String,
    pub name: String,
    pub is_archive: bool,
}

/// 手元の作品の単位を見分ける（名前に番号があるものも返す）。
///   作品のもと：印のあるフォルダ（外側に印のあるフォルダがないもの）・アーカイブ（ゲームのフォルダの中にあるものは除く）・
///   印のない候補で、下に候補の印のあるフォルダがなく、直下の子にディスクで見て印のあるフォルダがちょうど 1 つのもの。
///   印のあるフォルダのすぐ外側が印のない候補で、その下にあるユニットがそれ 1 つだけなら、外側を作品にする。
///   ゲームフォルダとその親は除く。作品の下にある作品は除く。
/// パスの比べ方は PowerShell の @{} と同じく大文字小文字を区別しない。並びは候補の順（PowerShell 版は @{} の順で決まらない）
pub fn work_units(cands: &[Candidate], game_dirs: &[String]) -> Vec<WorkUnit> {
    // 鍵（小文字）→ (パス, フォルダか)。同じ鍵があれば後のもの（$byPath[$p] = $c）
    let mut order: Vec<String> = Vec::new();
    let mut by_path: HashMap<String, (String, bool)> = HashMap::new();
    for c in cands {
        let p = c.path.trim_end_matches(SEP).to_string();
        let k = ci_key(&p);
        let is_dir = Path::new(&p).is_dir();
        if !by_path.contains_key(&k) {
            order.push(k.clone());
        }
        by_path.insert(k, (p, is_dir));
    }
    let anc = |p: &str| -> Vec<String> { ancestors(p).iter().map(|a| ci_key(a)).collect() };
    let marker: HashSet<String> = order
        .iter()
        .filter(|k| by_path[*k].1 && is_game_folder(&by_path[*k].0))
        .cloned()
        .collect();
    let under_marker: HashSet<String> = order
        .iter()
        .filter(|k| anc(&by_path[*k].0).iter().any(|a| marker.contains(a)))
        .cloned()
        .collect();
    let top_markers: Vec<String> = order
        .iter()
        .filter(|k| marker.contains(*k) && !under_marker.contains(*k))
        .cloned()
        .collect();
    let mut archives: Vec<String> = order
        .iter()
        .filter(|k| !by_path[*k].1 && !under_marker.contains(*k))
        .cloned()
        .collect();
    let mut has_marker_below: HashSet<String> = HashSet::new();
    for m in &top_markers {
        has_marker_below.extend(anc(&by_path[m].0));
    }
    let mut disk_works: Vec<String> = Vec::new();
    for k in &order {
        let (p, is_dir) = &by_path[k];
        if !is_dir || marker.contains(k) || has_marker_below.contains(k) || under_marker.contains(k) {
            continue;
        }
        let mut kids = 0;
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink())
                    && Path::new(&e.path()).is_dir()
                    && is_game_folder(&format!("{p}{SEP}{}", e.file_name().to_string_lossy()))
                {
                    kids += 1;
                    if kids > 1 {
                        break;
                    }
                }
            }
        }
        if kids == 1 {
            disk_works.push(k.clone());
        }
    }
    // ディスクで見た作品のさらに下の候補は、その作品の中のもの
    let disk_set: HashSet<String> = disk_works.iter().cloned().collect();
    if !disk_set.is_empty() {
        disk_works.retain(|d| !anc(&by_path[d].0).iter().any(|a| disk_set.contains(a)));
        archives.retain(|a| !anc(&by_path[a].0).iter().any(|x| disk_set.contains(x)));
    }
    // フォルダごとに、その下にあるユニットの数
    let mut below: HashMap<String, usize> = HashMap::new();
    for u in top_markers.iter().chain(&archives).chain(&disk_works) {
        for a in anc(&by_path[u].0) {
            *below.entry(a).or_default() += 1;
        }
    }
    // 作品（鍵 → (パス, アーカイブか)）。入れた順を覚え、同じ鍵は前の場所のまま値だけ変える
    let mut works: Vec<(String, String, bool)> = Vec::new();
    let mut put = |k: String, p: String, archive: bool| match works.iter_mut().find(|w| w.0 == k) {
        Some(w) => w.2 = archive,
        None => works.push((k, p, archive)),
    };
    for m in &top_markers {
        let mp = &by_path[m].0;
        let mut w = (m.clone(), mp.clone());
        if let Some(parent) = directory_name(mp) {
            let pk = ci_key(&parent);
            if by_path.get(&pk).is_some_and(|(_, d)| *d) && below.get(&pk) == Some(&1) {
                w = (pk.clone(), by_path[&pk].0.clone());
            }
        }
        put(w.0, w.1, false);
    }
    for d in &disk_works {
        put(d.clone(), by_path[d].0.clone(), false);
    }
    for a in &archives {
        put(a.clone(), by_path[a].0.clone(), true);
    }
    let work_set: HashSet<String> = works.iter().map(|w| w.0.clone()).collect();
    let mut blocked: HashSet<String> = HashSet::new();
    for r in game_dirs.iter().filter(|r| !r.is_empty()) {
        let r = r.trim_end_matches(SEP);
        blocked.insert(ci_key(r));
        blocked.extend(anc(r));
    }
    works
        .into_iter()
        .filter(|(k, p, _)| !blocked.contains(k) && !anc(p).iter().any(|a| work_set.contains(a)))
        .map(|(_, p, archive)| WorkUnit {
            name: p.rsplit(SEP).next().unwrap_or(&p).to_string(),
            path: p,
            is_archive: archive,
        })
        .collect()
}

static STORE_PREFIX_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"^\s*(steam\s+(\d+)|fanza\s+([a-z0-9_]+)|booth\s+(\d+)|getchu\s+(\d+)|digiket\s+(itm\d+))(?:\s|$)").unwrap()
});

/// 名前の番号：RJ番号（大文字）、名前の頭の「Steam 数字」「FANZA 番号」「BOOTH 数字」「Getchu 数字」「DiGiket ITM番号」。なければ空
pub fn work_code(name: &str) -> String {
    if let Some(c) = find_code(name) {
        return c;
    }
    // .NET の (?i) は国の設定で小文字にして比べる。番号の部分は ASCII だけなので、ASCII のまま取り出す
    let lower = lower_invariant(name);
    if lower.len() != name.len() {
        // 小文字にすると長さが変わる文字があるときは、位置がずれないよう ASCII だけ小文字にして比べる
        return store_code_of(&name.to_ascii_lowercase(), name);
    }
    store_code_of(&lower, name)
}

fn store_code_of(lower: &str, orig: &str) -> String {
    let Some(c) = STORE_PREFIX_RE.captures(lower) else {
        return String::new();
    };
    let g = |i: usize| c.get(i).map(|m| &orig[m.start()..m.end()]);
    if let Some(n) = g(2) {
        format!("Steam {n}")
    } else if let Some(n) = g(3) {
        format!("FANZA {}", n.to_ascii_lowercase())
    } else if let Some(n) = g(4) {
        format!("BOOTH {n}")
    } else if let Some(n) = g(5) {
        format!("Getchu {n}")
    } else if let Some(n) = g(6) {
        format!("DiGiket {}", n.to_ascii_uppercase())
    } else {
        String::new()
    }
}

/// 名前に RJ番号のない手元の作品（ブックマークに当たらないもの）を見分ける（Get-UnknownWorks）。
/// exclude_paths（ブックマークで当たった候補・「たぶん」の候補）とその親は除く
pub fn unknown_works(cands: &[Candidate], exclude_paths: &[String], game_dirs: &[String]) -> Vec<WorkUnit> {
    let mut blocked: HashSet<String> = HashSet::new();
    for r in exclude_paths.iter().filter(|r| !r.is_empty()) {
        let r = r.trim_end_matches(SEP);
        blocked.insert(ci_key(r));
        blocked.extend(ancestors(r).iter().map(|a| ci_key(a)));
    }
    work_units(cands, game_dirs)
        .into_iter()
        .filter(|u| find_code(&u.name).is_none() && !blocked.contains(&ci_key(&u.path)))
        .collect()
}

// ---------- 中の手がかり ----------

/// 中を見るテキストファイルの拡張子
const INSIDE_TEXT_EXT: [&str; 8] = [".txt", ".url", ".html", ".htm", ".md", ".ini", ".json", ".nfo"];
/// 1 つの作品で見るファイルの数の上限（浅いところから見る）
const INSIDE_MAX_FILES: usize = 5000;
const INSIDE_MAX_TEXT_BYTES: u64 = 200 * 1024;
const INSIDE_MAX_TEXTS: usize = 50;
/// 同時に調べる作品の数
pub const INSIDE_PARALLEL: usize = 8;

/// .NET の FileInfo.Extension・Path.GetExtension（最後の点から。点で終われば空。\・/・: より前は見ない）
fn extension(name: &str) -> &str {
    let name = name.rsplit(['\\', '/', ':']).next().unwrap_or(name);
    match name.rfind('.') {
        Some(i) if i + 1 < name.len() => &name[i..],
        _ => "",
    }
}

/// File.ReadAllText（BOM を見て、なければ UTF-8。読めないバイトは置き換える）
pub fn read_all_text(b: &[u8]) -> String {
    if let Some(rest) = b.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if b.starts_with(b"\xFF\xFE\x00\x00") {
        let cps = b[4..].as_chunks::<4>().0.iter().map(|&c| u32::from_le_bytes(c));
        return cps.map(|c| char::from_u32(c).unwrap_or('\u{FFFD}')).collect();
    }
    if let Some(rest) = b.strip_prefix(b"\xFF\xFE") {
        return utf16(rest, false);
    }
    if let Some(rest) = b.strip_prefix(b"\xFE\xFF") {
        return utf16(rest, true);
    }
    String::from_utf8_lossy(b).into_owned()
}

fn utf16(b: &[u8], big: bool) -> String {
    let u: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| if big { u16::from_be_bytes(c) } else { u16::from_le_bytes(c) })
        .collect();
    String::from_utf16_lossy(&u)
}

/// フォルダの中のファイル名（5000 個まで）と、小さなテキストファイル（200KB 未満、50 個まで）の中身から RJ番号を探す
/// （Find-InsideCodes・OwnedInside.Find）。戻り値: 見つけた順の RJ番号（大文字・重複なし）。アーカイブ・ないパスは空
pub fn find_inside_codes(path: &str) -> Vec<String> {
    use platform::sys::MetadataAttrs;
    let mut found = Vec::new();
    if !Path::new(path).is_dir() {
        return found;
    }
    // 浅い階層から順に見る（readme などは浅いところにあることが多い）。(名前, フルパス, 大きさ)
    let mut files: Vec<(String, std::path::PathBuf, Option<u64>)> = Vec::new();
    let mut queue = std::collections::VecDeque::from([std::path::PathBuf::from(path)]);
    while let Some(d) = queue.pop_front() {
        if files.len() >= INSIDE_MAX_FILES {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        // .NET は先にファイル、次にフォルダを列挙する（つなぎの先のフォルダも入る）
        let mut dirs = Vec::new();
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.file_attributes() & 0x10 != 0 {
                dirs.push(e.path());
            } else if files.len() < INSIDE_MAX_FILES {
                files.push((e.file_name().to_string_lossy().into_owned(), e.path(), Some(m.len())));
            }
        }
        queue.extend(dirs);
    }
    for (name, _, _) in &files {
        crate::title::find_codes(name, &mut found);
    }
    let mut n = 0;
    for (name, p, len) in &files {
        if n >= INSIDE_MAX_TEXTS {
            break;
        }
        let Some(len) = len else { continue };
        let ext = extension(name);
        if *len >= INSIDE_MAX_TEXT_BYTES || !INSIDE_TEXT_EXT.iter().any(|x| x.eq_ignore_ascii_case(ext)) {
            continue;
        }
        n += 1;
        if let Ok(b) = std::fs::read(p) {
            crate::title::find_codes(&read_all_text(&b), &mut found);
        }
    }
    found
}

/// find_inside_codes を何作品か同時に行う（Find-InsideCodesMany）。戻り値: paths と同じ順
pub fn find_inside_codes_many(paths: &[String]) -> Vec<Vec<String>> {
    parallel_map(paths, INSIDE_PARALLEL, |p| find_inside_codes(p))
}

/// items を threads 本で同時に f に通す（戻り値は同じ順）
pub fn parallel_map<T: Sync, R: Send + Default + Clone>(items: &[T], threads: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out: Vec<std::sync::Mutex<R>> = (0..items.len()).map(|_| std::sync::Mutex::new(R::default())).collect();
    std::thread::scope(|s| {
        for _ in 0..threads.max(1).min(items.len().max(1)) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= items.len() {
                        break;
                    }
                    let r = f(&items[i]);
                    *out[i].lock().unwrap_or_else(|e| e.into_inner()) = r;
                }
            });
        }
    });
    out.into_iter().map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner())).collect()
}

/// Read-JsonFile（読めなければ None）
fn read_json_file(p: &Path) -> Option<Value> {
    crate::settings::read_json(p).ok()
}

/// PowerShell の $j.a.b（名前の大文字小文字は区別しない）
fn prop<'a>(v: &'a Value, name: &str) -> Option<&'a Value> {
    v.as_object().and_then(|o| crate::values::get_ci(o, name))
}

/// truthy なら [string] にして Trim したもの
fn truthy_text(v: Option<&Value>) -> Option<String> {
    v.filter(|v| crate::values::truthy(v))
        .map(|v| crate::values::ps_string(v).trim().to_string())
}

/// ReadAllLines（BOM があればそれ、なければ codepage で読む）
fn read_all_lines(p: &Path, codepage: u32) -> Option<Vec<String>> {
    let b = std::fs::read(p).ok()?;
    let has_bom = b.starts_with(b"\xEF\xBB\xBF") || b.starts_with(b"\xFF\xFE") || b.starts_with(b"\xFE\xFF");
    let text = if has_bom || codepage == 65001 {
        read_all_text(&b)
    } else {
        crate::winsys::decode_codepage(&b, codepage)
    };
    Some(split_lines(&text))
}

/// StreamReader.ReadLine の区切り（\r\n・\n・\r）で分ける。最後の区切りの後ろが空なら入れない
fn split_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\r' => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
                out.push(std::mem::take(&mut cur));
            }
            '\n' => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

static INI_TITLE_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"^\s*Title\s*=\s*(.+?)\s*$"));

/// ゲームの中に書いてある作品名（Get-InnerGameTitle）。なければ空。
///   ツクールMV/MZ の System.json の gameTitle → ツクールVX/XP の Game.ini の Title（Shift_JIS）→ package.json の window.title か name →
///   Unity の *_Data\app.info の 2 行目
pub fn inner_game_title(path: &str) -> String {
    let base = Path::new(path);
    if !base.is_dir() {
        return String::new();
    }
    for rel in [format!("data{SEP}System.json"), format!("www{SEP}data{SEP}System.json")] {
        let p = base.join(rel);
        if p.is_file()
            && let Some(t) = read_json_file(&p).and_then(|j| truthy_text(prop(&j, "gameTitle")))
        {
            return t;
        }
    }
    let p = base.join("Game.ini");
    if p.is_file()
        && let Some(lines) = read_all_lines(&p, 932)
    {
        for l in lines {
            if let Some(t) = ci_capture1(&INI_TITLE_RE, &l) {
                return t;
            }
        }
    }
    let p = base.join("package.json");
    if p.is_file()
        && let Some(j) = read_json_file(&p)
    {
        if let Some(t) = truthy_text(
            prop(&j, "window")
                .filter(|w| crate::values::truthy(w))
                .and_then(|w| prop(w, "title")),
        ) {
            return t;
        }
        if let Some(t) = truthy_text(prop(&j, "name")) {
            return t;
        }
    }
    for d in crate::winsys::find_names(path, "*_Data", true) {
        let p = base.join(&d).join("app.info");
        if p.is_file()
            && let Some(l) = read_all_lines(&p, 65001)
            && l.len() >= 2
            && !l[1].trim().is_empty()
        {
            return l[1].trim().to_string();
        }
    }
    String::new()
}

/// テキストファイルを、文字コードを見分けて読む（Read-TextAnyEncoding）：BOM があればそれ、UTF-8 として正しければ UTF-8、ほかは Shift_JIS
pub fn read_text_any_encoding(b: &[u8]) -> String {
    if let Some(rest) = b.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = b.strip_prefix(b"\xFF\xFE") {
        return utf16(rest, false);
    }
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => crate::winsys::decode_codepage(b, 932),
    }
}

static README_NAME_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(patterns::README_NAME));
static README_LABEL_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(patterns::README_LABEL));
static README_DECO_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(patterns::README_DECO));
static QUOTE_ENDS_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"^[「『]|[」』]$"));
static HASH_HEAD_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"^#+\s*"));
static WRAPPED_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"^[【「『\[［](.+)[】」』\]］]$"));
static URL_OR_DATE_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"https?://|^\d{2,4}[/.\-年]\d{1,2}"));
static LETTER_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"[\p{L}]"));

/// .NET の文字数（UTF-16 の単位）
pub fn net_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// readme の文字から作品名らしいもの（Get-ReadmeTitleFromText）。見出しの付いた行（作品名：〇〇）を先に探し、なければ最初の意味のある行。
/// どちらもなければ空
pub fn readme_title_from_text(text: &str) -> String {
    // -split "\r?\n" の先頭 80 行
    let lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).take(80).collect();
    for l in &lines {
        if let Some(m) = ci_capture1(&README_LABEL_RE, l) {
            let v = ci_replace(&QUOTE_ENDS_RE, &ci_replace(&README_DECO_RE, &m, ""), "");
            let v = v.trim();
            if (2..=80).contains(&net_len(v)) {
                return v.to_string();
            }
        }
    }
    let mut seen = 0;
    for l in &lines {
        let v = ci_replace(&README_DECO_RE, &ci_replace(&HASH_HEAD_RE, l, ""), "");
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        seen += 1;
        if seen > 5 {
            break;
        }
        let v = ci_capture1(&WRAPPED_RE, v).unwrap_or_else(|| v.to_string());
        let v = v.trim();
        if !(2..=60).contains(&net_len(v)) {
            continue;
        }
        // RJ番号の入った行（「作品番号 RJ01234567」など）も作品名ではない
        if ci_is_match(&README_NAME_RE, v) || ci_is_match(&URL_OR_DATE_RE, v) || find_code(v).is_some() || !ci_is_match(&LETTER_RE, v) {
            continue;
        }
        return v.to_string();
    }
    String::new()
}

/// .NET の Path.GetFileNameWithoutExtension
pub fn name_without_ext(name: &str) -> &str {
    // .NET Framework は : でも区切る
    let leaf = name.rsplit(['\\', '/', ':']).next().unwrap_or(name);
    match leaf.rfind('.') {
        Some(i) => &leaf[..i],
        None => leaf,
    }
}

/// フォルダ（と、すぐ下のフォルダ）の readme らしいテキストファイル（200KB 未満）から、作品名らしいものを max 個まで（重なりなし）
/// （Get-ReadmeTitles）。アーカイブ・ないパスは空
pub fn readme_titles(path: &str, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if path.is_empty() || !Path::new(path).is_dir() {
        return out;
    }
    let mut dirs = vec![path.to_string()];
    if let Ok(rd) = std::fs::read_dir(path) {
        use platform::sys::MetadataAttrs;
        dirs.extend(
            rd.flatten()
                .filter(|e| e.metadata().is_ok_and(|m| m.file_attributes() & 0x10 != 0))
                .map(|e| e.path().to_string_lossy().into_owned()),
        );
    }
    for d in dirs {
        let mut files: Vec<String> = match std::fs::read_dir(&d) {
            Ok(rd) => rd
                .flatten()
                .filter(|e| {
                    use platform::sys::MetadataAttrs;
                    e.metadata().is_ok_and(|m| m.file_attributes() & 0x10 == 0)
                })
                .map(|e| e.path().to_string_lossy().into_owned())
                .filter(|f| {
                    let leaf = f.rsplit(SEP).next().unwrap_or(f);
                    let ext = extension_of_path(leaf);
                    ["", ".txt", ".md"].iter().any(|x| crate::title::ci_eq(x, ext)) && ci_is_match(&README_NAME_RE, name_without_ext(leaf))
                })
                .collect(),
            Err(_) => continue,
        };
        // Sort-Object（国の設定の並び。大文字小文字を区別しない）
        files.sort_by(|a, b| crate::winsys::compare_culture_ignore_case(a, b));
        for f in files {
            let Ok(m) = std::fs::metadata(&f) else { continue };
            if m.len() >= INSIDE_MAX_TEXT_BYTES {
                continue;
            }
            let Ok(b) = std::fs::read(&f) else { continue };
            let t = readme_title_from_text(&read_text_any_encoding(&b));
            if !t.is_empty() && !out.contains(&t) {
                out.push(t);
            }
            if out.len() >= max {
                return out;
            }
        }
    }
    out
}

/// .NET の Path.GetExtension（点が最後なら空）
fn extension_of_path(leaf: &str) -> &str {
    extension(leaf)
}

// ---------- 検索する言葉 ----------

static BRACKETS_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(r"\[[^\]]*\]|【[^】]*】|\([^)]*\)|〔[^〕]*〕"));
/// 名前の中の版の文字（owned-rename.ps1 の $script:VersionRe と同じ形。大文字小文字は区別しない）
pub static TERM_VERSION_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    ci_regex(&format!(
        r"(?:(?<![a-z0-9])ver(?:sion)?\.?\s*|(?<![a-z0-9])v)\d+(?:[._\-]\d+)*[a-z]?(?![{w}.])",
        w = *NET_W
    ))
});
static TERM_EDITION_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| ci_regex(patterns::SEARCH_EDITION));
static DOTTED_VERSION_RE: LazyLock<fancy_regex::Regex> =
    LazyLock::new(|| ci_regex(r"(?<![\p{L}\p{N}.])\d+(?:\.\d+)+[a-z]{0,3}(?![\p{L}\p{N}])"));
static PLATFORM_RE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    ci_regex(r"(?<![a-z])(win(?:dows)?(?:32|64)?|mac|linux|android|x64|x86|64bit|32bit|fixed|fix|ea|early access)(?![a-z])")
});

/// フォルダ名（アーカイブなら拡張子を除く）から検索する言葉を作る（New-SearchTerm）：版・括弧の中・「体験版」などを除き、
/// 記号は空白 1 つにまとめる
pub fn new_search_term(name: &str, is_archive: bool) -> String {
    let s = if is_archive { name_without_ext(name) } else { name };
    let s = nfkc_dotnet(s);
    let s = ci_replace(&BRACKETS_RE, &s, " ");
    let s = ci_replace(&TERM_VERSION_RE, &s, " ");
    let s = ci_replace(&TERM_EDITION_RE, &s, " ");
    let s = ci_replace(&DOTTED_VERSION_RE, &s, " ");
    let s = ci_replace(&PLATFORM_RE, &s, " ");
    crate::title::letters_and_numbers_spaced(&s).trim().to_string()
}

/// 検索して 0 件だったときに使う、短くした言葉（最大 2 つ。Get-SearchFallbacks）。日本語などを含む言葉だけ
///   1. 空白で区切れていれば、一番長い部分  2. その前半（3 文字以上のときだけ）
pub fn search_fallbacks(term: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if term.is_ascii() {
        return out;
    }
    let parts: Vec<&str> = term.split(char::is_whitespace).filter(|p| !p.is_empty()).collect();
    // Sort-Object Length -Descending の先頭（同じ長さのものの並びも 5.1 と同じにする）
    let mut by_len = parts.clone();
    crate::values::ps_sort(&mut by_len, &|a: &&str, b: &&str| net_len(b).cmp(&net_len(a)));
    let Some(&longest) = by_len.first() else {
        return out;
    };
    if parts.len() > 1 {
        out.push(longest.to_string());
    }
    let u: Vec<u16> = longest.encode_utf16().collect();
    let half = String::from_utf16_lossy(&u[..u.len().div_ceil(2)]);
    if net_len(&half) >= 3 && half != longest && !out.contains(&half) {
        out.push(half);
    }
    out
}

// ---------- DLsite の検索 ----------

/// R18 と全年齢の売り場
pub const SEARCH_FLOORS: [&str; 2] = ["maniax", "home"];

/// 検索で見つかった作品
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub code: String,
    pub title: String,
    pub floor: String,
}

static SEARCH_ITEM_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"(?s)<dd class="work_name">.*?<a [^>]*href="[^"]*/product_id/((?:RJ|VJ|BJ|RE)\d{6,8})\.html"[^>]*title="([^"]*)""#)
        .unwrap()
});

/// DLsite の検索（/fsr/ajax/）の返事（JSON の中に HTML）から、作品を上から 5 件（同じ番号は 1 つ）読む（ConvertFrom-DLsiteSearch）。形が違えば空
pub fn parse_dlsite_search(json: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let Ok(v) = serde_json::from_str::<Value>(json.trim_start_matches('\u{feff}')) else {
        return out;
    };
    let html = prop(&v, "search_result").map(crate::values::ps_string).unwrap_or_default();
    for c in SEARCH_ITEM_RE.captures_iter(&html) {
        let code = crate::title::upper_invariant(&c[1]);
        if out.iter().any(|(k, _)| *k == code) {
            continue;
        }
        out.push((code, crate::wishlist::html_decode(&c[2])));
        if out.len() >= 5 {
            break;
        }
    }
    out
}

/// .NET 4.5 以降の Uri.EscapeDataString（A-Z a-z 0-9 - . _ ~ 以外を %XX にする）
pub fn escape_data_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// DLsite の検索の URL。空白を %20 にすると DLsite が 403 で断るので + にする（+ そのものは %2B になる）
pub fn dlsite_search_url(floor: &str, term: &str) -> String {
    format!(
        "https://www.dlsite.com/{floor}/fsr/ajax/=/language/jp/keyword/{}/",
        escape_data_string(term).replace("%20", "+")
    )
}

/// 検索の問い合わせ（テストで差し替える）。URL と同じ順の本文（取れなかったものは None）
pub trait SearchFetch {
    fn fetch(&self, urls: &[String]) -> Vec<Option<String>>;
}

/// 本物：いくつかの URL を同時に取る（10 秒まで）
pub struct NetSearch;

impl SearchFetch for NetSearch {
    fn fetch(&self, urls: &[String]) -> Vec<Option<String>> {
        parallel_map(urls, urls.len(), |u| crate::stores::http_text_utf8(u, Duration::from_secs(10)).ok())
    }
}

/// 検索の結果（Ok：どちらの売り場も返事が取れたか。Hits：R18 → 全年齢の順。used_term：最後に検索した言葉）
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchResult {
    pub ok: bool,
    pub hits: Vec<Hit>,
    pub used_term: String,
}

/// 検索する言葉で DLsite の R18 と全年齢の売り場を同時に検索する（Search-DLsite。送るのは言葉だけ）
pub fn search_dlsite(term: &str, f: &dyn SearchFetch) -> SearchResult {
    let urls: Vec<String> = SEARCH_FLOORS.iter().map(|fl| dlsite_search_url(fl, term)).collect();
    let texts = f.fetch(&urls);
    let mut r = SearchResult {
        ok: true,
        hits: Vec::new(),
        used_term: term.to_string(),
    };
    for (i, floor) in SEARCH_FLOORS.iter().enumerate() {
        let Some(Some(body)) = texts.get(i) else {
            r.ok = false;
            continue;
        };
        for (code, title) in parse_dlsite_search(body) {
            r.hits.push(Hit {
                code,
                title,
                floor: floor.to_string(),
            });
        }
    }
    r
}

/// search_dlsite して、返事は取れたのに 0 件なら、短くした言葉で検索し直す（Search-DLsiteWithFallback）。
/// 問い合わせの間は gap_ms あける。cancelled が真になったら、あける途中でやめる
pub fn search_dlsite_with_fallback(term: &str, f: &dyn SearchFetch, gap_ms: u64, cancelled: &dyn Fn() -> bool) -> SearchResult {
    let mut r = search_dlsite(term, f);
    if r.ok && r.hits.is_empty() {
        for fb in search_fallbacks(term) {
            let mut w = 0;
            while w < gap_ms && !cancelled() {
                std::thread::sleep(Duration::from_millis(50));
                w += 50;
            }
            r = search_dlsite(&fb, f);
            if !r.ok || !r.hits.is_empty() {
                break;
            }
        }
    }
    r
}

/// 自動でチェックを付けてよい番号（Select-AutoCode）：ゲームの中の作品名で検索したときだけ、整えた作品名が検索した言葉と同じものが
/// 全体で 1 つならその番号。ほかは空
pub fn select_auto_code(hits: &[Hit], term: &str, from_inner_title: bool) -> String {
    if !from_inner_title {
        return String::new();
    }
    let t = crate::title::normalize_title(term);
    if t.is_empty() {
        return String::new();
    }
    let mut same: Vec<&str> = Vec::new();
    for h in hits {
        // Select-Object -Unique（大文字小文字を区別する）
        if crate::title::normalize_title(&h.title) == t && !same.contains(&h.code.as_str()) {
            same.push(&h.code);
        }
    }
    if same.len() == 1 { same[0].to_string() } else { String::new() }
}

// ---------- 検索の結果の保存（dlsite-search-cache.json） ----------

/// 1 つの言葉の検索結果
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchEntry {
    pub ok: bool,
    pub at: String,
    pub hits: Vec<Hit>,
    pub v: i64,
}

/// 言葉 → 検索結果。PowerShell の @{} と同じく、言葉の大文字小文字は区別しない（元の言葉も覚える）
#[derive(Debug, Clone, Default)]
pub struct SearchCache {
    items: HashMap<String, (String, SearchEntry)>,
}

impl SearchCache {
    pub fn get(&self, term: &str) -> Option<&SearchEntry> {
        self.items.get(&ci_key(term)).map(|(_, e)| e)
    }
    /// $cache[$k] = 値（元の言葉は前のまま）
    pub fn set(&mut self, term: &str, e: SearchEntry) {
        match self.items.get_mut(&ci_key(term)) {
            Some(x) => x.1 = e,
            None => {
                self.items.insert(ci_key(term), (term.to_string(), e));
            }
        }
    }
    /// 覚えている数（テストで使う）
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

fn hit_of(v: &Value) -> Option<Hit> {
    if !crate::values::truthy(v) {
        return None;
    }
    let f = |n: &str| prop(v, n).map(crate::values::ps_string).unwrap_or_default();
    Some(Hit {
        code: f("Code"),
        title: f("Title"),
        floor: f("Floor"),
    })
}

/// 読む（Read-SearchCache）。読めなければ横に写しを残して空
pub fn read_search_cache(path: &Path) -> SearchCache {
    let mut c = SearchCache::default();
    if !path.exists() {
        return c;
    }
    let v = match crate::settings::read_json(path) {
        Ok(v) => v,
        Err(_) => {
            let _ = crate::fsx::save_broken_copy(path);
            return c;
        }
    };
    if let Some(o) = v.as_object() {
        for (k, e) in o {
            let num = |n: &str| {
                prop(e, n)
                    .and_then(|x| x.as_f64().or_else(|| crate::values::ps_string(x).parse().ok()))
                    .unwrap_or(0.0)
            };
            c.set(
                k,
                SearchEntry {
                    ok: prop(e, "Ok").is_some_and(crate::values::truthy),
                    at: prop(e, "At").map(crate::values::ps_string).unwrap_or_default(),
                    hits: prop(e, "Hits")
                        .map(crate::values::items)
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(hit_of)
                        .collect(),
                    v: num("V") as i64,
                },
            );
        }
    }
    c
}

/// 保存した検索結果では足りず、検索が要るか（Test-SearchNeeded）。失敗したもの・前のやり方（V が 2 未満）で 0 件だったものは検索する
pub fn search_needed(cache: &SearchCache, term: &str) -> bool {
    match cache.get(term) {
        None => true,
        Some(e) => !e.ok || (e.hits.is_empty() && e.v < 2),
    }
}

/// 書く（Save-SearchCache。言葉の並びは Sort-Object と同じ。途中で止まっても壊れないように差し替えで書く）
pub fn save_search_cache(path: &Path, cache: &SearchCache) -> std::io::Result<()> {
    let mut keys: Vec<&(String, SearchEntry)> = cache.items.values().collect();
    keys.sort_by(|a, b| crate::winsys::compare_culture_ignore_case(&a.0, &b.0));
    let mut o = Map::new();
    for (k, e) in keys {
        let hits: Vec<Value> = e
            .hits
            .iter()
            .map(|h| json!({ "Code": h.code, "Title": h.title, "Floor": h.floor }))
            .collect();
        o.insert(k.clone(), json!({ "Ok": e.ok, "At": e.at, "Hits": hits, "V": e.v }));
    }
    let text = serde_json::to_string_pretty(&Value::Object(o)).map_err(std::io::Error::other)?;
    crate::fsx::write_text_safely(path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{temp_dir, win};

    #[test]
    fn directory_names_like_dotnet() {
        assert_eq!(directory_name(&win(r"C:\a\b")), Some(win(r"C:\a")));
        assert_eq!(directory_name(&win(r"C:\a")), Some(win(r"C:\")));
        assert_eq!(directory_name(&win(r"C:\")), None);
        assert_eq!(directory_name(&win(r"C:\a\b\")), Some(win(r"C:\a\b")));
        assert_eq!(directory_name(&win(r"\\srv\share\a")), Some(win(r"\\srv\share")));
        assert_eq!(directory_name(&win(r"\\srv\share")), None);
        assert_eq!(ancestors(&win(r"C:\a\b\c")), vec![win(r"C:\a\b"), win(r"C:\a"), "C:".into()]);
        assert!(ancestors("").is_empty());
    }

    #[test]
    fn codes() {
        assert_eq!(work_code("[rj01000001] 架空"), "RJ01000001");
        assert_eq!(work_code("Steam 1234560 架空の空"), "Steam 1234560");
        assert_eq!(work_code("  FANZA D_123 x"), "FANZA d_123");
        assert_eq!(work_code("digiket itm0123 x"), "DiGiket ITM0123");
        assert_eq!(work_code("Steam1234"), "");
        assert_eq!(work_code("番号のない作品"), "");
    }

    fn cand(p: &std::path::Path) -> Candidate {
        let s = p.to_string_lossy().into_owned();
        Candidate {
            name: s.rsplit(SEP).next().unwrap().to_string(),
            path: s,
            code: None,
        }
    }

    #[test]
    fn units() {
        let d = temp_dir("identify-units");
        let g = d.join("ゲーム");
        let mk = |rel: &str| {
            let p = g.join(win(rel));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        };
        mk("作品A\\Game.exe");
        mk("作品B\\Game\\Game.exe"); // 外側をまとめる
        mk("サークル\\作品C\\Game.exe");
        mk("サークル\\作品D.zip");
        mk("作品A\\中.zip"); // ゲームの中のアーカイブ
        mk("包み.zip");
        let c: Vec<Candidate> = [
            "作品A",
            "作品B",
            "作品B\\Game",
            "サークル",
            "サークル\\作品C",
            "サークル\\作品D.zip",
            "作品A\\中.zip",
            "包み.zip",
        ]
        .iter()
        .map(|r| cand(&g.join(win(r))))
        .collect();
        let u = work_units(&c, &[g.to_string_lossy().into_owned()]);
        let names: Vec<(&str, bool)> = u.iter().map(|w| (w.name.as_str(), w.is_archive)).collect();
        assert_eq!(
            names,
            vec![
                ("作品A", false),
                ("作品B", false),
                ("作品C", false),
                ("作品D.zip", true),
                ("包み.zip", true)
            ]
        );
    }
}
