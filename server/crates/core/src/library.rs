// ライブラリ（持っている作品の一覧・起動・表紙・印とメモ）。owned-library.ps1 の目録・印とメモ・起動・画面に渡す形・
// 名前を変えた・消したあとの書き換えと、owned-web-library.ps1 の道順。
// 目録は owned-library.json、印とメモと起動する exe は owned-library-notes.json、表紙は covers\ に置く

use crate::covers::{self, CoverIndex};
use crate::dedupe::{self, game_root};
use crate::fsx;
use crate::identify::work_units;
use crate::owned::{Candidates, leaf};
use crate::pathsep::SEP;
use crate::patterns;
use crate::playtime::Sessions;
use crate::rename::{parent, strip_prefix_ci};
use crate::settings::read_json;
use crate::title::{ci_eq, ci_is_match, ci_key, find_code, lower_invariant, upper_invariant};
use crate::updates::{self, AsInfo, folder_version};
use crate::values::{get_ci, items, ps_string, truthy};
use chrono::{DateTime, Local, NaiveDateTime};
use fancy_regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

const DATE_FORMAT: &str = "%Y-%m-%dT%H:%M:%S";

fn date_text(d: Option<NaiveDateTime>) -> Value {
    d.map_or(Value::Null, |d| json!(date_str(d)))
}

fn date_str(d: NaiveDateTime) -> String {
    d.format(DATE_FORMAT).to_string()
}

pub fn now_text() -> String {
    Local::now().format(DATE_FORMAT).to_string()
}

/// [datetime]::Parse（InvariantCulture）のうち、目録に書く形（'s'）と小数つき・空白区切り。読めなければ None（DateTime.MinValue）
fn parse_date(v: &Value) -> Option<NaiveDateTime> {
    if !truthy(v) {
        return None;
    }
    let s = ps_string(v);
    let s = s.trim();
    ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f", "%Y/%m/%d %H:%M:%S"]
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(s, f).ok())
        .filter(|d| d.and_utc().timestamp() > -62_135_596_800)
}

fn to_local(t: std::time::SystemTime) -> NaiveDateTime {
    DateTime::<Local>::from(t).naive_local()
}

// ---------- 1. 目録 ----------

#[derive(Debug, Clone, PartialEq)]
pub struct ItemSaves {
    pub count: i64,
    pub bytes: i64,
    pub latest: Option<NaiveDateTime>,
}

/// 目録の 1 行
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub path: String,
    pub name: String,
    pub code: String,
    pub version: String,
    pub is_archive: bool,
    /// まだ数えていなければ -1
    pub size: i64,
    pub modified: Option<NaiveDateTime>,
    pub saves: Option<ItemSaves>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Catalog {
    pub scanned_at: Option<String>,
    pub missing_dirs: Vec<String>,
    /// 開けなかったフォルダ
    pub unreadable_dirs: Vec<String>,
    pub items: Vec<Item>,
}

/// 作品の単位（番号のない作品・アーカイブも）を目録の行にする。大きさとセーブはまだ（set_scans で埋める）。
/// RJ番号は名前から。なければ owned（ブックマークで「持っている」になったもの）のうち、その作品か、その中を指すものの番号
pub fn library_items(cands: &Candidates, game_dirs: &[String], owned: &[updates::OwnedWork]) -> Vec<Item> {
    // パス（小文字）→ 番号。後のものが勝つ（@{} に入れる順）
    let mut by_path: Vec<(String, String)> = Vec::new();
    for o in owned.iter().filter(|o| !o.code.is_empty() && !o.path.is_empty()) {
        let k = ci_key(o.path.trim_end_matches(SEP));
        let code = upper_invariant(&o.code);
        match by_path.iter_mut().find(|x| x.0 == k) {
            Some(x) => x.1 = code,
            None => by_path.push((k, code)),
        }
    }
    work_units(&cands.list, game_dirs)
        .into_iter()
        .map(|u| {
            let name = if u.is_archive { name_without_ext(&u.path) } else { u.name.clone() };
            let mut code = find_code(&name).unwrap_or_default();
            if code.is_empty() {
                let p = ci_key(u.path.trim_end_matches(SEP));
                let under = format!("{p}{SEP}");
                code = by_path
                    .iter()
                    .find(|x| x.0 == p)
                    .or_else(|| by_path.iter().find(|x| x.0.starts_with(&under)))
                    .map(|x| x.1.clone())
                    .unwrap_or_default();
            }
            let modified = std::fs::metadata(&u.path).and_then(|m| m.modified()).ok().map(to_local);
            Item {
                version: folder_version(&name),
                path: u.path,
                name,
                code,
                is_archive: u.is_archive,
                size: -1,
                modified,
                saves: None,
            }
        })
        .collect()
}

/// GetFileNameWithoutExtension
fn name_without_ext(path: &str) -> String {
    let l = leaf(path);
    l.rfind('.').map_or(l, |i| &l[..i]).to_string()
}

