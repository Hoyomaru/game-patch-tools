// 重なった作品を片付ける処理（owned-dedupe.ps1 と、owned-identify.ps1 の Test-GameFolder）：ゲームの印・ゲームの本体の場所・
// 名前から番号と比べる名前を読む・組を作る・残すものを決める・セーブ探し（OwnedScan）・セーブを写す・ごみ箱が使えるか・
// 消し方・消した記録（Invoke-DedupeDelete）。画面の道順は tools.rs

use crate::fsx;
use crate::owned::{self, Links, leaf};
use crate::pathsep::SEP;
use crate::rename::{join, safe_file_name, strip_prefix_ci};
use crate::title::{ci_eq, ci_is_match};
use crate::winsys;
use chrono::{DateTime, Local};
use fancy_regex::Regex;
use platform::sys::MetadataAttrs;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::sync::LazyLock;
use std::time::SystemTime;

const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

// ---------- ゲームの印・本体の場所 ----------

/// 直下にゲームの印があるか：.exe ファイル、*_Data フォルダ、www フォルダ、data\System.json、Game.ini、package.json
pub fn is_game_folder(path: &str) -> bool {
    if path.is_empty() || !Path::new(path).is_dir() {
        return false;
    }
    if ["data\\System.json", "Game.ini", "package.json"]
        .iter()
        .any(|r| Path::new(&join(path, r)).is_file())
    {
        return true;
    }
    if Path::new(&join(path, "www")).is_dir() {
        return true;
    }
    winsys::has_match(path, "*.exe", false) || winsys::has_match(path, "*_Data", true)
}

/// セーブのフォルダの名前（save・saves・savedata・save_data・savefile・savefiles・save data）
static SAVE_DIR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(save|saves|savedata|save_data|savefile|savefiles|save data)$").unwrap());
/// どこにあってもセーブとみなすファイル
static SAVE_FILE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\.(rpgsave|rmmzsave|sav)$)|(^save\d*\.(rvdata2|rvdata|rxdata)$)|(^save\d+\.lsd$)").unwrap());

pub fn is_save_dir_name(name: &str) -> bool {
    ci_is_match(&SAVE_DIR_RE, name)
}

/// 直下のフォルダ（つなぎは除く）のパス。読めなければ空
fn sub_dirs(dir: &str) -> Vec<(String, String)> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .filter_map(|e| {
            let a = e.metadata().ok()?.file_attributes();
            (a & FILE_ATTRIBUTE_DIRECTORY != 0).then(|| {
                let name = e.file_name().to_string_lossy().into_owned();
                (join(dir, &name), name)
            })
        })
        .collect()
}

/// ゲームの本体の場所：path から 3 階層下までで、いちばん浅いところにある「印のあるフォルダ」。なければ path
pub fn game_root(path: &str) -> String {
    let mut level = vec![path.to_string()];
    for _depth in 0..=3 {
        if level.is_empty() {
            break;
        }
        if let Some(p) = level.iter().find(|p| is_game_folder(p)) {
            return p.clone();
        }
        let mut next: Vec<String> = Vec::new();
        for p in &level {
            for (d, name) in sub_dirs(p) {
                let reparse = fs::symlink_metadata(&d).map(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0);
                if reparse.unwrap_or(true) || is_save_dir_name(&name) {
                    continue;
                }
                next.push(d);
                if next.len() >= 200 {
                    break;
                }
            }
        }
        level = next;
    }
    path.to_string()
}

// ---------- セーブ探し（OwnedScan） ----------

pub const MAX_SAVE_FILES: usize = 20000;
/// 1 つの作品で、これを超えるセーブは自動で扱わない（セーブ以外が混ざっている恐れがあるため）
pub const SAVE_MAX_BYTES: u64 = 1 << 30;

#[derive(Debug, Clone)]
pub struct SaveFile {
    /// 作品のフォルダからの相対パス
    pub rel: String,
    pub modified: Option<SystemTime>,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub size: u64,
    pub saves: Vec<SaveFile>,
    pub save_bytes: u64,
    pub too_many: bool,
}

/// 大きさを数えるついでに、セーブらしいファイルを集める。つなぎの先は見ない。アーカイブ（ファイル）は大きさだけ
pub fn scan_of(path: &str) -> Scan {
    let mut r = Scan::default();
    let p = Path::new(path);
    if p.is_file() {
        r.size = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        return r;
    }
    if !p.is_dir() {
        return r;
    }
    // (場所, 中の相対パス, セーブのフォルダの中か)
    let mut stack: Vec<(String, String, bool)> = vec![(path.to_string(), String::new(), false)];
    while let Some((dir, rel, in_save)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        let mut dirs = Vec::new();
        for e in rd {
            let Ok(e) = e else { break };
            let Ok(m) = e.metadata() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            let child_rel = if rel.is_empty() { name.clone() } else { format!("{rel}\\{name}") };
            let a = m.file_attributes();
            if a & FILE_ATTRIBUTE_DIRECTORY != 0 {
                if a & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
                    dirs.push((join(&dir, &name), child_rel, in_save || is_save_dir_name(&name)));
                }
                continue;
            }
            let len = m.len();
            r.size += len;
            if !in_save && !ci_is_match(&SAVE_FILE_RE, &name) {
                continue;
            }
            if r.saves.len() >= MAX_SAVE_FILES {
                r.too_many = true;
                continue;
            }
            r.saves.push(SaveFile {
                rel: child_rel,
                modified: m.modified().ok(),
            });
            r.save_bytes += len;
        }
        stack.extend(dirs);
    }
    r
}

