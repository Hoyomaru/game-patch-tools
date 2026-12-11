// 手元のフォルダの候補集めと照らし合わせ（owned-core.ps1 の Get-GameCandidates・Compare-Owned）、
// 確かめた対応（owned-links.json。Read-OwnedLinks・Save-OwnedLinks・Update-OwnedLinks・Set-OwnedLink）

use crate::fsx;
use crate::patterns;
use crate::settings::read_json;
use crate::title::{self, BestMatch, Cand, ci_eq, ci_is_match, ci_key, find_code, normalize_title};
use crate::values::{items, ps_string};
use crate::winsys;
use crate::wishlist::Wish;
use fancy_regex::Regex;
use md5::{Digest, Md5};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

// ---------- 候補集め ----------

/// ゲームの中によくあるフォルダ。作品名ではないので候補にせず、中にも入らない（2 段目から）
static GAME_INTERNAL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&patterns::GAME_INTERNAL_DIR.to_lowercase()).unwrap());
/// ドライブの直下にある、Windows が使う隠しフォルダ（開けなくて当たり前なので数えない）
static SYSTEM_DIR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&patterns::SYSTEM_DIR.to_lowercase()).unwrap());

const ARCHIVE_EXT: [&str; 4] = [".zip", ".rar", ".7z", ".lzh"];
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;

/// 手元の作品の候補（フォルダか、アーカイブのファイル）
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    /// フォルダの名前（ファイルなら拡張子を外した名前）
    pub name: String,
    pub path: String,
    /// 名前の中の RJ 番号など
    pub code: Option<String>,
}

/// 候補の一覧と、比べるための形（同じ番号で並ぶ）
#[derive(Default)]
pub struct Candidates {
    pub list: Vec<Candidate>,
    pub cands: Vec<Cand>,
}

impl Candidates {
    pub fn len(&self) -> usize {
        self.list.len()
    }
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
    fn push(&mut self, name: String, path: String) {
        let code = find_code(&name);
        self.cands.push(Cand::new(normalize_title(&name)));
        self.list.push(Candidate { name, path, code });
    }
}

/// .NET の Path.GetExtension（最後の . から。. が最後なら空）
pub(crate) fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i + 1 < name.len() => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// 名前の最後の部分（Split-Path -Leaf）
pub(crate) fn leaf(p: &str) -> &str {
    p.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(p)
}

struct Walker {
    depth: i32,
    out: Candidates,
    bad: Vec<String>,
}

impl Walker {
    fn note_bad(&mut self, p: &str) {
        // ドライブの直下の、Windows が使う隠しフォルダ（ごみ箱・System Volume Information など）は、開けなくて当たり前なので数えない
        if ci_is_match(&SYSTEM_DIR_RE, leaf(p)) {
            return;
        }
        if !self.bad.iter().any(|b| b == p) {
            self.bad.push(p.to_string());
        }
    }

    /// dir の中を見る。shown は開けなかったときに知らせるパス（Get-ChildItem に渡した形のまま）
    fn collect(&mut self, dir: &Path, shown: &str, level: i32) {
        if level > self.depth {
            return;
        }
        let rd = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(_) => {
                self.note_bad(shown);
                return;
            }
        };
        // Get-ChildItem と同じく、フォルダを先に、ファイルを後に（それぞれ Windows が返す順）
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        for e in rd {
            let Ok(e) = e else {
                self.note_bad(shown);
                continue;
            };
            let is_dir = e.metadata().is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0);
            let name = e.file_name().to_string_lossy().into_owned();
            if is_dir { dirs.push(name) } else { files.push(name) }
        }
        for name in dirs {
            if level > 1 && ci_is_match(&GAME_INTERNAL_RE, &name) {
                continue;
            }
            let full = dir.join(&name);
            let full_s = full.to_string_lossy().into_owned();
            self.out.push(name, full_s.clone());
            self.collect(&full, &full_s, level + 1);
        }
        for name in files {
            self.add_file(dir.join(&name), &name);
        }
    }

    fn add_file(&mut self, full: PathBuf, name: &str) {
        let (stem, ext) = split_ext(name);
        if ARCHIVE_EXT.iter().any(|a| a.eq_ignore_ascii_case(ext)) {
            self.out.push(stem.to_string(), full.to_string_lossy().into_owned());
        }
    }
}