/// 大きさとセーブを数えて埋める（4 つ同時に。OwnedScan.Many）
pub fn set_scans(items: &mut [&mut Item]) {
    let paths: Vec<String> = items.iter().map(|i| i.path.clone()).collect();
    let next = AtomicUsize::new(0);
    let results: Vec<std::sync::Mutex<Option<dedupe::Scan>>> = paths.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|sc| {
        for _ in 0..4.min(paths.len()) {
            sc.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= paths.len() {
                        break;
                    }
                    let s = dedupe::scan_of(&paths[i]);
                    *results[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
                }
            });
        }
    });
    for (it, r) in items.iter_mut().zip(results) {
        let Some(scan) = r.into_inner().unwrap_or_else(|e| e.into_inner()) else {
            continue;
        };
        it.size = i64::try_from(scan.size).unwrap_or(i64::MAX);
        it.saves = dedupe::save_info(&scan).map(|s| ItemSaves {
            count: s.count as i64,
            bytes: i64::try_from(s.bytes).unwrap_or(i64::MAX),
            latest: s.latest.map(to_local),
        });
    }
}

fn num_i64(v: &Value, default: i64) -> i64 {
    match v {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f.round_ties_even() as i64))
            .unwrap_or(default),
        Value::String(s) => s.trim().parse().unwrap_or(default),
        Value::Bool(b) => i64::from(*b),
        _ => default,
    }
}

fn str_list(v: Option<&Value>) -> Vec<String> {
    v.map(|v| items(v).into_iter().filter(|x| truthy(x)).map(ps_string).collect())
        .unwrap_or_default()
}

/// 目録（owned-library.json）。ないときは空。読めない（壊れている）ときは、横に写しを残して空として読む
pub fn read_catalog(path: &Path) -> Catalog {
    if !path.exists() {
        return Catalog::default();
    }
    let v = match read_json(path) {
        Ok(v) => v,
        Err(_) => {
            let _ = fsx::save_broken_copy(path);
            return Catalog::default();
        }
    };
    let o = v.as_object().cloned().unwrap_or_default();
    let g = |name: &str| get_ci(&o, name);
    let mut cat = Catalog {
        scanned_at: g("ScannedAt").filter(|x| truthy(x)).map(ps_string),
        missing_dirs: str_list(g("MissingDirs")),
        unreadable_dirs: str_list(g("UnreadableDirs")),
        items: Vec::new(),
    };
    for i in g("Items").map(items).unwrap_or_default() {
        let Some(io) = i.as_object() else { continue };
        let f = |name: &str| get_ci(io, name).cloned().unwrap_or(Value::Null);
        if !truthy(&f("Path")) {
            continue;
        }
        let saves = f("Saves");
        cat.items.push(Item {
            path: ps_string(&f("Path")),
            name: ps_string(&f("Name")),
            code: ps_string(&f("Code")),
            version: ps_string(&f("Version")),
            is_archive: truthy(&f("IsArchive")),
            size: if f("Size").is_null() { -1 } else { num_i64(&f("Size"), -1) },
            modified: parse_date(&f("Modified")),
            saves: saves.as_object().filter(|_| truthy(&saves)).map(|so| {
                let sf = |name: &str| get_ci(so, name).cloned().unwrap_or(Value::Null);
                ItemSaves {
                    count: num_i64(&sf("Count"), 0),
                    bytes: num_i64(&sf("Bytes"), 0),
                    latest: parse_date(&sf("Latest")),
                }
            }),
        });
    }
    cat
}

pub fn save_catalog(path: &Path, c: &Catalog) -> std::io::Result<()> {
    let items: Vec<Value> = c
        .items
        .iter()
        .map(|i| {
            json!({
                "Path": i.path, "Name": i.name, "Code": i.code, "Version": i.version, "IsArchive": i.is_archive,
                "Size": i.size, "Modified": date_text(i.modified),
                "Saves": i.saves.as_ref().map(|s| json!({ "Count": s.count, "Bytes": s.bytes, "Latest": date_text(s.latest) })),
            })
        })
        .collect();
    let o = json!({
        "ScannedAt": c.scanned_at,
        "MissingDirs": c.missing_dirs.iter().filter(|d| !d.is_empty()).collect::<Vec<_>>(),
        "UnreadableDirs": c.unreadable_dirs.iter().filter(|d| !d.is_empty()).collect::<Vec<_>>(),
        "Items": items,
    });
    let text = serde_json::to_string_pretty(&o).map_err(std::io::Error::other)?;
    fsx::write_text_safely(path, &text)
}

// ---------- 2. 印とメモ ----------

/// 印（鍵, 画面の名前）
pub const MARKS: [(&str, &str); 4] = [
    ("playing", "遊びかけ"),
    ("cleared", "クリア済み"),
    ("later", "あとで遊ぶ"),
    ("dropped", "やめた"),
];
pub const MEMO_MAX: usize = 500;

/// 作品の鍵：RJ番号があれば番号（名前を変えても・集め直しても同じ）、なければ小文字のパス
pub fn library_key(code: &str, path: &str) -> String {
    if !code.is_empty() {
        return upper_invariant(code);
    }
    format!("path:{}", lower_invariant(path.trim_end_matches(SEP)))
}

/// 作品ごとの記録（印・メモ・起動する exe・変えた日時）
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Note {
    pub mark: String,
    pub memo: String,
    pub exe: String,
    pub at: String,
}