/// セーブの情報（ConvertTo-SaveInfo）
#[derive(Debug, Clone)]
pub struct SaveInfo {
    pub files: Vec<String>,
    pub count: usize,
    pub bytes: u64,
    /// いちばん新しい書き込み（読めなければ None＝.NET の DateTime.MinValue）
    pub latest: Option<SystemTime>,
    pub too_big: bool,
}

impl SaveInfo {
    /// latest を .NET の ToString('s')（ローカル時刻）の形で
    pub fn latest_text(&self) -> String {
        match self.latest {
            Some(t) => DateTime::<Local>::from(t).format("%Y-%m-%dT%H:%M:%S").to_string(),
            None => "0001-01-01T00:00:00".into(),
        }
    }
}

/// セーブがなければ None
pub fn save_info(scan: &Scan) -> Option<SaveInfo> {
    if scan.saves.is_empty() {
        return None;
    }
    Some(SaveInfo {
        files: scan.saves.iter().map(|f| f.rel.clone()).collect(),
        count: scan.saves.len(),
        bytes: scan.save_bytes,
        latest: scan.saves.iter().filter_map(|f| f.modified).max(),
        too_big: scan.too_many || scan.save_bytes > SAVE_MAX_BYTES,
    })
}

/// 作品のセーブ（アーカイブは見ない）
pub fn saves_of(path: &str) -> Option<SaveInfo> {
    save_info(&scan_of(path))
}

// ---------- セーブを写す ----------

/// src_root の中の rels を dest_root へ写す（行き先の相対パスは dest_rels、なければ同じ相対パス）。あるものは上書きしない（飛ばす）。
/// 写したあとで大きさを確かめる。戻り値 (写した数, 飛ばした数)。写せなければ Err
pub fn copy_save_files(src_root: &str, rels: &[String], dest_root: &str, dest_rels: Option<&[String]>) -> Result<(usize, usize), String> {
    let (mut copied, mut skipped) = (0, 0);
    let err = |e: std::io::Error| fsx::error_text(&e);
    for (i, rel) in rels.iter().enumerate() {
        let src = join(src_root, rel);
        let dst_rel = dest_rels.filter(|d| !d.is_empty()).and_then(|d| d.get(i)).unwrap_or(rel);
        let dst = join(dest_root, dst_rel);
        let dp = Path::new(&dst);
        if dp.exists() {
            skipped += 1;
            continue;
        }
        if let Some(parent) = dp.parent() {
            fs::create_dir_all(parent).map_err(err)?;
        }
        fs::copy(&src, dp).map_err(err)?;
        let sm = fs::metadata(&src).map_err(err)?;
        if let Ok(t) = sm.modified() {
            fs::File::options()
                .write(true)
                .open(dp)
                .and_then(|f| f.set_modified(t))
                .map_err(err)?;
        }
        if fs::metadata(dp).map_err(err)?.len() != sm.len() {
            return Err(format!("写したファイルの大きさが合いません：{rel}"));
        }
        copied += 1;
    }
    Ok((copied, skipped))
}

/// 消すものの中のセーブ（作品のフォルダからの相対パス）を、残すもののゲームの本体の位置にそろえた相対パスにする。
/// ゲームの本体の外にあるセーブは、作品のフォルダからの相対パスのまま
pub fn save_target_rels(src_path: &str, rels: &[String], kept_path: &str) -> Vec<String> {
    let inner = |path: &str| {
        let root = game_root(path);
        if root.len() > path.len() {
            format!("{}{SEP}", &root[path.trim_end_matches(SEP).len() + 1..])
        } else {
            String::new()
        }
    };
    let prefix = inner(src_path);
    let kept_prefix = inner(kept_path);
    rels.iter()
        .map(|rel| {
            if prefix.is_empty() {
                format!("{kept_prefix}{rel}")
            } else if let Some(rest) = strip_prefix_ci(rel, &prefix) {
                format!("{kept_prefix}{rest}")
            } else {
                rel.clone()
            }
        })
        .collect()
}

// ---------- ごみ箱・消す ----------

/// ごみ箱に送れる場所か。UNC と、固定ドライブでないもの（USB メモリ・ネットワークのドライブなど）は false
pub fn recycle_available(path: &str) -> bool {
    let b = path.as_bytes();
    if path.is_empty() || path.starts_with('\\') || b.len() < 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
        return false;
    }
    winsys::drive_is_fixed(&format!("{}:\\", b[0] as char))
}

/// 消し方（パス, アーカイブか, ごみ箱へ送るか）
pub type Remover = dyn Fn(&str, bool, bool) -> Result<(), String> + Send + Sync;

/// Remove-Item -Recurse -Force（読み取り専用のファイルも消す。つなぎの先には入らない）
pub fn force_remove(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    let m = fs::symlink_metadata(p).map_err(|e| fsx::error_text(&e))?;
    let dir = m.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0;
    let remove = || {
        if dir && !m.is_symlink() {
            fs::remove_dir_all(p)
        } else if dir {
            fs::remove_dir(p)
        } else {
            fs::remove_file(p)
        }
    };
    match remove() {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            clear_readonly(p);
            remove().map_err(|e| fsx::error_text(&e))
        }
        Err(e) => Err(fsx::error_text(&e)),
    }
}

fn clear_readonly(p: &Path) {
    let Ok(m) = fs::symlink_metadata(p) else { return };
    let mut perm = m.permissions();
    if perm.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        let _ = fs::set_permissions(p, perm);
    }
    if m.is_dir()
        && !m.is_symlink()
        && let Ok(rd) = fs::read_dir(p)
    {
        for e in rd.flatten() {
            clear_readonly(&e.path());
        }
    }
}