/// ゲームフォルダの中の名前を集める（深さ depth まで）。戻り値: 候補と、開けなかったフォルダ（権限がない・パスが長すぎる など）。
/// 見つからないゲームフォルダは飛ばす（全部見つからなければエラー）
pub fn game_candidates(dirs: &[String], depth: i32) -> Result<(Candidates, Vec<String>), String> {
    let missing: Vec<&String> = dirs.iter().filter(|d| !Path::new(d).exists()).collect();
    if !dirs.is_empty() && missing.len() == dirs.len() {
        let list: Vec<&str> = missing.iter().map(|s| s.as_str()).collect();
        return Err(format!("ゲームフォルダが1つも見つかりません:\n{}", list.join("\n")));
    }
    let mut w = Walker {
        depth,
        out: Candidates::default(),
        bad: Vec::new(),
    };
    for d in dirs {
        let p = Path::new(d);
        if !p.exists() {
            continue;
        }
        // .NET Framework と同じく、~ のある短い名前（RUNNER~1 など）は長い名前に直す（候補のパスがそれで始まる）
        let full = winsys::long_path(&std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()));
        if p.is_file() {
            // Get-ChildItem にファイルを渡すと、そのファイル自身が返る
            let name = full.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if 1 <= depth {
                w.add_file(full.clone(), &name);
            }
            continue;
        }
        w.collect(&full, d, 1);
    }
    Ok((w.out, w.bad))
}

// ---------- 照らし合わせ ----------

#[derive(Debug, Clone, PartialEq)]
pub struct CheckRow {
    pub code: String,
    pub url: String,
    pub title: String,
    /// owned（持っている）/ maybe（たぶん）/ notowned（持っていない）
    pub status: &'static str,
    /// 小数 2 けたに丸めたもの
    pub score: f64,
    pub how: &'static str,
    pub confirmed: bool,
    pub match_name: String,
    pub match_path: String,
    pub near_name: String,
    pub near_path: String,
}

pub const NO_TITLE: &str = "(タイトル不明)";

/// [Math]::Round(x, 2)（.NET Framework と同じく、100 倍して偶数への丸め）
fn round2(x: f64) -> f64 {
    (x * 100.0).round_ties_even() / 100.0
}

/// 気になるリストの作品ごとに、手元の候補でいちばん合うものを選ぶ。
/// links: 自分で確かめた対応。same の候補は「持っている」、diff の候補は似ていても選ばない
pub fn compare_owned(wishes: &[Wish], c: &Candidates, threshold: f64, links: Option<&Links>) -> Vec<CheckRow> {
    let mut by_code: HashMap<&str, usize> = HashMap::new();
    let mut by_path: HashMap<String, usize> = HashMap::new();
    for (i, x) in c.list.iter().enumerate() {
        if let Some(code) = &x.code {
            by_code.entry(code.as_str()).or_insert(i);
        }
        by_path.insert(ci_key(&x.path), i);
    }
    let mut out = Vec::with_capacity(wishes.len());
    for w in wishes {
        let (mut best, mut score, mut how, mut confirmed) = (None, 0.0, "", false);
        let same_path = links.and_then(|l| l.same_get(&w.code)).filter(|p| !p.is_empty());
        if let Some(i) = same_path.and_then(|p| by_path.get(&ci_key(p))) {
            (best, score, how, confirmed) = (Some(*i), 1.0, "確かめた対応", true);
        } else if let Some(&i) = by_code.get(w.code.as_str()) {
            (best, score, how) = (Some(i), 1.0, "RJ番号が一致");
        } else {
            let skip: Option<HashSet<usize>> = links
                .and_then(|l| l.diff_get(&w.code))
                .filter(|d| list_truthy(d))
                .map(|d| d.iter().filter_map(|p| by_path.get(&ci_key(p)).copied()).collect());
            // 片方がもう片方を含む（短い方が4文字以上）なら 0.85：「たぶん持っている」に入るよう、判定の厳しさの上限 0.95 より下にしてある
            let wn = Cand::new(normalize_title(&w.title));
            let BestMatch { index, score: s, exact } = title::best(&wn, &c.cands, 4, 0.85, skip.as_ref());
            if index.is_some() {
                (best, score, how) = (index, s, if exact { "作品名が一致" } else { "作品名が似ている" });
            }
        }
        // 「持っている」は RJ番号か作品名の完全一致（1.0）だけ。0.999 なのは小数の誤差よけ。似ているだけなら「たぶん」止まり
        let status = if score >= 0.999 {
            "owned"
        } else if score >= threshold {
            "maybe"
        } else {
            "notowned"
        };
        let b = best.map(|i| &c.list[i]);
        let pick = |on: bool, f: fn(&Candidate) -> &String| b.filter(|_| on).map(|x| f(x).clone()).unwrap_or_default();
        let matched = status != "notowned";
        // 「持っていない」でも 0.4 以上なら参考に「いちばん近い」を出す（判定の厳しさを下げるかの目安。最小 0.3 より少し上）
        let near = status == "notowned" && score >= 0.4;
        out.push(CheckRow {
            code: w.code.clone(),
            url: w.url.clone(),
            title: if w.title.is_empty() {
                NO_TITLE.to_string()
            } else {
                w.title.clone()
            },
            status,
            score: round2(score),
            how,
            confirmed,
            match_name: pick(matched, |x| &x.name),
            match_path: pick(matched, |x| &x.path),
            near_name: pick(near, |x| &x.name),
            near_path: pick(near, |x| &x.path),
        });
    }
    out
}