impl Note {
    /// 印・メモ・exe のどれかがあるか（なければ記録から消す）
    pub fn used(&self) -> bool {
        !self.mark.is_empty() || !self.memo.is_empty() || !self.exe.is_empty()
    }
}

/// 鍵 → 記録。鍵は PowerShell の @{} と同じく大文字小文字を区別しない（元の鍵も覚える）
#[derive(Debug, Clone, Default)]
pub struct Notes {
    items: HashMap<String, (String, Note)>,
}

impl Notes {
    pub fn get(&self, key: &str) -> Option<&Note> {
        self.items.get(&ci_key(key)).map(|x| &x.1)
    }
    pub fn contains(&self, key: &str) -> bool {
        self.items.contains_key(&ci_key(key))
    }
    /// 置く（同じ鍵があれば元の鍵のまま中身だけ変える）
    pub fn set(&mut self, key: &str, n: Note) {
        match self.items.get_mut(&ci_key(key)) {
            Some(x) => x.1 = n,
            None => {
                self.items.insert(ci_key(key), (key.to_string(), n));
            }
        }
    }
    pub fn remove(&mut self, key: &str) -> Option<Note> {
        self.items.remove(&ci_key(key)).map(|x| x.1)
    }
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

fn note_of(v: &Value) -> Note {
    let f = |name: &str| v.as_object().and_then(|o| get_ci(o, name)).cloned().unwrap_or(Value::Null);
    Note {
        mark: ps_string(&f("mark")),
        memo: ps_string(&f("memo")),
        exe: ps_string(&f("exe")),
        at: ps_string(&f("at")),
    }
}

/// owned-library-notes.json（形: { items: { 鍵: { mark; memo; exe; at } } }）。
/// ないときは空。壊れていたら横に写して空。前の版が書いた遊んだ時間（playSeconds・lastPlayed・playCount）は読まない（次に書くときに消える）
pub fn read_notes(path: &Path) -> Notes {
    let mut notes = Notes::default();
    if !path.exists() {
        return notes;
    }
    let v = match read_json(path) {
        Ok(v) => v,
        Err(_) => {
            let _ = fsx::save_broken_copy(path);
            return notes;
        }
    };
    if let Some(o) = v
        .as_object()
        .and_then(|o| get_ci(o, "items"))
        .filter(|x| truthy(x))
        .and_then(Value::as_object)
    {
        for (k, n) in o {
            notes.set(k, note_of(n));
        }
    }
    notes
}

pub fn save_notes(path: &Path, notes: &Notes) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    // 印・メモ・exe のどれもないもの（前の版の遊んだ時間だけだったもの）は書かない
    let mut list: Vec<&(String, Note)> = notes.items.values().filter(|x| x.1.used()).collect();
    list.sort_by(|a, b| ci_key(&a.0).cmp(&ci_key(&b.0)).then_with(|| a.0.cmp(&b.0)));
    let mut items = Map::new();
    for (k, n) in list {
        items.insert(k.clone(), json!({ "mark": n.mark, "memo": n.memo, "exe": n.exe, "at": n.at }));
    }
    let text = serde_json::to_string_pretty(&json!({ "items": items })).map_err(std::io::Error::other)?;
    fsx::write_text_safely(path, &text)
}

static NEWLINES_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"[\r\n]+").unwrap());

/// 印（MARKS の鍵か空）と 1 行のメモ（改行は空白に、前後の空白は取る、500 字まで）を付ける。
/// 全部空になり、起動する exe もなければ消す
pub fn set_note(notes: &mut Notes, key: &str, mark: &str, memo: &str) -> Result<(), String> {
    if key.is_empty() {
        return Err("作品が指定されていません。".into());
    }
    let mark = mark.trim();
    // [ordered]@{} の Contains は大文字小文字を区別しない
    if !mark.is_empty() && !MARKS.iter().any(|(k, _)| ci_eq(k, mark)) {
        return Err(format!("知らない印です（{mark}）。"));
    }
    let text = NEWLINES_RE.replace_all(memo, " ").trim().to_string();
    let len = text.encode_utf16().count();
    if len > MEMO_MAX {
        return Err(format!("メモは {MEMO_MAX} 字までです（今 {len} 字）。"));
    }
    let mut n = notes.get(key).cloned().unwrap_or_default();
    n.mark = mark.to_string();
    n.memo = text;
    n.at = now_text();
    if !n.used() {
        notes.remove(key);
        return Ok(());
    }
    notes.set(key, n);
    Ok(())
}

/// 起動する exe（作品のフォルダからの相対パス）を覚える。印・メモはそのまま
pub fn set_exe(notes: &mut Notes, key: &str, exe: &str) {
    let mut n = notes.get(key).cloned().unwrap_or_default();
    n.exe = exe.to_string();
    n.at = now_text();
    notes.set(key, n);
}

// ---------- 3. 起動 ----------