/// 既定の消し方：ごみ箱に送れるならごみ箱、そうでなければそのまま消す
pub fn default_remove(path: &str, _is_archive: bool, recycle: bool) -> Result<(), String> {
    if recycle {
        winsys::recycle(path)?;
        if Path::new(path).exists() {
            return Err("ごみ箱へ送れませんでした".into());
        }
        Ok(())
    } else {
        force_remove(path)
    }
}

/// ごみ箱を使わない消し方（テスト用の -NoRecycle）
pub fn no_recycle_remove(path: &str, _is_archive: bool, _recycle: bool) -> Result<(), String> {
    force_remove(path)
}

// ---------- 消す（Invoke-DedupeDelete） ----------

/// 片付けの一覧の 1 行（New-DedupeItem）
#[derive(Debug, Clone)]
pub struct DedupeItem {
    pub path: String,
    /// フォルダの名前（アーカイブは拡張子を除く）
    pub name: String,
    pub is_archive: bool,
    /// 名前の番号（Get-WorkCode）
    pub code: String,
    /// 名前で比べる形（Get-WorkNameKey）
    pub name_key: String,
    /// 名前の版（Get-FolderVersion）
    pub version: String,
    /// 更新日時（読めなければ None＝.NET の DateTime.MinValue）
    pub modified: Option<SystemTime>,
    /// 大きさ（わからなければ -1）
    pub size: i64,
    pub can_recycle: bool,
    pub keep: bool,
    pub delete: bool,
    pub saves: Option<SaveInfo>,
}

impl DedupeItem {
    pub fn new(path: &str, is_archive: bool) -> DedupeItem {
        let leaf = leaf(path);
        let name = if is_archive {
            crate::identify::name_without_ext(leaf)
        } else {
            leaf
        }
        .to_string();
        DedupeItem {
            path: path.to_string(),
            code: crate::identify::work_code(&name),
            name_key: work_name_key(&name),
            version: crate::updates::folder_version(&name),
            modified: fs::symlink_metadata(path).and_then(|m| m.modified()).ok(),
            name,
            is_archive,
            size: -1,
            can_recycle: recycle_available(path),
            keep: false,
            delete: false,
            saves: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DedupeGroup {
    pub key: String,
    /// 'code'（番号の組）か 'name'（名前の組）
    pub how: String,
    pub items: Vec<DedupeItem>,
}

// ---------- 名前から番号と比べる名前を読む ----------

/// 名前で組にするときの、整えた名前の短さの基準（英数字だけの名前は少し長くないと組にしない）
const NAME_KEY_MIN_LEN: usize = 4;
const NAME_KEY_MIN_LEN_ASCII: usize = 6;

static CODE_CI_RE: LazyLock<Regex> = LazyLock::new(|| crate::title::ci_regex(crate::patterns::CODE));
static STORE_HEAD_RE: LazyLock<Regex> =
    LazyLock::new(|| crate::title::ci_regex(r"^\s*(?:steam\s+\d+|fanza\s+[a-z0-9_]+|booth\s+\d+|getchu\s+\d+|digiket\s+itm\d+)(?=\s|$)"));
static PATCH_NAME_RE: LazyLock<Regex> = LazyLock::new(|| crate::title::ci_regex(crate::patterns::PATCH_NAME));
static SPLIT_ARCHIVE_RE: LazyLock<Regex> = LazyLock::new(|| crate::title::ci_regex(crate::patterns::SPLIT_ARCHIVE));
static WORK_EDITION_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(crate::patterns::WORK_EDITION).unwrap());
static TRIAL_RE: LazyLock<Regex> = LazyLock::new(|| crate::title::ci_regex(crate::patterns::TRIAL));

/// 名前で比べるための形（Get-WorkNameKey）。頭の番号（RJ番号・Steam・FANZA・BOOTH・Getchu・DiGiket）を外してから Normalize-Title。
/// 短すぎるものは空
pub fn work_name_key(name: &str) -> String {
    let s = crate::title::ci_replace(&CODE_CI_RE, name, " ");
    let s = crate::title::ci_replace(&STORE_HEAD_RE, &s, " ");
    let k = crate::title::normalize_title(&s);
    let min = if k.is_ascii() { NAME_KEY_MIN_LEN_ASCII } else { NAME_KEY_MIN_LEN };
    if crate::identify::net_len(&k) < min { String::new() } else { k }
}

/// ゲーム本体ではないもの（パッチ・翻訳・特典・アップデート・サントラなど）か
pub fn is_patch_name(name: &str) -> bool {
    ci_is_match(&PATCH_NAME_RE, name)
}

/// 版の種類の印（見つかった語を小文字・重なりなし・並べ替えて「,」でつないだもの。Get-WorkEdition）。なければ空
pub fn work_edition(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    let s = crate::title::lower_invariant(&crate::title::nfkc_dotnet(name));
    let mut words: Vec<String> = WORK_EDITION_RE
        .find_iter(&s)
        .filter_map(|m| m.ok())
        .map(|m| m.as_str().to_string())
        .collect();
    // Sort-Object -Unique（国の設定の並び。大文字小文字を区別しない）
    words.sort_by(|a, b| winsys::compare_culture_ignore_case(a, b));
    words.dedup_by(|a, b| winsys::compare_culture_ignore_case(a, b).is_eq());
    words.join(",")
}

/// 体験版（trial・demo を含む）なら真（Test-TrialName）
pub fn is_trial_name(name: &str) -> bool {
    !name.is_empty() && ci_is_match(&TRIAL_RE, &crate::title::lower_invariant(&crate::title::nfkc_dotnet(name)))
}

// ---------- 組を作る ----------

/// 同じ作品の組（2 つ以上のもの。Get-DuplicateGroups）
///   ・パッチ・翻訳・分割アーカイブは除く
///   ・番号の同じものを 1 組に。番号のないものは、名前が同じ番号の組がちょうど 1 つならそこへ入れる
///     （2 つ以上の違う番号の組に当たるものは、どちらの作品か決められないので、どこにも入れない）
///   ・残った番号のないものは、名前ごとに組にする
pub fn duplicate_groups(items: Vec<DedupeItem>) -> Vec<DedupeGroup> {
    use crate::title::ci_key;
    let all: Vec<DedupeItem> = items
        .into_iter()
        .filter(|it| !is_patch_name(&it.name) && !(it.is_archive && ci_is_match(&SPLIT_ARCHIVE_RE, &it.name)))
        .collect();
    // 番号 → 組（[ordered]@{} と同じく、鍵の大文字小文字は区別しない・入れた順）
    let mut by_code: Vec<(String, Vec<DedupeItem>)> = Vec::new();
    let mut code_index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut rest: Vec<DedupeItem> = Vec::new();
    for it in all {
        if it.code.is_empty() {
            rest.push(it);
            continue;
        }
        let k = ci_key(&it.code);
        match code_index.get(&k) {
            Some(&i) => by_code[i].1.push(it),
            None => {
                code_index.insert(k, by_code.len());
                by_code.push((it.code.clone(), vec![it]));
            }
        }
    }
    // 名前 → それを持つ番号
    let mut codes_by_key: std::collections::HashMap<String, Vec<usize>> = std::collections::HashMap::new();
    for (i, (_, list)) in by_code.iter().enumerate() {
        for it in list.iter().filter(|it| !it.name_key.is_empty()) {
            let e = codes_by_key.entry(ci_key(&it.name_key)).or_default();
            if !e.contains(&i) {
                e.push(i);
            }
        }
    }
    let mut by_name: Vec<(String, Vec<DedupeItem>)> = Vec::new();
    let mut name_index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for it in rest {
        if it.name_key.is_empty() {
            continue;
        }
        let k = ci_key(&it.name_key);
        if let Some(hit) = codes_by_key.get(&k) {
            if hit.len() == 1 {
                by_code[hit[0]].1.push(it);
            }
            continue;
        }
        match name_index.get(&k) {
            Some(&i) => by_name[i].1.push(it),
            None => {
                name_index.insert(k, by_name.len());
                by_name.push((it.name_key.clone(), vec![it]));
            }
        }
    }
    let mut out = Vec::new();
    for (key, items) in by_code.into_iter().filter(|g| g.1.len() >= 2) {
        out.push(DedupeGroup {
            key,
            how: "code".into(),
            items,
        });
    }
    for (key, items) in by_name.into_iter().filter(|g| g.1.len() >= 2) {
        out.push(DedupeGroup {
            key,
            how: "name".into(),
            items,
        });
    }
    out
}

// ---------- 残すものを決める ----------

/// 版を比べるための形（ConvertTo-WorkVersion）
#[derive(Debug, Clone, PartialEq)]
enum WorkVersion {
    Date(chrono::NaiveDate),
    Num(Vec<i64>, String),
}

static VERSION_SPLIT_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"[._\-]").unwrap());