// ---------- 確かめた対応 ----------

/// 「たぶん持っている」を自分で確かめた結果。鍵（RJ 番号）は PowerShell の @{} と同じく大文字小文字を区別しない
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Links {
    /// RJ 番号 → 手元のパス（その候補で「持っている」）
    pub same: Vec<(String, String)>,
    /// RJ 番号 → パスの一覧（その候補は「別の作品」）
    pub diff: Vec<(String, Vec<String>)>,
}

fn find_key<T>(v: &[(String, T)], key: &str) -> Option<usize> {
    v.iter().position(|(k, _)| ci_eq(k, key))
}

fn set_key<T>(v: &mut Vec<(String, T)>, key: &str, value: T) {
    match find_key(v, key) {
        Some(i) => v[i].1 = value,
        None => v.push((key.to_string(), value)),
    }
}

/// PowerShell の if (@(…)) の見方（空でも、空の文字 1 つだけでも偽）
fn list_truthy(v: &[String]) -> bool {
    match v.len() {
        0 => false,
        1 => !v[0].is_empty(),
        _ => true,
    }
}

impl Links {
    pub fn same_get(&self, code: &str) -> Option<&str> {
        find_key(&self.same, code).map(|i| self.same[i].1.as_str())
    }
    pub fn diff_get(&self, code: &str) -> Option<&Vec<String>> {
        find_key(&self.diff, code).map(|i| &self.diff[i].1)
    }
}

/// owned-links.json を読む。ないときは空。読めない（壊れている）ときは、横に写しを残して（次の保存で消えないように）空として読む
pub fn read_links(path: &Path) -> Links {
    let mut links = Links::default();
    if !path.exists() {
        return links;
    }
    let o = match read_json(path) {
        Ok(v) => v,
        Err(_) => {
            let _ = fsx::save_broken_copy(path);
            return links;
        }
    };
    let obj = |name: &str| {
        o.as_object()
            .and_then(|m| crate::values::get_ci(m, name))
            .and_then(Value::as_object)
    };
    if let Some(same) = obj("same") {
        for (k, v) in same {
            set_key(&mut links.same, k, ps_string(v));
        }
    }
    if let Some(diff) = obj("diff") {
        for (k, v) in diff {
            // @($p.Value | ForEach-Object { [string]$_ })：null も 1 つの空の文字になる
            let list = match v {
                Value::Null => vec![String::new()],
                other => items(other).into_iter().map(ps_string).collect(),
            };
            set_key(&mut links.diff, k, list);
        }
    }
    links
}

/// 保存する（RJ 番号の順。空の「別の作品」は書かない）
pub fn save_links(path: &Path, links: &Links) -> std::io::Result<()> {
    let mut same = links.same.clone();
    same.sort_by_key(|(k, _)| ci_key(k));
    let mut diff: Vec<&(String, Vec<String>)> = links.diff.iter().filter(|(_, v)| !v.is_empty()).collect();
    diff.sort_by_key(|(k, _)| ci_key(k));
    let same: Map<String, Value> = same.into_iter().map(|(k, v)| (k, json!(v))).collect();
    let diff: Map<String, Value> = diff.into_iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    let text = serde_json::to_string_pretty(&json!({ "same": same, "diff": diff })).map_err(std::io::Error::other)?;
    fsx::write_text_safely(path, &text)
}