/// ゲームではない exe（アンインストーラー・インストーラー・クラッシュの報告・ランタイムの入れ物など）。大文字小文字を区別しない
static NOT_GAME_EXE_RE: LazyLock<Regex> = LazyLock::new(|| {
    assert!(
        !patterns::NOT_GAME_EXE
            .as_bytes()
            .windows(2)
            .any(|w| w[0] == b'\\' && w[1].is_ascii_uppercase())
    );
    Regex::new(&patterns::NOT_GAME_EXE.to_lowercase()).unwrap()
});

/// 作品のフォルダで、ゲームの本体（game_root）の直下にある起動できる exe。path からの相対パスを名前順で返す。アーカイブ・ないパスは空
pub fn game_exes(path: &str) -> Vec<String> {
    if path.is_empty() || !Path::new(path).is_dir() {
        return Vec::new();
    }
    let root = game_root(path);
    let base = path.trim_end_matches(SEP);
    let rt = root.trim_end_matches(SEP);
    let prefix = match rt.get(base.len() + 1..) {
        Some(rest) if rt.len() > base.len() => format!("{rest}{SEP}"),
        _ => String::new(),
    };
    let mut names: Vec<String> = platform::sys::find_names(&root, "*.exe", false)
        .into_iter()
        .filter(|n| !ci_is_match(&NOT_GAME_EXE_RE, n))
        .collect();
    // Sort-Object（国の設定の並び。大文字小文字を区別しない）
    names.sort_by(|a, b| platform::sys::compare_culture_ignore_case(a, b));
    names.into_iter().map(|n| format!("{prefix}{n}")).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct LaunchTarget {
    /// 起動するファイル（決まらなければ None）
    pub file: Option<String>,
    pub dir: String,
    pub rel: String,
    /// 決まらないときの一覧
    pub choose: Vec<String>,
}

/// 起動するものを決める。exe（画面で選んだもの）→ saved（覚えたもの。もうなければ使わない）→ 1 つだけならそれ。
/// 決まらなければ choose に一覧を入れて返す。一覧にない exe・exe がないときは Err
pub fn resolve_launch_target(path: &str, exe: &str, saved: &str) -> Result<LaunchTarget, String> {
    let list = game_exes(path);
    if list.is_empty() {
        return Err("起動できる exe が見つかりません。フォルダを開いて確かめてください。".into());
    }
    let pick = if !exe.is_empty() {
        Some(
            list.iter()
                .find(|x| ci_eq(x, exe))
                .ok_or("起動できる exe の一覧にないものです。集め直してから選んでください。")?
                .clone(),
        )
    } else if let Some(s) = list.iter().find(|x| !saved.is_empty() && ci_eq(x, saved)) {
        Some(s.clone())
    } else if list.len() == 1 {
        Some(list[0].clone())
    } else {
        None
    };
    let Some(pick) = pick else {
        return Ok(LaunchTarget {
            file: None,
            dir: String::new(),
            rel: String::new(),
            choose: list,
        });
    };
    let file = format!("{}{SEP}{pick}", path.trim_end_matches(SEP));
    Ok(LaunchTarget {
        dir: parent(&file),
        file: Some(file),
        rel: pick,
        choose: Vec::new(),
    })
}

// ---------- 4. 画面に渡す形 ----------

/// フォルダかファイルがあるか
fn exists(p: &str) -> bool {
    !p.is_empty() && Path::new(p).exists()
}

/// ライブラリの画面に渡すもの（GET /api/library の中身）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryView {
    pub scanned_at: Option<String>,
    pub missing_dirs: Vec<String>,
    pub unreadable_dirs: Vec<String>,
    /// AS の結果を受け取った日時（まだなら None）
    pub as_received_at: Option<String>,
    pub marks: Vec<MarkView>,
    pub items: Vec<ItemView>,
}

/// 印の値と名前
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MarkView {
    pub value: String,
    pub label: String,
}

/// 印の一覧（MARKS）を画面に渡す形にする
pub fn mark_views() -> Vec<MarkView> {
    MARKS
        .iter()
        .map(|(v, l)| MarkView {
            value: v.to_string(),
            label: l.to_string(),
        })
        .collect()
}

/// ライブラリの 1 行（画面に渡す形）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemView {
    /// 印とメモの鍵（番号。なければパス）
    pub key: String,
    pub path: String,
    pub name: String,
    /// 表紙を取ったときのお店の作品名（なければ name）
    pub title: String,
    pub code: String,
    pub version: String,
    pub is_archive: bool,
    pub exists: bool,
    /// まだ数えていなければ -1
    pub size: i64,
    pub modified: Option<String>,
    pub saves: Option<SavesView>,
    #[serde(rename = "as")]
    pub as_info: Option<AsView>,
    /// 表紙の URL（/covers/…）
    pub cover: Option<String>,
    pub mark: String,
    pub memo: String,
    pub exe: String,
    pub playing: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SavesView {
    pub count: i64,
    pub bytes: i64,
    pub latest: Option<String>,
}

/// AS の結果（その作品のぶん）
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AsView {
    pub found: bool,
    pub kind: String,
    pub cmp: String,
    /// AS で見つかった版
    pub latest: String,
    pub patch: bool,
    pub url: String,
}