/// 日付版とみなすのは「4 桁の年.月.日」か「2 桁の年.2 桁の月.2 桁の日」で、本当にある日付のときだけ。読めなければ None
fn work_version(v: &str) -> Option<WorkVersion> {
    if v.is_empty() {
        return None;
    }
    let parts: Vec<&str> = VERSION_SPLIT_RE.split(v).collect();
    let len = |s: &str| crate::identify::net_len(s);
    if parts.len() == 3
        && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && (len(parts[0]) == 4 || (len(parts[0]) == 2 && len(parts[1]) == 2 && len(parts[2]) == 2))
    {
        let mut y: i32 = parts[0].parse().ok()?;
        if len(parts[0]) == 2 {
            y += 2000;
        }
        let (m, d): (u32, u32) = (parts[1].parse().ok()?, parts[2].parse().ok()?);
        if let Some(date) = chrono::NaiveDate::from_ymd_opt(y, m, d).filter(|_| y >= 1) {
            return Some(WorkVersion::Date(date));
        }
    }
    let mut nums = Vec::new();
    let mut tail = String::new();
    for (i, p) in parts.iter().enumerate() {
        let digits = p.bytes().take_while(|b| b.is_ascii_digit()).count();
        let (n, t) = p.split_at(digits);
        if n.is_empty() || !t.bytes().all(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        nums.push(n.parse::<i64>().ok()?);
        if !t.is_empty() {
            if i != parts.len() - 1 {
                return None;
            }
            tail = t.to_ascii_lowercase();
        }
    }
    Some(WorkVersion::Num(nums, tail))
}

/// 1（a が新しい）/ -1 / 0（同じ）/ None（比べられない：空・読めない・日付版と番号）（Compare-WorkVersion）
pub fn compare_work_version(a: &str, b: &str) -> Option<i32> {
    use std::cmp::Ordering;
    let sign = |o: Ordering| match o {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    };
    match (work_version(a)?, work_version(b)?) {
        (WorkVersion::Date(x), WorkVersion::Date(y)) => Some(sign(x.cmp(&y))),
        (WorkVersion::Num(xa, ta), WorkVersion::Num(xb, tb)) => {
            for i in 0..xa.len().max(xb.len()) {
                let (x, y) = (xa.get(i).copied().unwrap_or(0), xb.get(i).copied().unwrap_or(0));
                if x != y {
                    return Some(if x > y { 1 } else { -1 });
                }
            }
            // [string]::CompareOrdinal（UTF-16 の単位で比べる。tail は ASCII）
            Some(sign(ta.cmp(&tb)))
        }
        _ => None,
    }
}

/// 残すものに比べて、it が「古いか同じ版」だと確かに言えるなら真（Test-NotNewerThan）。どちらも版がなければ同じとみなす
fn not_newer_than(it: &DedupeItem, keep: &DedupeItem) -> bool {
    if it.version.is_empty() && keep.version.is_empty() {
        return true;
    }
    compare_work_version(&keep.version, &it.version).is_some_and(|c| c >= 0)
}

/// 組の中で 1 つを残すものに決め、最初の「消す」を付ける（Set-DefaultKeep）。
/// 残すもの：体験版より製品版 → 版が新しい（その中の版が互いに比べられるときだけ）→ フォルダ → 更新日時が新しい。
/// 最初から「消す」を付けるのは、番号の組で、残すものと番号・整えた名前・版の種類が同じで、版が古いか同じ（比べられること）のものだけ
pub fn set_default_keep(group: &mut DedupeGroup) {
    let items = &group.items;
    if items.is_empty() {
        return;
    }
    let mut cands: Vec<usize> = (0..items.len()).filter(|&i| !is_trial_name(&items[i].name)).collect();
    if cands.is_empty() {
        cands = (0..items.len()).collect();
    }
    let comparable = cands.iter().enumerate().all(|(n, &i)| {
        cands[n + 1..]
            .iter()
            .all(|&j| compare_work_version(&items[i].version, &items[j].version).is_some())
    });
    if comparable && cands.len() > 1 {
        let mut best = cands[0];
        for &i in &cands {
            if compare_work_version(&items[i].version, &items[best].version).is_some_and(|c| c > 0) {
                best = i;
            }
        }
        cands.retain(|&i| compare_work_version(&items[i].version, &items[best].version) == Some(0));
    }
    let folders: Vec<usize> = cands.iter().copied().filter(|&i| !items[i].is_archive).collect();
    if !folders.is_empty() {
        cands = folders;
    }
    let mut keep = cands[0];
    for &i in &cands {
        if items[i].modified > items[keep].modified {
            keep = i;
        }
    }
    let k = items[keep].clone();
    let how_code = group.how == "code";
    for (i, it) in group.items.iter_mut().enumerate() {
        it.keep = i == keep;
        it.delete = !it.keep
            && how_code
            && !it.code.is_empty()
            && ci_eq(&it.code, &k.code)
            && ci_eq(&it.name_key, &k.name_key)
            && work_edition(&it.name) == work_edition(&k.name)
            && not_newer_than(it, &k);
    }
}

/// 組の各行の大きさとセーブを埋める（Set-DedupeScans。4 本で同時に数える）
pub fn set_dedupe_scans(groups: &mut [DedupeGroup]) {
    let paths: Vec<String> = groups.iter().flat_map(|g| g.items.iter().map(|i| i.path.clone())).collect();
    if paths.is_empty() {
        return;
    }
    let scans = crate::identify::parallel_map(&paths, 4, |p| {
        let s = scan_of(p);
        (s.size as i64, save_info(&s))
    });
    let mut it = scans.into_iter();
    for g in groups.iter_mut() {
        for item in g.items.iter_mut() {
            if let Some((size, saves)) = it.next() {
                item.size = size;
                item.saves = saves;
            }
        }
    }
}

/// ゲームフォルダより下で、つなぎ（ジャンクション・シンボリックリンク）を通った先にある作品を除く（Remove-LinkedUnits）。
/// 同じ作品が 2 つの道すじで見えると「重なり」になり、片方を消すともう片方も消えてしまうため
pub fn remove_linked_units(units: Vec<crate::identify::WorkUnit>, game_dirs: &[String]) -> Vec<crate::identify::WorkUnit> {
    let roots: Vec<&str> = game_dirs
        .iter()
        .filter(|d| !d.is_empty())
        .map(|d| d.trim_end_matches(SEP))
        .collect();
    units
        .into_iter()
        .filter(|u| {
            let p = u.path.trim_end_matches(SEP);
            // いちばん長い（深い）ゲームフォルダ
            let Some(root) = roots
                .iter()
                .filter(|r| strip_prefix_ci(p, &format!("{r}\\")).is_some())
                .max_by_key(|r| crate::identify::net_len(r))
            else {
                return true;
            };
            let root_len = crate::identify::net_len(root);
            let mut cur = Some(p.to_string());
            while let Some(c) = cur.filter(|c| !c.is_empty() && crate::identify::net_len(c) > root_len) {
                if fs::symlink_metadata(&c).is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0) {
                    return false;
                }
                cur = crate::identify::directory_name(&c);
            }
            true
        })
        .collect()
}