/// owned-links.json をその場で読み直し、change で変えて保存する。戻り値は保存した中身。
/// 裏の処理と画面の操作が同じファイルを書くので、書く直前に読み直す。読み直しから保存までは、
/// PowerShell 版と同じ名前の Mutex（パスの MD5）で 1 つずつにする
pub fn update_links(path: &Path, change: impl FnOnce(&mut Links)) -> std::io::Result<Links> {
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let lower = title::lower_invariant(&full.to_string_lossy());
    let hash: String = Md5::digest(lower.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    winsys::with_named_mutex(&format!("Local\\owned-links-{hash}"), || {
        let mut links = read_links(path);
        change(&mut links);
        save_links(path, &links)?;
        Ok(links)
    })
}

/// 作品（RJ 番号）と手元のパスの対応を覚える。same なら「同じ作品」、そうでなければ「別の作品」
pub fn set_link(links: &mut Links, code: &str, match_path: &str, same: bool) {
    if same {
        set_key(&mut links.same, code, match_path.to_string());
        if let Some(i) = find_key(&links.diff, code)
            && list_truthy(&links.diff[i].1)
        {
            links.diff[i].1.retain(|p| !ci_eq(p, match_path));
        }
    } else {
        if links.same_get(code).is_some_and(|p| ci_eq(p, match_path)) {
            let i = find_key(&links.same, code).expect("ある");
            links.same.remove(i);
        }
        let mut list: Vec<String> = links.diff_get(code).cloned().unwrap_or_default();
        list.push(match_path.to_string());
        // Select-Object -Unique（大文字小文字を区別する）。空は外す
        let mut seen = HashSet::new();
        list.retain(|p| !p.is_empty() && seen.insert(p.clone()));
        set_key(&mut links.diff, code, list);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    #[test]
    fn patterns_are_copied_from_powershell() {
        let core = std::fs::read_to_string(crate::testutil::repo().join("owned-core.ps1")).unwrap();
        for p in [patterns::GAME_INTERNAL_DIR, patterns::SYSTEM_DIR] {
            assert!(
                core.contains(&format!("'{p}'")),
                "owned-core.ps1 の正規表現が変わりました。patterns.rs を作り直してください"
            );
        }
    }

    #[test]
    fn candidates_and_compare() {
        let d = temp_dir("cands");
        for p in [
            "架空の冒険2 v1.02 [RJ01000001]",
            "架空の旅路",
            "夜明けの物語",
            "夜明けの物語/www",
            "夜明けの物語/中の作品",
            "夜明けの物語/中の作品/奥",
        ] {
            std::fs::create_dir_all(d.join(p)).unwrap();
        }
        std::fs::write(d.join("別の作品.zip"), "x").unwrap();
        std::fs::write(d.join("メモ.txt"), "x").unwrap();
        let dirs = vec![d.to_string_lossy().into_owned(), d.join("ない").to_string_lossy().into_owned()];
        let (c, bad) = game_candidates(&dirs, 2).unwrap();
        let names: Vec<&str> = c.list.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "夜明けの物語",
                "中の作品",
                "架空の冒険2 v1.02 [RJ01000001]",
                "架空の旅路",
                "別の作品"
            ]
        );
        assert!(bad.is_empty());
        assert_eq!(c.list[2].code.as_deref(), Some("RJ01000001"));
        assert!(game_candidates(&[d.join("ない").to_string_lossy().into_owned()], 2).is_err());

        let wish = |code: &str, title: &str| Wish {
            code: code.into(),
            url: format!("https://www.dlsite.com/maniax/work/=/product_id/{code}.html"),
            title: title.into(),
        };
        let wishes = [
            wish("RJ01000001", "架空の冒険2"),
            wish("RJ01000006", "架空の旅路"),
            wish("RJ01000007", "夜明けの物語 外伝の章"),
            wish("RJ01000009", ""),
        ];
        let rows = compare_owned(&wishes, &c, 0.6, None);
        let st: Vec<(&str, &str)> = rows.iter().map(|r| (r.status, r.how)).collect();
        assert_eq!(
            st,
            [
                ("owned", "RJ番号が一致"),
                ("owned", "作品名が一致"),
                ("maybe", "作品名が似ている"),
                ("notowned", "")
            ]
        );
        assert_eq!((rows[2].score, rows[2].match_name.as_str()), (0.85, "夜明けの物語"));
        assert_eq!(rows[3].title, NO_TITLE);

        // 確かめた対応：same は持っている、diff は選ばない
        let lp = d.join("owned-links.json");
        let path7 = rows[2].match_path.clone();
        update_links(&lp, |l| set_link(l, "RJ01000007", &path7, true)).unwrap();
        let l = read_links(&lp);
        let r = &compare_owned(&wishes[2..3], &c, 0.6, Some(&l))[0];
        assert_eq!((r.status, r.how, r.confirmed), ("owned", "確かめた対応", true));
        let l = update_links(&lp, |l| set_link(l, "rj01000007", &path7.to_uppercase(), false)).unwrap();
        assert!(l.same.is_empty());
        assert_eq!(l.diff_get("RJ01000007").unwrap().len(), 1);
        let r = &compare_owned(&wishes[2..3], &c, 0.6, Some(&l))[0];
        assert_eq!(r.status, "notowned");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn broken_links_are_kept_aside() {
        let d = temp_dir("links");
        let lp = d.join("owned-links.json");
        std::fs::write(&lp, "{ 壊れた").unwrap();
        assert_eq!(read_links(&lp), Links::default());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        std::fs::write(&lp, r#"{"same":{"RJ1":"a"},"diff":{"RJ2":"b","RJ3":null,"RJ4":["c","d"]}}"#).unwrap();
        let l = read_links(&lp);
        assert_eq!(l.same_get("rj1"), Some("a"));
        assert_eq!(l.diff_get("RJ3").unwrap(), &vec![String::new()]);
        assert_eq!(l.diff_get("RJ4").unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// PowerShell 版（owned-core.ps1 の Read-Wishlist・Get-GameCandidates・Compare-Owned）と同じものを通して、答えが同じかを比べる
#[cfg(test)]
mod ps_diff {
    use super::*;
    use crate::testutil::{Lcg, run_ps, temp_dir};
    use crate::title::ps_diff::PARTS;
    use crate::wishlist::read_wishlist;
    use std::process::Command;

    /// 記録の区切り（作品名などに出てこない文字）
    const SEP: char = '\u{1}';

    /// Windows のファイル名に使えない文字を外す
    fn file_name(s: &str) -> String {
        let t: String = s
            .chars()
            .map(|c| if c < ' ' || "<>:\"/\\|?*".contains(c) { '_' } else { c })
            .collect();
        let t = t.trim_end_matches([' ', '.']).trim_start();
        if t.is_empty() { "x".into() } else { t.into() }
    }

    fn html_escape(s: &str) -> String {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    }

    struct Data {
        root: PathBuf,
        locked: Vec<PathBuf>,
        /// (ファイル, フォルダ) の組（Read-Wishlist に渡すもの）
        wish: Vec<(Vec<String>, String)>,
        all_files: Vec<String>,
        game_dirs: Vec<String>,
        links: PathBuf,
    }

    impl Drop for Data {
        fn drop(&mut self) {
            for l in &self.locked {
                let _ = Command::new("icacls").arg(l).args(["/remove:d", "*S-1-1-0"]).output();
            }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn make_data() -> Data {
        let root = temp_dir("psdiff-check");
        let mut r = Lcg(20261212);
        let codes: Vec<String> = (0..60)
            .map(|i| format!("RJ0100{i:04}"))
            .chain(["VJ012345".into(), "BJ123456".into(), "RE1234567".into(), "rj01000003".into()])
            .collect();
        let title = |r: &mut Lcg| -> String {
            let n = 1 + r.next(4);
            (0..n)
                .map(|_| *r.pick(PARTS))
                .collect::<Vec<_>>()
                .join(*r.pick(&["", " ", "_", "　"]))
        };
        let url = |r: &mut Lcg, code: &str| -> String {
            match r.next(7) {
                0 => format!("https://www.dlsite.com/maniax/work/=/product_id/{code}.html"),
                1 => format!("http://WWW.DLSITE.COM/home/work/=/product_id/{code}"),
                2 => format!(
                    "https://www.dlsite.com/maniax/work/=/product_id/{}.html/?locale=ja",
                    code.to_lowercase()
                ),
                3 => format!("https://dlsite.com/books/work/=/product_id/{code}.html#top"),
                4 => format!("https://www.dlsite.com/maniax/announce/=/product_id/{code}.html"),
                5 => format!("https://example.invalid/dlsite.com/{code}.html"),
                _ => format!("https://www.dlsite.com/maniax/work/=/product_id/x{code}.html"),
            }
        };

        // ゲームフォルダ：作品名の部品で名前を作る（フォルダ・アーカイブ・ほかのファイル。中にゲームの中によくあるフォルダ）
        let games = root.join("ゲーム");
        let mut made: Vec<PathBuf> = vec![games.clone()];
        let mut locked = Vec::new();
        for _ in 0..260 {
            let parent = made[r.next(made.len())].clone();
            let depth = parent.strip_prefix(&games).unwrap().components().count();
            let base = match r.next(5) {
                0 => format!("{} [{}]", title(&mut r), r.pick(&codes)),
                1 => format!("[{}] {} v1.0{}", title(&mut r), title(&mut r), r.next(10)),
                _ => title(&mut r),
            };
            let name = file_name(&base);
            let p = parent.join(&name);
            match r.next(10) {
                0..=4 if depth < 4 => {
                    if std::fs::create_dir_all(&p).is_ok() {
                        made.push(p);
                    }
                }
                5 => {
                    let ext = *r.pick(&[".zip", ".RAR", ".7z", ".lzh", ".Zip"]);
                    let _ = std::fs::write(parent.join(format!("{name}{ext}")), "x");
                }
                6 => {
                    let _ = std::fs::write(parent.join(format!("{name}.txt")), "x");
                }
                7 => {
                    let inner = *r.pick(&["www", "Data", "save", "game", "Game_Data", "audio", "fonts", "img"]);
                    let _ = std::fs::create_dir_all(parent.join(inner).join(&name));
                }
                _ => {
                    let _ = std::fs::write(parent.join(format!("{name}.ZIP")), "x");
                }
            }
        }
        // 開けないフォルダ（1 段目・2 段目・3 段目と、Windows の隠しフォルダの名前のもの）
        for p in [
            games.join("開けない作品 [RJ01000002]"),
            made[1].join("開けない中"),
            made[made.len() / 2].join("開けない奥"),
            games.join("System Volume Information"),
            made[2].join("$RECYCLE.BIN"),
        ] {
            std::fs::create_dir_all(&p).unwrap();
            let st = Command::new("icacls").arg(&p).args(["/deny", "*S-1-1-0:(OI)(CI)(RD)"]).output();
            assert!(st.is_ok_and(|o| o.status.success()), "icacls が失敗しました");
            locked.push(p);
        }
        // 1 つは短い名前（8.3 形式）を / で書いて最後に \ を付け、1 つはない場所
        let g = crate::testutil::short_path(&games);
        assert!(g.contains('~') || std::env::var("CI").is_err(), "短い名前を作れません: {g}");
        let game_dirs = vec![
            format!("{}\\", g.replace('\\', "/")),
            root.join("ない").to_string_lossy().into_owned(),
        ];

        // 気になるリスト
        let w = |name: &str, bytes: Vec<u8>| -> String {
            let p = root.join(name);
            std::fs::write(&p, bytes).unwrap();
            p.to_string_lossy().into_owned()
        };
        let mut lines = Vec::new();
        for _ in 0..240 {
            let (c1, c2) = (r.pick(&codes).clone(), r.pick(&codes).clone());
            let (t, u, u2) = (title(&mut r), url(&mut r, &c1), url(&mut r, &c2));
            let ent = *r.pick(&["&amp;", "&#12354;", "&lt;b&gt;", "&nbsp;", "&#0;", "&#x41;", "&bogus;", "&"]);
            lines.push(match r.next(10) {
                0 => format!("{t} | DLsite\n{u}"),
                1 => format!("{u} - {t}"),
                2 => format!("<DT><A HREF=\"{u}\" ADD_DATE=\"1\">{}{ent}</A>", html_escape(&t)),
                3 => format!("{u},{t}"),
                4 => format!("\"{t}\",\"{u}\""),
                5 => format!("{u} {u2}"),
                6 => format!("{t}\t{u}\t{ent}"),
                7 => format!("{t}\n\n{u}"),
                8 => format!("  –|{u}|–  {t} ｜DLsite 同人 "),
                _ => u.clone(),
            });
        }
        let text = lines.join("\n");
        let crlf = format!("\u{feff}{}", lines[..120].join("\r\n"));
        let utf16: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain(lines[120..].join("\r\n").encode_utf16().flat_map(|u| u.to_le_bytes()))
            .collect();
        // Session Buddy のような JSON（項目の名前の大文字小文字もいろいろ）
        let mut tabs = Vec::new();
        for _ in 0..80 {
            let code = r.pick(&codes).clone();
            let (k1, k2) = (*r.pick(&["url", "URL", "Href", "link"]), *r.pick(&["title", "Name", "TITLE"]));
            let mut o = Map::new();
            if r.next(4) == 0 {
                o.insert("id".into(), json!(r.next(1000)));
            }
            o.insert(k1.into(), json!(url(&mut r, &code)));
            match r.next(5) {
                0 => {}
                1 => {
                    o.insert(k2.into(), json!(r.next(100)));
                }
                _ => {
                    o.insert(k2.into(), json!(format!("{} | DLsite", title(&mut r))));
                }
            }
            if r.next(3) == 0 {
                o.insert("children".into(), json!([{ "link": url(&mut r, &code), "name": title(&mut r) }]));
            }
            tabs.push(Value::Object(o));
        }
        let sb = json!({ "windows": [{ "tabs": tabs[..40] }, { "tabs": tabs[40..] }], "note": "架空" });
        // ブラウザの Bookmarks（フォルダ「ブックマーク バー / 架空の棚」とその下）
        let mut shelf = Vec::new();
        let mut sub = Vec::new();
        for i in 0..60 {
            let code = r.pick(&codes).clone();
            let b = json!({ "type": if i % 9 == 0 { "URL" } else { "url" }, "name": format!("{} | DLsite", title(&mut r)), "url": url(&mut r, &code) });
            if i % 3 == 0 { sub.push(b) } else { shelf.push(b) }
        }
        shelf.push(json!({ "type": "folder", "name": "奥", "children": sub }));
        let bm = json!({
            "checksum": "x",
            "roots": {
                "bookmark_bar": { "name": "ブックマーク バー", "type": "folder", "children": [
                    { "name": "架空の棚", "type": "folder", "children": shelf },
                    { "type": "url", "name": "棚の外", "url": url(&mut r, "RJ01000059") }
                ] },
                "other": { "name": "その他のブックマーク", "type": "folder", "children": [] }
            },
            "version": 1
        });
        let files = vec![
            w("list.txt", text.into_bytes()),
            w("crlf-bom.txt", crlf.into_bytes()),
            w("utf16.txt", utf16),
            w("sessionbuddy.json", serde_json::to_vec_pretty(&sb).unwrap()),
            w("Bookmarks", serde_json::to_vec_pretty(&bm).unwrap()),
            w("empty.txt", Vec::new()),
        ];
        let bmf = files[4].clone();
        let wish = vec![
            (vec![files[0].clone()], String::new()),
            (vec![files[1].clone()], String::new()),
            (vec![files[2].clone()], String::new()),
            (vec![files[3].clone()], String::new()),
            (vec![bmf.clone()], String::new()),
            (vec![bmf.clone()], "ブックマーク バー / 架空の棚".into()),
            (vec![bmf.clone()], "ブックマーク バー / 架空の棚 / 奥".into()),
            (vec![bmf.clone()], "ブックマーク バー / ない棚".into()),
            (vec![files[0].clone(), files[3].clone()], "ブックマーク バー / 架空の棚".into()),
            (vec![files[5].clone()], String::new()),
        ];

        // 確かめた対応：手元にある候補（大文字小文字を変えたもの）・ない候補・別の作品
        let (c, _) = game_candidates(&game_dirs, 3).unwrap();
        let paths: Vec<&str> = c.list.iter().map(|x| x.path.as_str()).collect();
        let mut same = Map::new();
        let mut diff = Map::new();
        for k in 0..12 {
            let code = codes[k * 5].clone();
            let p = paths[r.next(paths.len())];
            match k % 4 {
                0 => {
                    same.insert(code, json!(p.to_uppercase()));
                }
                1 => {
                    same.insert(code, json!(format!("{p}-ない")));
                }
                2 => {
                    diff.insert(code.to_lowercase(), json!(paths.iter().step_by(3).take(30).collect::<Vec<_>>()));
                }
                _ => {
                    diff.insert(code, json!(p));
                }
            }
        }
        let links = root.join("owned-links.json");
        std::fs::write(&links, json!({ "same": same, "diff": diff }).to_string()).unwrap();
        Data {
            all_files: files,
            root,
            locked,
            wish,
            game_dirs,
            links,
        }
    }

    const SCRIPT: &str = r#"param([string]$Root, [string]$In, [string]$Out)
$ErrorActionPreference = 'Stop'
. (Join-Path $Root 'owned-core.ps1')
$inp = ConvertFrom-Json ([IO.File]::ReadAllText($In, [Text.Encoding]::UTF8))
$S = [string][char]1
$wish = New-Object System.Collections.Generic.List[string]
$k = 0
foreach ($cfg in $inp.wish) {
  foreach ($w in @(Read-Wishlist @($cfg.files) ([string]$cfg.folder))) { $wish.Add(($k, $w.Code, $w.Url, $w.Title) -join $S) }
  $k++
}
$cands = New-Object System.Collections.Generic.List[string]
$bad = New-Object System.Collections.Generic.List[string]
$last = $null
foreach ($d in 1, 2, 3) {
  $b = New-Object System.Collections.Generic.List[string]
  $c = Get-GameCandidates @($inp.gameDirs) $d $b
  foreach ($x in $c) { $cands.Add(($d, $x.Name, $x.Path, $x.Norm, $x.Code) -join $S) }
  foreach ($x in $b) { $bad.Add(($d, $x) -join $S) }
  $last = $c
}
$all = @(Read-Wishlist @($inp.allFiles) '')
$links = Read-OwnedLinks $inp.links
$rows = New-Object System.Collections.Generic.List[string]
foreach ($t in 0.3, 0.6, 0.95) {
  foreach ($l in @($null, $links)) {
    foreach ($r in @(Compare-Owned $all $last $t $l)) {
      $rows.Add(($t, [int]($null -ne $l), $r.Code, $r.Url, $r.Title, $r.Status, [BitConverter]::DoubleToInt64Bits([double]$r.Score), $r.How, [int]$r.Confirmed, $r.Match, $r.MatchPath, $r.NearName, $r.NearPath) -join $S)
    }
  }
}
$o = [ordered]@{ wish = [string[]]$wish.ToArray(); cands = [string[]]$cands.ToArray(); bad = [string[]]$bad.ToArray(); rows = [string[]]$rows.ToArray() }
[IO.File]::WriteAllText($Out, (ConvertTo-Json -InputObject $o -Compress -Depth 3), (New-Object Text.UTF8Encoding $false))
"#;

    fn join(parts: &[&str]) -> String {
        parts.join(&SEP.to_string())
    }

    #[test]
    fn same_as_powershell() {
        let d = make_data();
        let input = json!({
            "wish": d.wish.iter().map(|(f, folder)| json!({ "files": f, "folder": folder })).collect::<Vec<_>>(),
            "allFiles": d.all_files,
            "gameDirs": d.game_dirs,
            "links": d.links,
        });
        let ps = run_ps(SCRIPT, &input);
        let strs = |k: &str| -> Vec<String> { ps[k].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect() };

        let mut wish = Vec::new();
        for (k, (files, folder)) in d.wish.iter().enumerate() {
            for w in read_wishlist(files, folder).unwrap() {
                wish.push(join(&[&k.to_string(), &w.code, &w.url, &w.title]));
            }
        }
        let mut cands = Vec::new();
        let mut bad = Vec::new();
        let mut last = Candidates::default();
        for depth in 1..=3 {
            let (c, b) = game_candidates(&d.game_dirs, depth).unwrap();
            for (x, m) in c.list.iter().zip(&c.cands) {
                cands.push(join(&[
                    &depth.to_string(),
                    &x.name,
                    &x.path,
                    &m.norm,
                    x.code.as_deref().unwrap_or(""),
                ]));
            }
            bad.extend(b.iter().map(|p| join(&[&depth.to_string(), p])));
            last = c;
        }
        let all = read_wishlist(&d.all_files, "").unwrap();
        let links = read_links(&d.links);
        let mut rows = Vec::new();
        for t in [0.3, 0.6, 0.95] {
            for l in [None, Some(&links)] {
                for r in compare_owned(&all, &last, t, l) {
                    rows.push(join(&[
                        &t.to_string(),
                        &(l.is_some() as i32).to_string(),
                        &r.code,
                        &r.url,
                        &r.title,
                        r.status,
                        &(r.score.to_bits() as i64).to_string(),
                        r.how,
                        &(r.confirmed as i32).to_string(),
                        &r.match_name,
                        &r.match_path,
                        &r.near_name,
                        &r.near_path,
                    ]));
                }
            }
        }

        let mut report = Vec::new();
        for (what, mine, theirs) in [
            ("気になるリスト", &wish, strs("wish")),
            ("候補", &cands, strs("cands")),
            ("開けないフォルダ", &bad, strs("bad")),
            ("照らし合わせ", &rows, strs("rows")),
        ] {
            if *mine != theirs {
                let i = mine
                    .iter()
                    .zip(&theirs)
                    .position(|(a, b)| a != b)
                    .unwrap_or(mine.len().min(theirs.len()));
                report.push(format!(
                    "{what}：Rust {} 件・PS {} 件。最初のちがい（{i} 件目）\n  Rust {:?}\n  PS   {:?}",
                    mine.len(),
                    theirs.len(),
                    mine.get(i),
                    theirs.get(i)
                ));
            }
        }
        assert!(report.is_empty(), "PowerShell とちがう答え:\n{}", report.join("\n"));
        // 作ったデータで、確かめたいことが起きていること
        assert!(bad.len() >= 3, "開けないフォルダ {}", bad.len());
        for how in ["確かめた対応", "RJ番号が一致", "作品名が一致", "作品名が似ている"] {
            assert!(rows.iter().any(|r| r.contains(how)), "{how} の行がない");
        }
        for status in ["owned", "maybe", "notowned"] {
            assert!(
                rows.iter().any(|r| r.contains(&format!("{SEP}{status}{SEP}"))),
                "{status} の行がない"
            );
        }
        eprintln!(
            "PowerShell と同じ：気になるリスト {} 件・候補 {} 件・開けないフォルダ {} 件・照らし合わせ {} 行",
            wish.len(),
            cands.len(),
            bad.len(),
            rows.len()
        );
    }
}