/// 目録の行に、AS の結果・印とメモ・表紙を付ける。あるかないかもここで確かめる。
/// sessions（遊んでいるもの）にあれば playing を真にする
pub fn library_dtos(items: &[Item], info: Option<&AsInfo>, notes: &Notes, covers: &CoverIndex, sessions: &Sessions) -> Vec<ItemView> {
    items
        .iter()
        .map(|it| {
            let key = library_key(&it.code, &it.path);
            let n = notes.get(&key);
            let ck = covers::cover_key(&it.code, &it.name);
            let c = (!ck.is_empty()).then(|| covers.get(&ck)).flatten();
            let a = (!it.code.is_empty()).then(|| info.and_then(|i| i.get(&it.code))).flatten();
            let cover = c.filter(|c| !c.file.is_empty()).map(|c| {
                let v = if c.at.is_empty() {
                    String::new()
                } else {
                    format!("?v={}", crate::bookmark_file::escape_data_string(&c.at))
                };
                format!("/covers/{}{v}", c.file)
            });
            let note = |f: fn(&Note) -> &String| n.map(f).cloned().unwrap_or_default();
            ItemView {
                playing: sessions.contains_key(&key),
                key,
                path: it.path.clone(),
                name: it.name.clone(),
                title: c.filter(|c| !c.title.is_empty()).map_or(it.name.clone(), |c| c.title.clone()),
                code: it.code.clone(),
                version: it.version.clone(),
                is_archive: it.is_archive,
                exists: exists(&it.path),
                size: it.size,
                modified: it.modified.map(date_str),
                saves: it.saves.as_ref().map(|s| SavesView {
                    count: s.count,
                    bytes: s.bytes,
                    latest: s.latest.map(date_str),
                }),
                as_info: a.map(|a| AsView {
                    found: a.found,
                    kind: a.kind.clone(),
                    cmp: a.cmp.clone(),
                    latest: a.version.clone(),
                    patch: a.patch,
                    url: a.url.clone(),
                }),
                cover,
                mark: note(|n| &n.mark),
                memo: note(|n| &n.memo),
                exe: note(|n| &n.exe),
            }
        })
        .collect()
}

// ---------- 5. 名前を変えた・消したあと ----------
// 名前の変更（とその取り消し）・重なった作品の削除・新しい版の取り込みのあと、目録と記録を直す。
// 次に「調べ直す」まで、ライブラリに古いパスが残ったり、印・メモが別の行に離れたりしないように。ディスクには触らない

/// 鍵 from の記録を to へまとめ、from を消す。to にもあれば:
///   印・exe は to を先に（なければ from）。メモは違えば「to / from」（500 字を超えるなら to だけ）
///   変えた日時は新しいほう
pub fn merge_note(notes: &mut Notes, from: &str, to: &str) {
    if from.is_empty() || to.is_empty() || ci_eq(from, to) || !notes.contains(from) {
        return;
    }
    let Some(f) = notes.remove(from) else { return };
    let Some(t) = notes.get(to).cloned() else {
        notes.set(to, f);
        return;
    };
    let later = |a: &str, b: &str| if a >= b { a.to_string() } else { b.to_string() };
    let memo = if t.memo.is_empty() {
        f.memo.clone()
    } else if f.memo.is_empty() || ci_eq(&f.memo, &t.memo) {
        t.memo.clone()
    } else {
        let j = format!("{} / {}", t.memo, f.memo);
        if j.encode_utf16().count() > MEMO_MAX { t.memo.clone() } else { j }
    };
    notes.set(
        to,
        Note {
            mark: if t.mark.is_empty() { f.mark.clone() } else { t.mark.clone() },
            memo,
            exe: if t.exe.is_empty() { f.exe.clone() } else { t.exe.clone() },
            at: later(&t.at, &f.at),
        },
    );
}

/// path が base そのものか、その中か（大文字小文字は見ない）。当たれば新しい根 new_base に付け替えたパス
pub fn convert_under_path(path: &str, base: &str, new_base: &str) -> Option<String> {
    if ci_eq(path, base) {
        return Some(new_base.to_string());
    }
    strip_prefix_ci(path, &format!("{base}{SEP}")).map(|rest| format!("{new_base}{SEP}{rest}"))
}

pub fn key_set(c: &Catalog) -> HashSet<String> {
    c.items.iter().map(|i| ci_key(&library_key(&i.code, &i.path))).collect()
}