#[derive(Debug, Default)]
pub struct DeleteResult {
    /// 記録ファイル（消すものがなければ空）
    pub log: String,
    pub done: usize,
    pub freed: i64,
    /// 消せなかったもの（名前, 理由）
    pub failed: Vec<(String, String)>,
    pub saves_backed_up: usize,
    pub saves_copied: usize,
    pub save_backup_dir: String,
    pub save_notes: Vec<String>,
}

/// owned-links.json：消したところ（とその下）を指す same は残したほうへ付け替え、diff からは取り除く（大文字小文字は区別しない）
pub fn update_links_after_delete(links: &mut Links, deleted: &str, kept: &str) {
    let del = deleted.trim_end_matches(SEP);
    let under_dir = format!("{del}\\");
    let under = |p: &str| ci_eq(p, del) || strip_prefix_ci(p, &under_dir).is_some();
    for (_, v) in links.same.iter_mut() {
        if under(v) {
            *v = kept.to_string();
        }
    }
    for (_, list) in links.diff.iter_mut() {
        list.retain(|p| !under(p));
    }
}

/// 退避先の名前の後ろの「 (2)」など
static NUMBERED_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r" \(\d+\)$").unwrap());

fn write_dedupe_log(path: &Path, entries: &[Value]) -> std::io::Result<()> {
    // 1 件消すたびに書き直すので、途中で止まっても記録が壊れないように差し替えで書く
    let text = serde_json::to_string_pretty(&json!({ "entries": entries })).map_err(std::io::Error::other)?;
    fsx::write_text_safely(path, &text)
}

#[derive(Clone)]
struct Todo<'a> {
    item: &'a DedupeItem,
    kept: String,
    group_key: String,
    saves: Option<SaveInfo>,
    copy_from: bool,
}

/// delete のものを消す。組ごとに、残すもの（delete でないもの）が今もあるか確かめ、なければその組は消さない。
/// 消す前に記録ファイル（log_dir\dedupe-日時.json）に全件を書き、1 件ごとに done を書き足す。
/// owned-links.json があれば、先に同じ名前の .links.json に写し、消せたものだけ直す。
/// セーブ（消すときにもう一度数える）：
///   ・セーブのあるものは、消す前に save_backup_dir\<日時>\<組の名前>\<消すものの名前>\ へ写す（退避）。退避できなければ消さない。
///     save_backup_dir がないときや、セーブが 1 GB を超えるときも消さない
///   ・save_mode が "copy" なら、組の中でセーブを最後に書いたのが一番新しいものから、残すほうへ写す（ゲームの本体の位置をそろえる）。
///     残すほうがアーカイブのとき・残すほうにもうセーブがあるときは写さない
pub fn dedupe_delete(
    groups: &[DedupeGroup],
    log_dir: &Path,
    links_path: Option<&Path>,
    remover: &Remover,
    save_mode: &str,
    save_backup_dir: Option<&Path>,
) -> std::io::Result<DeleteResult> {
    let mut out = DeleteResult::default();
    let stamp = Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
    let save_run = save_backup_dir.map(|d| d.join(&stamp).to_string_lossy().into_owned());
    let mut todo: Vec<Todo> = Vec::new();
    for g in groups {
        let keep: Vec<&DedupeItem> = g.items.iter().filter(|i| !i.delete).collect();
        let dels: Vec<&DedupeItem> = g.items.iter().filter(|i| i.delete).collect();
        if dels.is_empty() {
            continue;
        }
        if keep.is_empty() || !Path::new(&keep[0].path).exists() {
            out.failed
                .push((g.key.clone(), "残すものが見つからないので、この組は消しませんでした".into()));
            continue;
        }
        let keep_id = winsys::file_identity(&keep[0].path);
        let mut mine: Vec<Todo> = Vec::new();
        for d in dels {
            let name = leaf(&d.path).to_string();
            let del_id = winsys::file_identity(&d.path);
            if !keep_id.is_empty() && del_id == keep_id {
                out.failed
                    .push((name, "残すものと同じ場所を別の道すじで見ているので、消しませんでした".into()));
                continue;
            }
            if (keep_id.is_empty() || del_id.is_empty()) && !d.can_recycle {
                out.failed.push((
                    name,
                    "残すものと同じ場所かどうか確かめられず、ごみ箱も使えない場所なので、消しませんでした".into(),
                ));
                continue;
            }
            let saves = if d.is_archive { None } else { saves_of(&d.path) };
            if saves.as_ref().is_some_and(|s| s.too_big) {
                out.failed.push((
                    name,
                    "セーブらしいものが 1 GB を超える（か多すぎる）ので、消しませんでした。中を確かめてから手で消してください".into(),
                ));
                continue;
            }
            if saves.is_some() && save_run.is_none() {
                out.failed.push((name, "セーブを退避する場所がないので、消しませんでした".into()));
                continue;
            }
            mine.push(Todo {
                item: d,
                kept: keep[0].path.clone(),
                group_key: g.key.clone(),
                saves,
                copy_from: false,
            });
        }
        // 残すほうへ写すのは、セーブを最後に書いたのが一番新しいもの 1 つだけ
        if save_mode.eq_ignore_ascii_case("copy") && mine.iter().any(|t| t.saves.is_some()) {
            if keep[0].is_archive {
                out.save_notes.push(format!(
                    "「{}」は残すほうがアーカイブなので、セーブは写さずに退避だけしました。",
                    g.key
                ));
            } else if saves_of(&keep[0].path).is_some() {
                out.save_notes.push(format!(
                    "「{}」は残すほうにもセーブがあるので、写さずに退避だけしました（混ぜると、片方のセーブが見えなくなることがあるため）。",
                    g.key
                ));
            } else {
                let mut src: Option<usize> = None;
                for (i, t) in mine.iter().enumerate() {
                    let Some(s) = &t.saves else { continue };
                    if src.is_none_or(|j| s.latest > mine[j].saves.as_ref().and_then(|x| x.latest)) {
                        src = Some(i);
                    }
                }
                if let Some(i) = src {
                    mine[i].copy_from = true;
                }
            }
        }
        todo.extend(mine);
    }
    if todo.is_empty() {
        return Ok(out);
    }
    // 入れ子になったものがあっても困らないよう、深い方から消す
    crate::values::ps_sort(&mut todo, &|a, b| {
        b.item.path.split(SEP).count().cmp(&a.item.path.split(SEP).count())
    });
    fs::create_dir_all(log_dir)?;
    let log = log_dir.join(format!("dedupe-{stamp}.json"));
    if let Some(lp) = links_path.filter(|p| p.exists()) {
        fs::copy(lp, log.with_extension("links.json"))?;
    }
    let mut entries: Vec<Value> = todo
        .iter()
        .map(|t| {
            json!({ "path": t.item.path, "size": t.item.size, "recycle": t.item.can_recycle, "kept": t.kept,
                    "done": false, "saveBackup": "", "savesCopied": 0 })
        })
        .collect();
    write_dedupe_log(&log, &entries)?;
    let mut moved: Vec<(String, String)> = Vec::new();
    for (i, t) in todo.iter().enumerate() {
        let it = t.item;
        let r = (|| -> Result<(), String> {
            if let (Some(saves), Some(run)) = (&t.saves, &save_run) {
                let mut dest = join(&join(run, &safe_file_name(&t.group_key)), leaf(&it.path));
                let mut n = 2;
                while Path::new(&dest).exists() {
                    dest = format!("{} ({n})", NUMBERED_RE.replace(&dest, ""));
                    n += 1;
                }
                copy_save_files(&it.path, &saves.files, &dest, None)
                    .map_err(|e| format!("セーブを退避できなかったので、消しませんでした（{e}）"))?;
                entries[i]["saveBackup"] = json!(dest);
                out.saves_backed_up += 1;
                if t.copy_from {
                    let rels = save_target_rels(&it.path, &saves.files, &t.kept);
                    match copy_save_files(&it.path, &saves.files, &t.kept, Some(&rels)) {
                        Ok((c, skipped)) => {
                            entries[i]["savesCopied"] = json!(c);
                            out.saves_copied += c;
                            if skipped > 0 {
                                out.save_notes.push(format!(
                                    "「{}」のセーブのうち {skipped} 個は、残すほうに同じ名前のものがあったので写していません（退避先にあります）。",
                                    t.group_key
                                ));
                            }
                        }
                        Err(e) => out.save_notes.push(format!(
                            "「{}」のセーブを残すほうへ写せませんでした（{e}）。退避先にあります。",
                            t.group_key
                        )),
                    }
                }
                write_dedupe_log(&log, &entries).map_err(|e| fsx::error_text(&e))?;
            }
            remover(&it.path, it.is_archive, it.can_recycle)?;
            entries[i]["done"] = json!(true);
            out.done += 1;
            if it.size > 0 {
                out.freed += it.size;
            }
            moved.push((it.path.clone(), t.kept.clone()));
            write_dedupe_log(&log, &entries).map_err(|e| fsx::error_text(&e))?;
            Ok(())
        })();
        if let Err(e) = r {
            out.failed.push((leaf(&it.path).to_string(), e));
        }
    }
    // 消している間に画面で覚えた対応を消さないよう、保存の直前に読み直して、消した分だけ直す
    if out.done > 0
        && let Some(lp) = links_path
    {
        owned::update_links(lp, |l| {
            for (d, k) in &moved {
                update_links_after_delete(l, d, k);
            }
        })?;
    }
    out.log = log.to_string_lossy().into_owned();
    if out.saves_backed_up > 0 {
        out.save_backup_dir = save_run.unwrap_or_default();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    fn put(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "パスの区切りが \\ の Windows の形で作っている")]
    fn game_folder_and_root() {
        let d = temp_dir("dedupe-game");
        put(&d, "a\\Game.exe", "x");
        put(&d, "b\\inner\\www\\index.html", "x");
        put(&d, "c\\readme.txt", "x");
        put(&d, "e\\Foo_Data\\x.bin", "x");
        put(&d, "f\\save\\www\\x", "x");
        let s = |p: &str| d.join(p).to_string_lossy().into_owned();
        assert!(is_game_folder(&s("a")));
        assert!(!is_game_folder(&s("b")));
        assert!(is_game_folder(&s("b\\inner")));
        assert!(!is_game_folder(&s("c")));
        assert!(is_game_folder(&s("e")));
        assert!(!is_game_folder(&s("nai")));
        assert_eq!(game_root(&s("b")), s("b\\inner"));
        assert_eq!(game_root(&s("c")), s("c"));
        // セーブのフォルダの中は本体として見ない
        assert_eq!(game_root(&s("f")), s("f"));
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "パスの区切りが \\ の Windows の形で作っている")]
    fn scan_and_saves() {
        let d = temp_dir("dedupe-scan");
        put(&d, "w\\Game.exe", "12345");
        put(&d, "w\\www\\save\\file1.rpgsave", "ab");
        put(&d, "w\\www\\save\\config.json", "abc");
        put(&d, "w\\Save01.rvdata2", "a");
        put(&d, "w\\x.SAV", "a");
        put(&d, "w\\notes.txt", "a");
        let w = d.join("w").to_string_lossy().into_owned();
        let sc = scan_of(&w);
        assert_eq!(sc.size, 5 + 2 + 3 + 1 + 1 + 1);
        let mut rels: Vec<&str> = sc.saves.iter().map(|f| f.rel.as_str()).collect();
        rels.sort();
        assert_eq!(
            rels,
            ["Save01.rvdata2", "www\\save\\config.json", "www\\save\\file1.rpgsave", "x.SAV"]
        );
        let info = save_info(&sc).unwrap();
        assert_eq!(info.count, 4);
        assert_eq!(info.bytes, 7);
        assert!(!info.too_big);
        assert!(info.latest.is_some());
        assert!(saves_of(&d.join("w\\Game.exe").to_string_lossy()).is_none());
        assert!(save_info(&Scan::default()).is_none());
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "パスの区切りが \\ の Windows の形で作っている")]
    fn copy_and_target_rels() {
        let d = temp_dir("dedupe-copy");
        put(&d, "old\\Game\\Game.exe", "o");
        put(&d, "old\\Game\\www\\save\\file1.rpgsave", "save!");
        put(&d, "old\\outside.sav", "s");
        put(&d, "new\\Game.exe", "n");
        let s = |p: &str| d.join(p).to_string_lossy().into_owned();
        let rels = vec!["Game\\www\\save\\file1.rpgsave".to_string(), "outside.sav".to_string()];
        let target = save_target_rels(&s("old"), &rels, &s("new"));
        assert_eq!(target, ["www\\save\\file1.rpgsave", "outside.sav"]);
        assert_eq!(copy_save_files(&s("old"), &rels, &s("new"), Some(&target)), Ok((2, 0)));
        assert_eq!(fs::read_to_string(d.join("new\\www\\save\\file1.rpgsave")).unwrap(), "save!");
        // もうあるものは飛ばす
        assert_eq!(copy_save_files(&s("old"), &rels, &s("new"), Some(&target)), Ok((0, 2)));
        assert!(copy_save_files(&s("old"), &["nai.sav".to_string()], &s("new"), None).is_err());
    }

    #[test]
    fn recycle_places() {
        assert!(!recycle_available(""));
        assert!(!recycle_available("\\\\server\\share\\x"));
        assert!(!recycle_available("relative\\x"));
        let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        assert!(recycle_available(&format!("{sys}\\Windows")));
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "パスの区切りが \\ の Windows の形で作っている")]
    fn links_after_delete() {
        let mut l = Links {
            same: vec![("RJ1".into(), "D:\\G\\Old\\sub".into()), ("RJ2".into(), "D:\\G\\Other".into())],
            diff: vec![("RJ3".into(), vec!["d:\\g\\old".into(), "D:\\G\\Oldish".into()])],
        };
        update_links_after_delete(&mut l, "D:\\G\\Old\\", "D:\\G\\New");
        assert_eq!(l.same[0].1, "D:\\G\\New");
        assert_eq!(l.same[1].1, "D:\\G\\Other");
        assert_eq!(l.diff[0].1, ["D:\\G\\Oldish"]);
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "ごみ箱と、パスの区切りが \\ の Windows の形に頼る")]
    fn delete_with_save_backup() {
        let d = temp_dir("dedupe-delete");
        put(&d, "G\\new\\Game.exe", "n");
        put(&d, "G\\old\\Game.exe", "o");
        put(&d, "G\\old\\www\\save\\file1.rpgsave", "old-save");
        put(&d, "G\\old\\readonly.txt", "r");
        let ro = d.join("G\\old\\readonly.txt");
        let mut perm = fs::metadata(&ro).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(&ro, perm).unwrap();
        let s = |p: &str| d.join(p).to_string_lossy().into_owned();
        let links = d.join("owned-links.json");
        owned::save_links(
            &links,
            &Links {
                same: vec![("RJ01000001".into(), s("G\\old"))],
                diff: vec![],
            },
        )
        .unwrap();
        let mut del = DedupeItem::new(&s("G\\old"), false);
        del.delete = true;
        del.size = 10;
        let g = DedupeGroup {
            key: "作品".into(),
            items: vec![DedupeItem::new(&s("G\\new"), false), del],
            ..Default::default()
        };
        let r = dedupe_delete(
            &[g],
            &d.join("logs"),
            Some(&links),
            &no_recycle_remove,
            "copy",
            Some(&d.join("save-backups")),
        )
        .unwrap();
        assert_eq!(r.done, 1, "{:?}", r.failed);
        assert_eq!(r.freed, 10);
        assert_eq!(r.saves_backed_up, 1);
        assert_eq!(r.saves_copied, 1);
        assert!(!Path::new(&s("G\\old")).exists());
        assert_eq!(fs::read_to_string(d.join("G\\new\\www\\save\\file1.rpgsave")).unwrap(), "old-save");
        let backup = Path::new(&r.save_backup_dir).join("作品\\old\\www\\save\\file1.rpgsave");
        assert_eq!(fs::read_to_string(backup).unwrap(), "old-save");
        assert_eq!(owned::read_links(&links).same[0].1, s("G\\new"));
        let log: Value = serde_json::from_str(&fs::read_to_string(&r.log).unwrap()).unwrap();
        assert_eq!(log["entries"][0]["done"], true);
        assert_eq!(log["entries"][0]["savesCopied"], 1);
        assert!(Path::new(&r.log).with_extension("links.json").exists());
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "同じファイルの見分け（file_identity）とごみ箱は Windows のもの")]
    fn delete_refuses() {
        let d = temp_dir("dedupe-refuse");
        put(&d, "a\\Game.exe", "a");
        put(&d, "b\\save\\x", "s");
        let s = |p: &str| d.join(p).to_string_lossy().into_owned();
        let item = |p: &str, delete: bool| DedupeItem {
            delete,
            ..DedupeItem::new(&s(p), false)
        };
        // 残すものがない・同じ実体・セーブの退避先がない
        let groups = [
            DedupeGroup {
                key: "g1".into(),
                items: vec![item("nai", false), item("a", true)],
                ..Default::default()
            },
            DedupeGroup {
                key: "g2".into(),
                items: vec![item("a", false), item("a", true)],
                ..Default::default()
            },
            DedupeGroup {
                key: "g3".into(),
                items: vec![item("a", false), item("b", true)],
                ..Default::default()
            },
        ];
        let r = dedupe_delete(&groups, &d.join("logs"), None, &no_recycle_remove, "copy", None).unwrap();
        assert_eq!(r.done, 0);
        assert_eq!(r.log, "");
        let why: Vec<&str> = r.failed.iter().map(|f| f.1.as_str()).collect();
        assert!(why[0].contains("残すものが見つからない"));
        assert!(why[1].contains("同じ場所を別の道すじ"));
        assert!(why[2].contains("退避する場所がない"));
        assert!(Path::new(&s("a")).exists() && Path::new(&s("b")).exists());
    }
}