/// 名前を変えた: moves は (古いパス, 新しいパス) の並び（変えた順。取り消しなら戻した順）。
///   そのもの → パス・名前・版・番号を新しい名前から。番号は名前から読む。名前になければ、前の番号は名前から読んだものでないときだけ保つ
///   その中の作品 → パスだけ付け替える
///   鍵が変わった作品の記録は新しい鍵へ移す（同じ鍵の作品がまだ目録にあれば動かさない）
/// 戻り値: 目録が変わったか
pub fn move_paths(c: &mut Catalog, notes: Option<&mut Notes>, moves: &[(String, String)]) -> bool {
    let mut changed = false;
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (old, new) in moves {
        let (old, new) = (old.trim_end_matches(SEP), new.trim_end_matches(SEP));
        if old.is_empty() || new.is_empty() {
            continue;
        }
        for it in &mut c.items {
            let Some(np) = convert_under_path(&it.path, old, new) else {
                continue;
            };
            let old_key = library_key(&it.code, &it.path);
            if ci_eq(&np, new) {
                // 新しい版を取り込んだとき（アーカイブ → 展開したフォルダ）は、フォルダとして扱う
                if it.is_archive && Path::new(&np).is_dir() {
                    it.is_archive = false;
                }
                let l = leaf(&np).to_string();
                let name = if it.is_archive { name_without_ext(&l) } else { l };
                let name_code = find_code(&it.name).unwrap_or_default();
                let code = match find_code(&name) {
                    Some(c) => c,
                    None if !it.code.is_empty() && !ci_eq(&upper_invariant(&it.code), &name_code) => it.code.clone(),
                    None => String::new(),
                };
                it.version = folder_version(&name);
                it.name = name;
                it.code = code;
            }
            it.path = np;
            changed = true;
            let new_key = library_key(&it.code, &it.path);
            if !ci_eq(&old_key, &new_key) {
                pairs.push((old_key, new_key));
            }
        }
    }
    if let Some(notes) = notes
        && !pairs.is_empty()
    {
        let used = key_set(c);
        for (from, to) in &pairs {
            if !used.contains(&ci_key(from)) {
                merge_note(notes, from, to);
            }
        }
    }
    changed
}

/// 重なった作品を消した: removed は (消したパス, 残したパス) の並び。
///   消したもの（とその中の作品）を目録から外す。その鍵を使う作品がもうなければ、記録を残したほうの鍵へまとめる
///   残したほうの鍵は目録の行から。目録になければ、残したパス（名前に番号があれば番号）から
/// 戻り値: 目録が変わったか
pub fn remove_paths(c: &mut Catalog, mut notes: Option<&mut Notes>, removed: &[(String, String)]) -> bool {
    let mut changed = false;
    for (del, kept) in removed {
        let (del, kept) = (del.trim_end_matches(SEP), kept.trim_end_matches(SEP));
        if del.is_empty() {
            continue;
        }
        let mut gone: Vec<String> = Vec::new();
        c.items.retain(|it| {
            if convert_under_path(&it.path, del, del).is_some() {
                gone.push(library_key(&it.code, &it.path));
                false
            } else {
                true
            }
        });
        if gone.is_empty() {
            continue;
        }
        changed = true;
        let Some(notes) = notes.as_deref_mut().filter(|_| !kept.is_empty()) else {
            continue;
        };
        let kept_key = match c.items.iter().find(|i| ci_eq(&i.path, kept)) {
            Some(ki) => library_key(&ki.code, &ki.path),
            None => library_key(&find_code(leaf(kept)).unwrap_or_default(), kept),
        };
        let used = key_set(c);
        // Select-Object -Unique（大文字小文字を区別する）
        let mut seen: Vec<&String> = Vec::new();
        for k in &gone {
            if seen.contains(&k) {
                continue;
            }
            seen.push(k);
            if !used.contains(&ci_key(k)) {
                merge_note(notes, k, &kept_key);
            }
        }
    }
    changed
}

/// Ludifolio の外（エクスプローラーなど）で消した・動かした作品を目録から外す。
/// 作品のあるゲームフォルダは開けるのに、その作品だけ見つからないものを外す。
/// ゲームフォルダごと見つからないときや、ゲームフォルダの外のものは外さない。記録はそのまま。戻り値: 外した数
pub fn remove_gone(c: &mut Catalog, game_dirs: &[String]) -> usize {
    let bases: Vec<String> = game_dirs
        .iter()
        .filter(|d| !d.is_empty())
        .filter_map(|d| fsx::full_path(d))
        .map(|b| b.trim_end_matches(SEP).to_string())
        .filter(|b| Path::new(b).is_dir())
        .map(|b| format!("{b}{SEP}"))
        .collect();
    if bases.is_empty() {
        return 0;
    }
    let before = c.items.len();
    c.items
        .retain(|it| !(bases.iter().any(|b| strip_prefix_ci(&it.path, b).is_some()) && !exists(&it.path)));
    before - c.items.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playtime;
    use crate::testutil::{temp_dir, win};

    fn item(path: &str, name: &str, code: &str) -> Item {
        Item {
            path: path.into(),
            name: name.into(),
            code: code.into(),
            version: folder_version(name),
            is_archive: false,
            size: -1,
            modified: None,
            saves: None,
        }
    }

    fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn keys_and_notes() {
        assert_eq!(library_key("rj01000001", r"C:\x"), "RJ01000001");
        assert_eq!(library_key("", &win(r"C:\ゲーム\作品A\")), win(r"path:c:\ゲーム\作品a"));
        let mut n = Notes::default();
        set_note(&mut n, "RJ01000001", " playing ", "1 行目\r\n2 行目 ").unwrap();
        let one = n.get("rj01000001").unwrap().clone();
        assert_eq!((one.mark.as_str(), one.memo.as_str()), ("playing", "1 行目 2 行目"));
        assert_eq!(set_note(&mut n, "RJ01000001", "nope", "").unwrap_err(), "知らない印です（nope）。");
        assert_eq!(
            set_note(&mut n, "RJ01000001", "", &"あ".repeat(501)).unwrap_err(),
            "メモは 500 字までです（今 501 字）。"
        );
        set_note(&mut n, "RJ01000001", "", "").unwrap();
        assert!(n.is_empty());
        // 起動する exe があれば消さない
        set_exe(&mut n, "RJ01000002", "Game.exe");
        set_note(&mut n, "RJ01000002", "", "").unwrap();
        assert_eq!(n.get("RJ01000002").unwrap().exe, "Game.exe");
    }

    #[test]
    fn files_round_trip_and_broken() {
        let d = temp_dir("library-files");
        let cp = d.join("owned-library.json");
        let mut it = item(r"C:\g\作品 v1.0", "作品 v1.0", "RJ01000001");
        it.size = 1234;
        it.modified = NaiveDateTime::parse_from_str("2026-12-01T10:00:00", DATE_FORMAT).ok();
        it.saves = Some(ItemSaves {
            count: 2,
            bytes: 10,
            latest: None,
        });
        let cat = Catalog {
            scanned_at: Some("2026-12-02T00:00:00".into()),
            missing_dirs: vec![r"D:\ない".into()],
            unreadable_dirs: vec![],
            items: vec![it],
        };
        save_catalog(&cp, &cat).unwrap();
        assert_eq!(read_catalog(&cp), cat);
        std::fs::write(&cp, "{ 壊れた").unwrap();
        assert_eq!(read_catalog(&cp), Catalog::default());
        let np = d.join("sub").join("owned-library-notes.json");
        let mut n = Notes::default();
        n.set(
            "RJ01000001",
            Note {
                mark: "later".into(),
                ..Note::default()
            },
        );
        save_notes(&np, &n).unwrap();
        assert_eq!(read_notes(&np).get("RJ01000001"), n.get("RJ01000001"));
        // 前の版の遊んだ時間は読まず、次に書くときに消す（遊んだ時間だけだったものは記録ごと消す）
        std::fs::write(
            &np,
            r#"{"items":{"a":{"playSeconds":12,"playCount":1,"lastPlayed":"2026-01-01T00:00:00","mark":"later"},"b":{"playSeconds":30,"playCount":2}}}"#,
        )
        .unwrap();
        let n = read_notes(&np);
        assert_eq!(n.get("A").map(|a| a.mark.as_str()), Some("later"));
        save_notes(&np, &n).unwrap();
        let text = std::fs::read_to_string(&np).unwrap();
        assert!(
            !text.contains("playSeconds") && !text.contains("lastPlayed") && !text.contains("playCount"),
            "{text}"
        );
        assert!(read_notes(&np).get("b").is_none());
    }

    #[test]
    fn merge() {
        let mut n = Notes::default();
        let note = |mark: &str, memo: &str, at: &str| Note {
            mark: mark.into(),
            memo: memo.into(),
            at: at.into(),
            ..Note::default()
        };
        n.set("path:a", note("playing", "序盤", "2026-01-01T00:00:00"));
        n.set("RJ01000001", note("", "メモ", "2026-02-01T00:00:00"));
        merge_note(&mut n, "path:a", "RJ01000001");
        let m = n.get("RJ01000001").unwrap();
        assert_eq!(m.mark, "playing");
        assert_eq!(m.memo, "メモ / 序盤");
        assert_eq!(m.at, "2026-02-01T00:00:00");
        assert!(!n.contains("path:a"));
        // to になければ移すだけ
        merge_note(&mut n, "RJ01000001", "RJ01000002");
        assert!(n.contains("RJ01000002") && !n.contains("RJ01000001"));
    }

    #[test]
    fn moves() {
        let g = &win(r"C:\ゲーム");
        let mut c = Catalog {
            items: vec![
                item(&format!("{g}{SEP}番号のない作品A"), "番号のない作品A", ""),
                item(&format!("{g}{SEP}ブックマークで分かる村"), "ブックマークで分かる村", "RJ01000050"),
                item(&format!("{g}{SEP}サークル{SEP}作品B"), "作品B", ""),
            ],
            ..Catalog::default()
        };
        let mut n = Notes::default();
        set_note(
            &mut n,
            &format!("path:{}{SEP}番号のない作品a", lower_invariant(g)),
            "playing",
            "序盤",
        )
        .unwrap();
        // 名前に番号が入ると、番号の鍵へ記録が移る
        assert!(move_paths(
            &mut c,
            Some(&mut n),
            &pairs(&[(&format!("{g}{SEP}番号のない作品A"), &format!("{g}{SEP}RJ01000020 架空の作品A v1.0"))])
        ));
        assert_eq!(c.items[0].code, "RJ01000020");
        assert_eq!(c.items[0].version, "1.0");
        assert_eq!(n.get("RJ01000020").unwrap().memo, "序盤");
        // 戻すと番号がなくなり、記録もパスの鍵へ戻る
        move_paths(
            &mut c,
            Some(&mut n),
            &pairs(&[(&format!("{g}{SEP}RJ01000020 架空の作品A v1.0"), &format!("{g}{SEP}番号のない作品A"))]),
        );
        assert_eq!(c.items[0].code, "");
        assert!(n.contains(&format!("path:{}{SEP}番号のない作品a", lower_invariant(g))));
        // ブックマーク由来の番号は保つ
        move_paths(
            &mut c,
            None,
            &pairs(&[(&format!("{g}{SEP}ブックマークで分かる村"), &format!("{g}{SEP}村 v2.0"))]),
        );
        assert_eq!(c.items[1].code, "RJ01000050");
        // フォルダの中の作品は、パスだけ付け替える
        move_paths(
            &mut c,
            None,
            &pairs(&[(&format!("{g}{SEP}サークル"), &format!("{g}{SEP}サークル2"))]),
        );
        assert_eq!(c.items[2].path, format!("{g}{SEP}サークル2{SEP}作品B"));
        assert_eq!(c.items[2].name, "作品B");
        assert!(!move_paths(
            &mut c,
            None,
            &pairs(&[(&format!("{g}{SEP}ない"), &format!("{g}{SEP}ないX"))])
        ));
    }

    #[test]
    fn removes_and_gone() {
        // ゲームフォルダは長い名前に直して比べる（.NET の GetFullPath と同じ）ので、短い名前の一時フォルダ（CI）でも長い名前で作る
        let d = crate::testutil::long_temp_dir("library-gone");
        let g = d.to_string_lossy().into_owned();
        std::fs::create_dir_all(d.join("残る作品")).unwrap();
        let mut c = Catalog {
            items: vec![
                item(&format!("{g}{SEP}古い名前"), "古い名前", ""),
                item(&format!("{g}{SEP}残る作品"), "残る作品", ""),
                item(r"Z:\外\作品", "作品", ""),
            ],
            ..Catalog::default()
        };
        let mut n = Notes::default();
        set_note(&mut n, &library_key("", &format!("{g}{SEP}古い名前")), "later", "").unwrap();
        assert!(remove_paths(
            &mut c,
            Some(&mut n),
            &pairs(&[(&format!("{g}{SEP}古い名前"), &format!("{g}{SEP}RJ01000040 新しい名前"))])
        ));
        assert_eq!(c.items.len(), 2);
        assert_eq!(n.get("RJ01000040").unwrap().mark, "later");
        assert!(!remove_paths(&mut c, None, &pairs(&[(&format!("{g}{SEP}ない"), "")])));
        // ゲームフォルダの中で見つからないものだけ外す（外のもの・ゲームフォルダごとないものは残す）
        c.items.push(item(&format!("{g}{SEP}消えた作品"), "消えた作品", ""));
        assert_eq!(remove_gone(&mut c, std::slice::from_ref(&g)), 1);
        assert_eq!(c.items.len(), 2);
        assert_eq!(remove_gone(&mut c, &[r"Z:\ないゲームフォルダ".into()]), 0);
    }

    #[test]
    fn exes_and_launch_target() {
        let d = temp_dir("library-exes");
        let w = d.join("作品");
        let sub = w.join("中");
        std::fs::create_dir_all(&sub).unwrap();
        for f in ["Game.exe", "unins000.exe", "Config.exe", "UnityCrashHandler64.exe"] {
            std::fs::write(sub.join(f), "x").unwrap();
        }
        let p = w.to_string_lossy().into_owned();
        assert_eq!(game_exes(&p), vec![win(r"中\Config.exe"), win(r"中\Game.exe")]);
        let t = resolve_launch_target(&p, "", "").unwrap();
        assert_eq!((t.file, t.choose.len()), (None, 2));
        let t = resolve_launch_target(&p, "", &win(r"中\game.exe")).unwrap();
        assert_eq!(t.rel, win(r"中\Game.exe"));
        assert_eq!(t.dir, sub.to_string_lossy());
        assert!(resolve_launch_target(&p, &win(r"中\unins000.exe"), "").is_err());
        assert!(resolve_launch_target(&d.join("ない").to_string_lossy(), "", "").is_err());
    }

    #[test]
    fn dtos_with_sessions_and_covers() {
        let it = item(r"C:\g\[RJ01000060] 館", "[RJ01000060] 館", "RJ01000060");
        let n = Notes::default();
        let mut covers = CoverIndex::default();
        covers.set(
            "RJ01000060",
            covers::CoverEntry {
                title: "館（DLsite）".into(),
                file: "RJ01000060.jpg".into(),
                missing: false,
                at: "2026-12-01T10:00:00".into(),
            },
        );
        let mut s = Sessions::new();
        playtime::add_session(&mut s, "RJ01000060", r"C:\g\[RJ01000060] 館", 0, None, Local::now());
        let v = &library_dtos(&[it], None, &n, &covers, &s)[0];
        assert_eq!(v.title, "館（DLsite）");
        assert_eq!(v.cover.as_deref(), Some("/covers/RJ01000060.jpg?v=2026-12-01T10%3A00%3A00"));
        assert!(v.playing);
        assert!(!v.exists);
        // 画面に渡す JSON の形（as は null。遊んだ秒数は付けない）
        let d = serde_json::to_value(v).unwrap();
        assert_eq!(d.get("playSeconds"), None);
        assert_eq!(d["as"], Value::Null);
        assert_eq!(d["isArchive"], false);
    }
}
