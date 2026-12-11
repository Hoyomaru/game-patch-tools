// ライブラリ（持っている作品の一覧・起動・表紙・印とメモ・遊んだ時間）。owned-library.ps1 の目録・印とメモ・起動・画面に渡す形・
// 名前を変えた・消したあとの書き換えと、owned-web-library.ps1 の道順。
// 目録は owned-library.json、印とメモと起動する exe と遊んだ記録は owned-library-notes.json、表紙は covers\ に置く

use crate::covers::{self, CoverFetch, CoverIndex};
use crate::dedupe::{self, game_root};
use crate::fsx;
use crate::identify::work_units;
use crate::jobs::{JobError, Payload};
use crate::owned::{Candidates, leaf};
use crate::patterns;
use crate::playtime::{self, Sessions};
use crate::rename::{parent, strip_prefix_ci};
use crate::server::{ApiError, ApiResult, App, Req};
use crate::settings::{self, read_json};
use crate::title::{ci_eq, ci_is_match, ci_key, find_code, lower_invariant, upper_invariant};
use crate::updates::{self, AsInfo, body_text, folder_version};
use crate::values::{get_ci, items, ps_string, truthy};
use chrono::{DateTime, Local, NaiveDateTime};
use fancy_regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

const DATE_FORMAT: &str = "%Y-%m-%dT%H:%M:%S";

fn date_text(d: Option<NaiveDateTime>) -> Value {
    d.map_or(Value::Null, |d| json!(d.format(DATE_FORMAT).to_string()))
}

fn now_text() -> String {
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
        let k = ci_key(o.path.trim_end_matches('\\'));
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
                let p = ci_key(u.path.trim_end_matches('\\'));
                let under = format!("{p}\\");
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
    format!("path:{}", lower_invariant(path.trim_end_matches('\\')))
}

/// 作品ごとの記録（印・メモ・起動する exe・変えた日時・遊んだ秒数の合計・最後に遊んだ日時・遊んだ回数）
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Note {
    pub mark: String,
    pub memo: String,
    pub exe: String,
    pub at: String,
    pub play_seconds: i64,
    pub last_played: String,
    pub play_count: i64,
}

impl Note {
    /// 印・メモ・exe・遊んだ記録のどれかがあるか（なければ記録から消す）
    pub fn used(&self) -> bool {
        !self.mark.is_empty() || !self.memo.is_empty() || !self.exe.is_empty() || self.play_seconds > 0 || self.play_count > 0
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
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// 正の整数（[long]::TryParse で読めて 0 より大きいもの）。ほかは 0
fn positive(v: &Value) -> i64 {
    if v.is_null() {
        return 0;
    }
    ps_string(v).parse::<i64>().ok().filter(|n| *n > 0).unwrap_or(0)
}

fn note_of(v: &Value) -> Note {
    let f = |name: &str| v.as_object().and_then(|o| get_ci(o, name)).cloned().unwrap_or(Value::Null);
    Note {
        mark: ps_string(&f("mark")),
        memo: ps_string(&f("memo")),
        exe: ps_string(&f("exe")),
        at: ps_string(&f("at")),
        play_seconds: positive(&f("playSeconds")),
        last_played: ps_string(&f("lastPlayed")),
        play_count: positive(&f("playCount")).min(i64::from(i32::MAX)),
    }
}

/// owned-library-notes.json（形: { items: { 鍵: { mark; memo; exe; at; playSeconds; lastPlayed; playCount } } }）。
/// ないときは空。壊れていたら横に写して空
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
    let mut list: Vec<&(String, Note)> = notes.items.values().collect();
    list.sort_by(|a, b| ci_key(&a.0).cmp(&ci_key(&b.0)).then_with(|| a.0.cmp(&b.0)));
    let mut items = Map::new();
    for (k, n) in list {
        items.insert(
            k.clone(),
            json!({
                "mark": n.mark, "memo": n.memo, "exe": n.exe, "at": n.at,
                "playSeconds": n.play_seconds, "lastPlayed": n.last_played, "playCount": n.play_count,
            }),
        );
    }
    let text = serde_json::to_string_pretty(&json!({ "items": items })).map_err(std::io::Error::other)?;
    fsx::write_text_safely(path, &text)
}

static NEWLINES_RE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"[\r\n]+").unwrap());

/// 印（MARKS の鍵か空）と 1 行のメモ（改行は空白に、前後の空白は取る、500 字まで）を付ける。
/// 全部空になり、起動する exe も遊んだ記録もなければ消す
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

/// 起動する exe（作品のフォルダからの相対パス）を覚える。印・メモ・遊んだ記録はそのまま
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
    let base = path.trim_end_matches('\\');
    let rt = root.trim_end_matches('\\');
    let prefix = match rt.get(base.len() + 1..) {
        Some(rest) if rt.len() > base.len() => format!("{rest}\\"),
        _ => String::new(),
    };
    let mut names: Vec<String> = crate::winsys::find_names(&root, "*.exe", false)
        .into_iter()
        .filter(|n| !ci_is_match(&NOT_GAME_EXE_RE, n))
        .collect();
    // Sort-Object（国の設定の並び。大文字小文字を区別しない）
    names.sort_by(|a, b| crate::winsys::compare_culture_ignore_case(a, b));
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
    let file = format!("{}\\{pick}", path.trim_end_matches('\\'));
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

/// 目録の行に、AS の結果・印とメモ・表紙・遊んだ記録を付ける。あるかないかもここで確かめる。
/// sessions（数えている途中のもの）の分も足し、playing を真にする
pub fn library_dtos(items: &[Item], info: Option<&AsInfo>, notes: &Notes, covers: &CoverIndex, sessions: &Sessions) -> Vec<Value> {
    items
        .iter()
        .map(|it| {
            let key = library_key(&it.code, &it.path);
            let n = notes.get(&key);
            let ses = sessions.get(&key);
            let play_seconds = n.map_or(0, |n| n.play_seconds) + ses.map_or(0, |s| s.pending.floor() as i64);
            let play_count = n.map_or(0, |n| n.play_count) + i64::from(ses.is_some_and(|s| !s.counted));
            let last_played = match (ses, n) {
                (Some(s), _) => json!(s.last_seen.format(DATE_FORMAT).to_string()),
                (None, Some(n)) if !n.last_played.is_empty() => json!(n.last_played),
                _ => Value::Null,
            };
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
            json!({
                "key": key, "path": it.path, "name": it.name,
                "title": c.filter(|c| !c.title.is_empty()).map_or(it.name.clone(), |c| c.title.clone()),
                "code": it.code, "version": it.version, "isArchive": it.is_archive,
                "exists": exists(&it.path), "size": it.size, "modified": date_text(it.modified),
                "saves": it.saves.as_ref().map(|s| json!({ "count": s.count, "bytes": s.bytes, "latest": date_text(s.latest) })),
                "as": a.map(|a| json!({ "found": a.found, "kind": a.kind, "cmp": a.cmp, "latest": a.version, "patch": a.patch, "url": a.url })),
                "cover": cover,
                "mark": n.map_or("", |n| n.mark.as_str()), "memo": n.map_or("", |n| n.memo.as_str()),
                "exe": n.map_or("", |n| n.exe.as_str()),
                "playSeconds": play_seconds, "playCount": play_count, "lastPlayed": last_played, "playing": ses.is_some(),
            })
        })
        .collect()
}

// ---------- 5. 名前を変えた・消したあと ----------
// 名前の変更（とその取り消し）・重なった作品の削除・新しい版の取り込みのあと、目録と記録を直す。
// 次に「調べ直す」まで、ライブラリに古いパスが残ったり、印・メモ・遊んだ時間が別の行に離れたりしないように。ディスクには触らない

/// 鍵 from の記録を to へまとめ、from を消す。to にもあれば:
///   印・exe は to を先に（なければ from）。メモは違えば「to / from」（500 字を超えるなら to だけ）
///   遊んだ秒数・回数は足す。最後に遊んだ日・変えた日時は新しいほう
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
            play_seconds: t.play_seconds + f.play_seconds,
            last_played: later(&t.last_played, &f.last_played),
            play_count: t.play_count + f.play_count,
        },
    );
}

/// path が base そのものか、その中か（大文字小文字は見ない）。当たれば新しい根 new_base に付け替えたパス
pub fn convert_under_path(path: &str, base: &str, new_base: &str) -> Option<String> {
    if ci_eq(path, base) {
        return Some(new_base.to_string());
    }
    strip_prefix_ci(path, &format!("{base}\\")).map(|rest| format!("{new_base}\\{rest}"))
}

fn key_set(c: &Catalog) -> HashSet<String> {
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
        let (old, new) = (old.trim_end_matches('\\'), new.trim_end_matches('\\'));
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
        let (del, kept) = (del.trim_end_matches('\\'), kept.trim_end_matches('\\'));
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

/// 所持チェックの外（エクスプローラーなど）で消した・動かした作品を目録から外す。
/// 作品のあるゲームフォルダは開けるのに、その作品だけ見つからないものを外す。
/// ゲームフォルダごと見つからないときや、ゲームフォルダの外のものは外さない。記録はそのまま。戻り値: 外した数
pub fn remove_gone(c: &mut Catalog, game_dirs: &[String]) -> usize {
    let bases: Vec<String> = game_dirs
        .iter()
        .filter(|d| !d.is_empty())
        .filter_map(|d| fsx::full_path(d))
        .map(|b| b.trim_end_matches('\\').to_string())
        .filter(|b| Path::new(b).is_dir())
        .map(|b| format!("{b}\\"))
        .collect();
    if bases.is_empty() {
        return 0;
    }
    let before = c.items.len();
    c.items
        .retain(|it| !(bases.iter().any(|b| strip_prefix_ci(&it.path, b).is_some()) && !exists(&it.path)));
    before - c.items.len()
}

/// 名前を変えた（戻した）・重なった作品を消した・新しい版を取り込んだあと、目録と記録を直す（owned-web-library.ps1 の
/// Update-LibraryAfterChanges）。rescan は大きさとセーブを数え直すパス。目録がまだなければ何もしない。
/// 失敗しても元の処理は止めず、記録（owned-web-error.log）にだけ書く
pub fn update_after_changes(app: &App, moves: &[(String, String)], removed: &[(String, String)], rescan: &[String]) {
    if let Err(e) = try_update_after_changes(app, moves, removed, rescan) {
        app.log(&format!("ライブラリの目録を直せませんでした（「調べ直す」で直ります）\n{e}"));
    }
}

fn try_update_after_changes(app: &App, moves: &[(String, String)], removed: &[(String, String)], rescan: &[String]) -> Result<(), String> {
    let (cat_path, notes_path) = (&app.paths.library, &app.paths.library_notes);
    if !cat_path.exists() {
        return Ok(());
    }
    let mut cat = read_catalog(cat_path);
    let mut notes = read_notes(notes_path);
    let moved = move_paths(&mut cat, Some(&mut notes), moves);
    let removed = remove_paths(&mut cat, Some(&mut notes), removed);
    let mut scan: Vec<&mut Item> = cat
        .items
        .iter_mut()
        .filter(|i| rescan.iter().any(|r| !r.is_empty() && ci_eq(r.trim_end_matches('\\'), &i.path)))
        .collect();
    let scanned = !scan.is_empty();
    if scanned {
        set_scans(&mut scan);
    }
    // 記録が先（ディスクはもう新しい名前なので、目録を書けなくても、集め直せば記録の鍵と合う）
    if moved || removed {
        save_notes(notes_path, &notes).map_err(|e| format!("owned-library-notes.json を書けません: {}", fsx::error_text(&e)))?;
    }
    if moved || removed || scanned {
        save_catalog(cat_path, &cat).map_err(|e| format!("owned-library.json を書けません: {}", fsx::error_text(&e)))?;
    }
    Ok(())
}

// ---------- 6. 道順 ----------

/// 集めた目録（裏の処理から後始末へ）
struct CollectOutput {
    items: Vec<Item>,
    missing: Vec<String>,
    unreadable: Vec<String>,
}

fn post_collect(app: &App, _: &Req) -> ApiResult {
    let s = settings::current(app)?;
    if s.game_dirs.is_empty() {
        return Err(ApiError::User("設定で「ゲームフォルダ」を足してください。".into()));
    }
    let reuse = crate::check::cached_candidates(app, &s);
    let links_path = app.paths.links.clone();
    let backup_dir = app.paths.backups.clone();
    let id = app
        .jobs
        .start(
            "library-collect",
            Box::new(move |ctx| {
                ctx.message("ゲームフォルダを調べています…");
                let missing: Vec<String> = s.game_dirs.iter().filter(|d| !Path::new(d).exists()).cloned().collect();
                let (cands, bad) = match reuse {
                    Some(c) => (c, Vec::new()),
                    None => {
                        let (c, bad) = crate::owned::game_candidates(&s.game_dirs, s.depth)?;
                        (std::sync::Arc::new(c), bad)
                    }
                };
                ctx.check_cancel()?;
                ctx.message("作品を見分けています…");
                // ブックマークで「持っている」になった作品の番号（名前に番号のない作品に付ける）。読めなくても、名前の番号で作る
                let links = crate::owned::read_links(&links_path);
                let owned =
                    updates::owned_works(&s.sources, &s.bookmark_folder, &backup_dir, &cands, s.threshold, &links).unwrap_or_default();
                let mut items = library_items(&cands, &s.game_dirs, &owned);
                ctx.message("大きさとセーブを数えています…");
                let total = items.len() as i64;
                ctx.progress(0, total);
                let mut done = 0;
                for chunk in items.chunks_mut(16) {
                    ctx.check_cancel()?;
                    let n = chunk.len();
                    let mut refs: Vec<&mut Item> = chunk.iter_mut().collect();
                    set_scans(&mut refs);
                    done += n as i64;
                    ctx.progress(done, total);
                }
                ctx.keep(CollectOutput {
                    items,
                    missing,
                    unreadable: bad,
                });
                Ok(Value::Null)
            }),
        )
        .map_err(ApiError::User)?;
    Ok(json!({ "id": id }).into())
}

fn finish_collect(app: &App, _: Value, payload: Option<Payload>) -> Result<Value, ApiError> {
    let out = payload
        .and_then(|p| p.0.downcast::<CollectOutput>().ok())
        .ok_or_else(|| ApiError::Bug("集めた目録がありません".into()))?;
    let cat = Catalog {
        scanned_at: Some(now_text()),
        missing_dirs: out.missing.clone(),
        unreadable_dirs: out.unreadable.clone(),
        items: out.items,
    };
    save_catalog(&app.paths.library, &cat)
        .map_err(|e| ApiError::Bug(format!("owned-library.json を書けません: {}", fsx::error_text(&e))))?;
    Ok(json!({ "count": cat.items.len(), "missingDirs": out.missing, "unreadableDirs": out.unreadable }))
}

fn get_library(app: &App, _: &Req) -> ApiResult {
    let mut cat = read_catalog(&app.paths.library);
    // 所持チェックの外で消した作品は、集め直さなくても一覧から外す（ゲームフォルダごと見つからないときは残す）
    let gone = settings::current(app)
        .map_err(|e| match e {
            ApiError::User(m) | ApiError::Bug(m) => m,
        })
        .and_then(|s| {
            if remove_gone(&mut cat, &s.game_dirs) > 0 {
                save_catalog(&app.paths.library, &cat).map_err(|e| fsx::error_text(&e))?;
            }
            Ok(())
        });
    if let Err(e) = gone {
        app.log(&format!("見つからない作品を目録から外せませんでした\n{e}"));
    }
    let st = updates::read_now(app);
    let info = (st.received_at.is_some() && !st.head.is_empty())
        .then(|| updates::from_as_rows(&st.head, &st.rows).ok())
        .flatten();
    let notes = read_notes(&app.paths.library_notes);
    let covers = covers::read_cover_index(&app.paths.covers);
    let marks: Vec<Value> = MARKS.iter().map(|(v, l)| json!({ "value": v, "label": l })).collect();
    let items = library_dtos(&cat.items, info.as_ref(), &notes, &covers, &app.play().sessions);
    Ok(json!({
        "scannedAt": cat.scanned_at, "missingDirs": cat.missing_dirs, "unreadableDirs": cat.unreadable_dirs,
        "asReceivedAt": st.received_at, "marks": marks, "items": items,
    })
    .into())
}

fn put_note(app: &App, req: &Req) -> ApiResult {
    let key = body_text(req, "key");
    let known = key_set(&read_catalog(&app.paths.library));
    if key.is_empty() || !known.contains(&ci_key(&key)) {
        return Err(ApiError::User("その作品はライブラリにありません。集め直してください。".into()));
    }
    let mut notes = read_notes(&app.paths.library_notes);
    set_note(&mut notes, &key, &body_text(req, "mark"), &body_text(req, "memo")).map_err(ApiError::User)?;
    save_notes(&app.paths.library_notes, &notes)
        .map_err(|e| ApiError::Bug(format!("owned-library-notes.json を書けません: {}", fsx::error_text(&e))))?;
    Ok(json!({ "ok": true }).into())
}

/// テスト用（-FakeLaunch）：起動せずに fake-launch.txt に書く（Add-Content -Encoding UTF8 と同じく、新しいファイルは BOM 付き）
fn write_fake_launch(app: &App, file: &str) -> std::io::Result<()> {
    use std::io::Write;
    let p = app.paths.data_dir.join("fake-launch.txt");
    let new = !p.exists();
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p)?;
    if new {
        f.write_all(b"\xEF\xBB\xBF")?;
    }
    f.write_all(format!("{file}\r\n").as_bytes())
}

/// テスト用：ランチャー型のゲームの代わり。powershell（ランチャー）が ping（秒数ほど動く）を起動してすぐ終わる
fn start_fake_launcher(seconds: u64) -> std::io::Result<(u32, Option<DateTime<Local>>)> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let child = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Start-Process ping.exe -ArgumentList '-n','{}','127.0.0.1' -WindowStyle Hidden",
                seconds + 1
            ),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let pid = child.id();
    Ok((pid, crate::winsys::process_created(pid)))
}

// 起動するのは、作品の中でサーバーが見つけた exe だけ（画面から任意のパスは起動させない）。
// 2 つ以上あって決まらなければ choose で一覧を返し、画面で選んだものを覚える
fn post_launch(app: &App, req: &Req) -> ApiResult {
    let path = body_text(req, "path");
    let s = settings::current(app)?;
    if !fsx::path_under_dirs(&path, &s.game_dirs) {
        return Err(ApiError::User("ゲームフォルダの中の作品だけ起動できます。".into()));
    }
    if !Path::new(&path).is_dir() {
        return Err(ApiError::User(
            "フォルダの作品だけ起動できます（アーカイブは展開してから）。".into(),
        ));
    }
    let p = path.trim_end_matches('\\');
    let cat = read_catalog(&app.paths.library);
    let code = cat
        .items
        .iter()
        .find(|i| ci_eq(i.path.trim_end_matches('\\'), p))
        .map(|i| i.code.clone())
        .unwrap_or_default();
    let key = library_key(&code, &path);
    let mut notes = read_notes(&app.paths.library_notes);
    let saved = notes.get(&key).map(|n| n.exe.clone()).unwrap_or_default();
    let chosen = body_text(req, "exe");
    let t = resolve_launch_target(&path, &chosen, &saved).map_err(ApiError::User)?;
    let Some(file) = t.file.clone() else {
        return Ok(json!({ "launched": false, "choose": t.choose }).into());
    };
    // 起動したプロセス（分からなければ None）と、遊んだ時間を数えるか
    let (proc_info, track) = if app.args.fake_launch {
        write_fake_launch(app, &file).map_err(|e| ApiError::Bug(format!("fake-launch.txt を書けません: {e}")))?;
        if app.args.fake_play_seconds > 0 {
            let p = start_fake_launcher(app.args.fake_play_seconds).map_err(|e| ApiError::Bug(e.to_string()))?;
            (Some(p), true)
        } else {
            (None, false)
        }
    } else {
        (crate::winsys::shell_launch(&file, &t.dir).map_err(ApiError::Bug)?, true)
    };
    // 遊んだ時間を数え始める。起動したプロセスが分からなくても、作品のフォルダの中の exe で見る
    if track {
        let (pid, created) = proc_info.unwrap_or((0, None));
        playtime::add_session(&mut app.play().sessions, &key, &path, pid, created, Local::now());
    }
    if !chosen.is_empty() && !ci_eq(&t.rel, &saved) {
        set_exe(&mut notes, &key, &t.rel);
        save_notes(&app.paths.library_notes, &notes)
            .map_err(|e| ApiError::Bug(format!("owned-library-notes.json を書けません: {}", fsx::error_text(&e))))?;
    }
    Ok(json!({ "launched": true, "exe": t.rel }).into())
}

fn post_covers(app: &App, _: &Req) -> ApiResult {
    let cat = read_catalog(&app.paths.library);
    // Select-Object -Unique（大文字小文字を区別する）
    let mut codes: Vec<String> = Vec::new();
    for it in &cat.items {
        let k = covers::cover_key(&it.code, &it.name);
        if !k.is_empty() && !codes.contains(&k) {
            codes.push(k);
        }
    }
    if codes.is_empty() {
        return Err(ApiError::User(
            "表紙を取れる作品（RJ番号か、Steam などお店の番号のわかる作品）がありません。先に「集め直す」を押してください。".into(),
        ));
    }
    let fake: Option<String> = if app.args.fake_dlsite {
        let v = read_json(&app.paths.data_dir.join("fake-dlsite.json")).map_err(ApiError::Bug)?;
        let info = v.as_object().and_then(|o| get_ci(o, "info")).filter(|i| truthy(i));
        Some(info.map_or_else(|| "{}".to_string(), Value::to_string))
    } else {
        None
    };
    let dir = app.paths.covers.clone();
    let id = app
        .jobs
        .start(
            "library-covers",
            Box::new(move |ctx| {
                ctx.message("お店から表紙を取っています…");
                let (fetch, gap): (Box<dyn CoverFetch>, u64) = match fake {
                    Some(info) => (Box::new(covers::FakeFetch { info }), 0),
                    None => (Box::new(covers::NetFetch), 800),
                };
                let r = covers::update_covers(&codes, &dir, fetch.as_ref(), gap, Some(ctx))
                    .map_err(|e| JobError::Bug(format!("covers\\index.json を書けません: {}", fsx::error_text(&e))))?;
                ctx.check_cancel()?;
                Ok(json!({ "got": r.got, "missing": r.missing, "failed": r.failed, "error": r.error }))
            }),
        )
        .map_err(ApiError::User)?;
    Ok(json!({ "id": id }).into())
}

pub fn register(app: &mut App) {
    app.route("POST", "/api/library/collect", post_collect);
    app.finisher("library-collect", finish_collect);
    app.route("GET", "/api/library", get_library);
    app.route("PUT", "/api/library/note", put_note);
    app.route("POST", "/api/library/launch", post_launch);
    app.route("POST", "/api/library/covers", post_covers);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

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
    fn patterns_are_copied_from_powershell() {
        let lib = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../owned-library.ps1")).unwrap();
        assert!(
            lib.contains(&format!("'{}'", patterns::NOT_GAME_EXE)),
            "owned-library.ps1 の正規表現が変わりました。patterns.rs を作り直してください"
        );
    }

    #[test]
    fn keys_and_notes() {
        assert_eq!(library_key("rj01000001", r"C:\x"), "RJ01000001");
        assert_eq!(library_key("", r"C:\ゲーム\作品A\"), r"path:c:\ゲーム\作品a");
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
        // 遊んだ記録があれば消さない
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
                play_seconds: 12,
                play_count: 1,
                ..Note::default()
            },
        );
        save_notes(&np, &n).unwrap();
        assert_eq!(read_notes(&np).get("RJ01000001"), n.get("RJ01000001"));
        std::fs::write(&np, r#"{"items":{"a":{"playSeconds":"12.5","playCount":-3,"mark":null}}}"#).unwrap();
        let a = read_notes(&np).get("A").cloned().unwrap();
        assert_eq!((a.play_seconds, a.play_count, a.mark.as_str()), (0, 0, ""));
    }

    #[test]
    fn merge() {
        let mut n = Notes::default();
        let note = |mark: &str, memo: &str, secs: i64, last: &str| Note {
            mark: mark.into(),
            memo: memo.into(),
            play_seconds: secs,
            last_played: last.into(),
            play_count: 1,
            ..Note::default()
        };
        n.set("path:a", note("playing", "序盤", 10, "2026-01-01T00:00:00"));
        n.set("RJ01000001", note("", "メモ", 5, "2026-02-01T00:00:00"));
        merge_note(&mut n, "path:a", "RJ01000001");
        let m = n.get("RJ01000001").unwrap();
        assert_eq!(m.mark, "playing");
        assert_eq!(m.memo, "メモ / 序盤");
        assert_eq!((m.play_seconds, m.play_count), (15, 2));
        assert_eq!(m.last_played, "2026-02-01T00:00:00");
        assert!(!n.contains("path:a"));
        // to になければ移すだけ
        merge_note(&mut n, "RJ01000001", "RJ01000002");
        assert!(n.contains("RJ01000002") && !n.contains("RJ01000001"));
    }

    #[test]
    fn moves() {
        let g = r"C:\ゲーム";
        let mut c = Catalog {
            items: vec![
                item(&format!(r"{g}\番号のない作品A"), "番号のない作品A", ""),
                item(&format!(r"{g}\ブックマークで分かる村"), "ブックマークで分かる村", "RJ01000050"),
                item(&format!(r"{g}\サークル\作品B"), "作品B", ""),
            ],
            ..Catalog::default()
        };
        let mut n = Notes::default();
        set_note(&mut n, &format!(r"path:{}\番号のない作品a", lower_invariant(g)), "playing", "序盤").unwrap();
        // 名前に番号が入ると、番号の鍵へ記録が移る
        assert!(move_paths(
            &mut c,
            Some(&mut n),
            &pairs(&[(&format!(r"{g}\番号のない作品A"), &format!(r"{g}\RJ01000020 架空の作品A v1.0"))])
        ));
        assert_eq!(c.items[0].code, "RJ01000020");
        assert_eq!(c.items[0].version, "1.0");
        assert_eq!(n.get("RJ01000020").unwrap().memo, "序盤");
        // 戻すと番号がなくなり、記録もパスの鍵へ戻る
        move_paths(
            &mut c,
            Some(&mut n),
            &pairs(&[(&format!(r"{g}\RJ01000020 架空の作品A v1.0"), &format!(r"{g}\番号のない作品A"))]),
        );
        assert_eq!(c.items[0].code, "");
        assert!(n.contains(&format!(r"path:{}\番号のない作品a", lower_invariant(g))));
        // ブックマーク由来の番号は保つ
        move_paths(
            &mut c,
            None,
            &pairs(&[(&format!(r"{g}\ブックマークで分かる村"), &format!(r"{g}\村 v2.0"))]),
        );
        assert_eq!(c.items[1].code, "RJ01000050");
        // フォルダの中の作品は、パスだけ付け替える
        move_paths(&mut c, None, &pairs(&[(&format!(r"{g}\サークル"), &format!(r"{g}\サークル2"))]));
        assert_eq!(c.items[2].path, format!(r"{g}\サークル2\作品B"));
        assert_eq!(c.items[2].name, "作品B");
        assert!(!move_paths(
            &mut c,
            None,
            &pairs(&[(&format!(r"{g}\ない"), &format!(r"{g}\ないX"))])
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
                item(&format!(r"{g}\古い名前"), "古い名前", ""),
                item(&format!(r"{g}\残る作品"), "残る作品", ""),
                item(r"Z:\外\作品", "作品", ""),
            ],
            ..Catalog::default()
        };
        let mut n = Notes::default();
        set_note(&mut n, &library_key("", &format!(r"{g}\古い名前")), "later", "").unwrap();
        assert!(remove_paths(
            &mut c,
            Some(&mut n),
            &pairs(&[(&format!(r"{g}\古い名前"), &format!(r"{g}\RJ01000040 新しい名前"))])
        ));
        assert_eq!(c.items.len(), 2);
        assert_eq!(n.get("RJ01000040").unwrap().mark, "later");
        assert!(!remove_paths(&mut c, None, &pairs(&[(&format!(r"{g}\ない"), "")])));
        // ゲームフォルダの中で見つからないものだけ外す（外のもの・ゲームフォルダごとないものは残す）
        c.items.push(item(&format!(r"{g}\消えた作品"), "消えた作品", ""));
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
        assert_eq!(game_exes(&p), vec![r"中\Config.exe", r"中\Game.exe"]);
        let t = resolve_launch_target(&p, "", "").unwrap();
        assert_eq!((t.file, t.choose.len()), (None, 2));
        let t = resolve_launch_target(&p, "", r"中\game.exe").unwrap();
        assert_eq!(t.rel, r"中\Game.exe");
        assert_eq!(t.dir, sub.to_string_lossy());
        assert!(resolve_launch_target(&p, r"中\unins000.exe", "").is_err());
        assert!(resolve_launch_target(&d.join("ない").to_string_lossy(), "", "").is_err());
    }

    #[test]
    fn dtos_with_sessions_and_covers() {
        let it = item(r"C:\g\[RJ01000060] 館", "[RJ01000060] 館", "RJ01000060");
        let mut n = Notes::default();
        n.set(
            "RJ01000060",
            Note {
                play_seconds: 100,
                play_count: 2,
                last_played: "2026-01-01T00:00:00".into(),
                ..Note::default()
            },
        );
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
        s.get_mut("RJ01000060").unwrap().pending = 5.7;
        let d = &library_dtos(&[it], None, &n, &covers, &s)[0];
        assert_eq!(d["title"], "館（DLsite）");
        assert_eq!(d["cover"], "/covers/RJ01000060.jpg?v=2026-12-01T10%3A00%3A00");
        assert_eq!((d["playSeconds"].as_i64(), d["playCount"].as_i64()), (Some(105), Some(3)));
        assert_eq!(d["playing"], true);
        assert_eq!(d["exists"], false);
        assert_eq!(d["as"], Value::Null);
    }
}

#[cfg(test)]
mod ps_diff {
    use super::*;
    use crate::testutil::{Lcg, long_temp_dir, run_ps};

    /// 記録の区切り（文字に出てこないもの）
    const SEP: &str = "\u{1}";

    // 組は { a, b } で渡す（5.1 の ConvertFrom-Json は [[a, b]] の外側をほどいてしまう）。関数の戻り値も , を付けてほどかせない
    const SCRIPT: &str = r#"param([string]$Root, [string]$In, [string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Web
foreach ($f in 'owned-core', 'owned-identify', 'owned-stores', 'owned-dedupe', 'owned-library') { . (Join-Path $Root "$f.ps1") }
$inp = ConvertFrom-Json ([IO.File]::ReadAllText($In, [Text.Encoding]::UTF8))
$SEP = [string][char]1
function Get-NoteText($k, $n) { (($k, $n.mark, $n.memo, $n.exe, $n.at, $n.playSeconds, $n.lastPlayed, $n.playCount) -join $SEP) }
function Get-ItemText($i) { (($i.Path, $i.Name, $i.Code, $i.Version, [int]$i.IsArchive) -join $SEP) }
function ConvertTo-Notes($o) { $n = @{}; if ($o) { foreach ($p in $o.PSObject.Properties) { $n[$p.Name] = ConvertTo-LibraryNote $p.Value } }; $n }
function ConvertTo-Cat($items) {
  [pscustomobject]@{ Items = @(foreach ($i in @($items)) { if (-not $i) { continue }; [pscustomobject]@{ Path = [string]$i.path; Name = [string]$i.name; Code = [string]$i.code; Version = (Get-FolderVersion ([string]$i.name)); IsArchive = [bool]$i.isArchive; Size = [long]-1; Modified = [datetime]::MinValue; Saves = $null } }) }
}
function ConvertTo-Pairs($a) { , @(foreach ($x in @($a)) { if ($x) { , @([string]$x.a, [string]$x.b) } }) }
$codes = @(foreach ($n in @($inp.names)) { (Get-WorkCode ([string]$n)), (Get-LibraryCoverKey ([pscustomobject]@{ Code = ''; Name = [string]$n })) -join $SEP })
$setnotes = @(foreach ($c in @($inp.setnotes)) {
  $n = ConvertTo-Notes $c.notes
  try {
    Set-LibraryNote $n 'K' ([string]$c.mark) ([string]$c.memo)
    if ($n.ContainsKey('K')) { $x = $n['K']; (($x.mark, $x.memo, $x.exe, $x.playSeconds) -join $SEP) } else { 'GONE' }
  } catch { 'ERR' + $SEP + $_.Exception.Message }
})
$moves = @(foreach ($c in @($inp.moves)) {
  $cat = ConvertTo-Cat $c.items
  $n = ConvertTo-Notes $c.notes
  $m = Move-LibraryPaths $cat $n (ConvertTo-Pairs $c.moves)
  $r = Remove-LibraryPaths $cat $n (ConvertTo-Pairs $c.removed)
  [pscustomobject]@{ changed = "$([int]$m),$([int]$r)"; items = [string[]]@($cat.Items | ForEach-Object { Get-ItemText $_ }); notes = [string[]]@($n.Keys | ForEach-Object { Get-NoteText $_ $n[$_] }) }
})
$exes = @(foreach ($d in @($inp.exes)) { @(Get-GameExes ([string]$d)) -join '|' })
$units = @(foreach ($u in @($inp.units)) {
  $bad = New-Object System.Collections.Generic.List[string]
  $cands = Get-GameCandidates @($u.dirs) ([int]$u.depth) $bad
  $owned = @(foreach ($o in @($u.owned)) { if ($o) { [pscustomobject]@{ Code = [string]$o.code; Path = [string]$o.path } } })
  [pscustomobject]@{ lines = [string[]]@(Get-LibraryItems $cands @($u.dirs) $owned | ForEach-Object { Get-ItemText $_ }) }
})
$pages = @(foreach ($p in @($inp.pages)) { ((Get-StoreSourceTitle ([string]$p.code) ([string]$p.body)), (Get-StoreSourceCover ([string]$p.code) ([string]$p.body))) -join $SEP })
$urls = @(foreach ($u in @($inp.urls)) { Resolve-StoreCoverUrl ([string]$u.code) ([string]$u.url) })
$infos = @(foreach ($j in @($inp.infos)) {
  try { $i = ConvertFrom-DLsiteInfo ([string]$j); [pscustomobject]@{ lines = [string[]]@($i.Keys | ForEach-Object { ($_, $i[$_].Title, $i[$_].Image) -join $SEP }) } }
  catch { [pscustomobject]@{ lines = [string[]]@('ERR') } }
})
$gone = @(foreach ($g in @($inp.gone)) { $cat = ConvertTo-Cat $g.items; $k = Remove-LibraryGone $cat @($g.dirs); "$k" + $SEP + (@($cat.Items | ForEach-Object Path) -join '|') })
$o = [ordered]@{ codes = [string[]]$codes; setnotes = [string[]]$setnotes; moves = @($moves); exes = [string[]]$exes; units = @($units); pages = [string[]]$pages; urls = [string[]]$urls; infos = @($infos); gone = [string[]]$gone }
[IO.File]::WriteAllText($Out, (ConvertTo-Json -InputObject $o -Compress -Depth 5), (New-Object Text.UTF8Encoding $false))
"#;

    fn make_text(r: &mut Lcg, parts: &[&str], max: usize) -> String {
        (0..1 + r.next(max)).map(|_| *r.pick(parts)).collect()
    }

    fn note_text(k: &str, n: &Note) -> String {
        [
            k,
            &n.mark,
            &n.memo,
            &n.exe,
            &n.at,
            &n.play_seconds.to_string(),
            &n.last_played,
            &n.play_count.to_string(),
        ]
        .join(SEP)
    }

    fn item_text(i: &Item) -> String {
        let a = i32::from(i.is_archive).to_string();
        [i.path.as_str(), &i.name, &i.code, &i.version, &a].join(SEP)
    }

    fn notes_of(v: &Value) -> Notes {
        let mut n = Notes::default();
        if let Some(o) = v.as_object() {
            for (k, x) in o {
                n.set(k, note_of(x));
            }
        }
        n
    }

    fn items_of(v: &Value) -> Vec<Item> {
        items(v)
            .into_iter()
            .map(|i| {
                let name = ps_string(&i["name"]);
                Item {
                    path: ps_string(&i["path"]),
                    version: folder_version(&name),
                    name,
                    code: ps_string(&i["code"]),
                    is_archive: truthy(&i["isArchive"]),
                    size: -1,
                    modified: None,
                    saves: None,
                }
            })
            .collect()
    }

    fn pairs_of(v: &Value) -> Vec<(String, String)> {
        items(v).into_iter().map(|p| (ps_string(&p["a"]), ps_string(&p["b"]))).collect()
    }

    fn strs(v: &Value) -> Vec<String> {
        items(v).into_iter().map(ps_string).collect()
    }

    fn sorted(mut v: Vec<String>) -> Vec<String> {
        v.sort();
        v
    }

    fn put(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "x").unwrap();
    }

    #[test]
    fn same_as_powershell() {
        let d = long_temp_dir("library-diff");
        let g = d.join("g").to_string_lossy().into_owned();
        let mut r = Lcg(20261213);

        // 名前の番号・表紙の鍵
        let name_parts = [
            "Steam",
            "steam",
            " ",
            "  ",
            "1234",
            "FANZA",
            "fanza",
            "d_12",
            "AB_1",
            "BOOTH",
            "Getchu",
            "DiGiket",
            "digiket",
            "ITM012",
            "itm9",
            "RJ01000001",
            "rj123456",
            "[",
            "]",
            "作品",
            "１２",
            "\t",
            "x",
        ];
        let names: Vec<String> = (0..400).map(|_| make_text(&mut r, &name_parts, 5)).collect();

        // 印とメモ
        let marks = ["", "playing", " later ", "Playing", "nope", "cleared"];
        let memos = ["", "序盤", " 2 章\r\n3 章 ", "\n", "あ", "\u{3000}x\u{3000}"];
        let mut setnotes: Vec<Value> = Vec::new();
        for i in 0..120 {
            let mut memo = make_text(&mut r, &memos, 3);
            if i % 17 == 0 {
                memo = "あ".repeat(499 + r.next(3));
            }
            let notes = match r.next(3) {
                0 => json!({}),
                1 => json!({ "K": { "mark": "later", "memo": "前", "exe": "Game.exe" } }),
                _ => json!({ "k": { "playSeconds": 5, "playCount": "2" } }),
            };
            setnotes.push(json!({ "mark": r.pick(&marks), "memo": memo, "notes": notes }));
        }

        // 名前を変えた・消したあとの目録と記録
        std::fs::create_dir_all(Path::new(&g).join("包み")).unwrap();
        let pool = [
            "番号のない作品A",
            "RJ01000020 架空の作品A",
            "[RJ01000030] 冒険 v1.0",
            "ブックマークの村",
            "サークル",
            "サークル\\作品B",
            "包み.zip",
            "Steam 1 空",
        ];
        let targets = [
            "RJ01000020 架空の作品A v1.1",
            "番号のない作品A",
            "別の名前 v2.0",
            "包み",
            "サークル2",
            "RJ01000040 新しい",
            "[RJ01000030] 冒険 v1.1",
        ];
        let note_marks = ["", "playing", "later"];
        let note_memos = ["", "序盤", "メモ", "メモ"];
        let lasts = ["", "2026-01-01T00:00:00", "2026-02-01T00:00:00"];
        let mut moves: Vec<Value> = Vec::new();
        for _ in 0..200 {
            let mut its: Vec<Value> = Vec::new();
            let mut used: Vec<&str> = Vec::new();
            for _ in 0..2 + r.next(4) {
                let n = *r.pick(&pool);
                if used.contains(&n) {
                    continue;
                }
                used.push(n);
                let leaf_name = n.rsplit('\\').next().unwrap();
                let archive = n.ends_with(".zip");
                let shown = if archive { leaf_name.trim_end_matches(".zip") } else { leaf_name };
                let code = if r.next(2) == 0 {
                    find_code(shown).unwrap_or_default()
                } else {
                    r.pick(&["", "RJ01000050", "rj01000020"]).to_string()
                };
                its.push(json!({ "path": format!("{g}\\{n}"), "name": shown, "code": code, "isArchive": archive }));
            }
            let path_of = |r: &mut Lcg, from_pool: bool| -> String {
                let n = if from_pool { *r.pick(&pool) } else { *r.pick(&targets) };
                let mut p = format!("{g}\\{n}");
                if r.next(5) == 0 {
                    p = lower_invariant(&p);
                }
                if r.next(6) == 0 {
                    p.push('\\');
                }
                p
            };
            let mv: Vec<Value> = (0..r.next(4))
                .map(|_| {
                    let a = path_of(&mut r, true);
                    let b = path_of(&mut r, false);
                    json!({ "a": a, "b": b })
                })
                .collect();
            let rm: Vec<Value> = (0..r.next(3))
                .map(|_| {
                    let a = path_of(&mut r, true);
                    let b = if r.next(4) == 0 {
                        String::new()
                    } else {
                        let from_pool = r.next(2) == 0;
                        path_of(&mut r, from_pool)
                    };
                    json!({ "a": a, "b": b })
                })
                .collect();
            let mut keys: Vec<String> = items_of(&json!(its)).iter().map(|i| library_key(&i.code, &i.path)).collect();
            keys.push("RJ01000040".into());
            keys.push(format!("path:{}\\別の名前 v2.0", lower_invariant(&g)));
            keys.push("rj01000020".into());
            let mut notes = Map::new();
            for k in keys {
                // ConvertFrom-Json は大文字小文字だけ違う鍵を読めない
                if r.next(2) == 0 || notes.keys().any(|x| ci_eq(x, &k)) {
                    continue;
                }
                notes.insert(
                    k,
                    json!({
                        "mark": r.pick(&note_marks), "memo": r.pick(&note_memos), "exe": r.pick(&["", "Game.exe"]),
                        "at": r.pick(&lasts), "playSeconds": r.next(3), "lastPlayed": r.pick(&lasts), "playCount": r.next(2),
                    }),
                );
            }
            moves.push(json!({ "items": its, "notes": notes, "moves": mv, "removed": rm }));
        }

        // 起動できる exe と、その並び（Sort-Object）
        let exe_names = [
            "Game.exe",
            "game2.exe",
            "Config.exe",
            "_setup.exe",
            "unins000.exe",
            "Uninstall.exe",
            "UnityCrashHandler64.exe",
            "a-b.exe",
            "ab.exe",
            "A_b.exe",
            "nw.exe",
            "nwjc.exe",
            "Game.exe_old",
            "x.EXE",
            "ゲーム.exe",
            "ｹﾞｰﾑ.exe",
            "10.exe",
            "9.exe",
            "vc_redist.x64.exe",
            "notgame.txt",
        ];
        let mut exes: Vec<String> = Vec::new();
        for i in 0..40 {
            let w = d.join("exes").join(format!("作品{i}"));
            std::fs::create_dir_all(&w).unwrap();
            let sub = if r.next(3) == 0 { w.join("中") } else { w.clone() };
            for _ in 0..r.next(7) {
                put(&sub.join(r.pick(&exe_names)));
            }
            exes.push(w.to_string_lossy().into_owned());
        }
        exes.push(d.join("ない").to_string_lossy().into_owned());

        // 作品の単位と目録の行
        let g2 = d.join("g2");
        for rel in [
            "作品A\\Game.exe",
            "作品B\\Game\\Game.exe",
            "サークル\\作品C\\Game.exe",
            "サークル\\作品D.zip",
            "作品A\\中.zip",
            "包み v1.2.zip",
            "[RJ01000010] 番号の作品\\www\\index.html",
            "ディスク\\Game\\Game.exe",
            "二重\\二重\\Game.exe",
            "ふたつ\\a\\Game.exe",
            "ふたつ\\b\\Game.exe",
            "空のフォルダ\\readme.txt",
        ] {
            put(&g2.join(rel));
        }
        let g2s = g2.to_string_lossy().into_owned();
        let units = vec![
            json!({ "dirs": [g2s], "depth": 2, "owned": [] }),
            json!({ "dirs": [g2s], "depth": 3, "owned": [
                { "code": "rj01000099", "path": format!("{g2s}\\作品A") },
                { "code": "RJ01000098", "path": format!("{g2s}\\サークル\\作品C\\") },
                { "code": "RJ01000097", "path": format!("{g2s}\\ディスク\\Game") },
            ] }),
            json!({ "dirs": [format!("{g2s}\\サークル"), g2s], "depth": 1, "owned": [] }),
        ];

        // お店のページ
        let pages = vec![
            json!({ "code": "Steam 1234560", "body": r#"{"1234560":{"success":true,"data":{"name":" 架空の空 ","header_image":"https://shared.akamai.steamstatic.com/x/header.jpg?t=1"}}}"# }),
            json!({ "code": "Steam 1", "body": r#"{"1":{"success":false}}"# }),
            json!({ "code": "Steam 2", "body": "壊れた" }),
            json!({ "code": "FANZA d_1", "body": r#"<meta property="og:title" content="架空 &amp; 続き..."><meta property="og:image" content="//pics.dmm.co.jp/a.jpg"><h1>年齢認証</h1><H1 class="productTitle">大文字</H1><h1 class="x">架空 &amp; 続きの話</h1>"# }),
            json!({ "code": "FANZA abc_1", "body": r#"<h1 class="ProductTitle">本当の <b>名前</b>&#9829;</h1><meta property="og:image" content="https://evil.example/a.jpg">"# }),
            json!({ "code": "BOOTH 3", "body": r#"{"name":" 架空の本 ","images":[{"original":"https://booth.pximg.net/a.jpg"},{"original":"x"}]}"# }),
            json!({ "code": "BOOTH 4", "body": r#"{"images":[]}"# }),
            json!({ "code": "Getchu 5", "body": r#"<h2 class="t" id="soft-title">架空の館 <nobr>（予約）</nobr><a href="x">関連</a></h2><meta property="og:image" content="/brandnew/5/c5.jpg">"# }),
            json!({ "code": "Getchu 6", "body": r#"<meta property="og:title" content="架空の館 | 架空ブランド | x">"# }),
            json!({ "code": "DiGiket ITM0123", "body": r#"<h1 class="a works-page-title b">架空の<span>島</span></h1><meta property="og:image" content="https://img.digiket.net/a.jpg">"# }),
            json!({ "code": "DiGiket ITM0124", "body": r#"<meta property="og:title" content="架空の島 [架空サークル] | DiGiket ">"# }),
            json!({ "code": "Manual::x", "body": "<h1>x</h1>" }),
        ];
        let urls = vec![
            json!({ "code": "FANZA d_1", "url": "//pics.dmm.co.jp/a.jpg" }),
            json!({ "code": "FANZA d_1", "url": "https://PICS.DMM.CO.JP/a.jpg" }),
            json!({ "code": "Getchu 1", "url": "/brandnew/1/c1.jpg" }),
            json!({ "code": "Getchu 1", "url": "c1.jpg" }),
            json!({ "code": "Getchu 1", "url": "http://www.getchu.com/a.jpg" }),
            json!({ "code": "Steam 1", "url": "https://evil.example/a.jpg" }),
            json!({ "code": "Steam 1", "url": "https://notsteamstatic.com/a.jpg" }),
            json!({ "code": "Steam 1", "url": "https://cdn.akamaihd.net" }),
            json!({ "code": "steam 1", "url": "https://cdn.akamaihd.net/a.jpg" }),
            json!({ "code": "Manual::x", "url": "https://booth.pm/a.jpg" }),
            json!({ "code": "BOOTH 1", "url": "" }),
        ];
        let infos = vec![
            json!(
                r#"{"rj01000001":{"work_name":"架空の館","work_image":"//img.dlsite.jp/x.jpg"},"RJ01000002":{"work_name":"x","work_image":"https://evil.example/x.jpg"},"RJ01000003":null,"RJ01000004":{"work_name":"y","work_image":"http://img.dlsite.jp/x.jpg"}}"#
            ),
            json!("[]"),
            json!("{ 壊れた"),
            json!(r#"{"RJ01000005":{"work_name":"z","work_image":"https://IMG.dlsite.jp/x.jpg"}}"#),
        ];

        // 所持チェックの外で消した作品
        let g3 = d.join("g3");
        std::fs::create_dir_all(g3.join("ある作品")).unwrap();
        let g3s = g3.to_string_lossy().into_owned();
        let gone = vec![json!({
            "dirs": [g3s, "Z:\\ないゲームフォルダ"],
            "items": [
                { "path": format!("{g3s}\\ある作品"), "name": "ある作品" },
                { "path": format!("{g3s}\\ない作品"), "name": "ない作品" },
                { "path": "Z:\\ないゲームフォルダ\\作品", "name": "作品" },
            ],
        })];

        let input = json!({
            "names": names, "setnotes": setnotes, "moves": moves, "exes": exes, "units": units,
            "pages": pages, "urls": urls, "infos": infos, "gone": gone,
        });
        let ps = run_ps(SCRIPT, &input);

        let codes: Vec<String> = names
            .iter()
            .map(|n| format!("{}{SEP}{}", crate::identify::work_code(n), covers::cover_key("", n)))
            .collect();
        assert_eq!(codes, strs(&ps["codes"]), "名前の番号");

        for (i, c) in setnotes.iter().enumerate() {
            let mut n = notes_of(&c["notes"]);
            let got = match set_note(&mut n, "K", &ps_string(&c["mark"]), &ps_string(&c["memo"])) {
                Err(e) => format!("ERR{SEP}{e}"),
                Ok(()) => match n.get("K") {
                    Some(x) => [x.mark.as_str(), &x.memo, &x.exe, &x.play_seconds.to_string()].join(SEP),
                    None => "GONE".into(),
                },
            };
            assert_eq!(got, ps_string(&ps["setnotes"][i]), "印とメモ {i}: {c}");
        }

        for (i, c) in moves.iter().enumerate() {
            let mut cat = Catalog {
                items: items_of(&c["items"]),
                ..Catalog::default()
            };
            let mut n = notes_of(&c["notes"]);
            let m = move_paths(&mut cat, Some(&mut n), &pairs_of(&c["moves"]));
            let rm = remove_paths(&mut cat, Some(&mut n), &pairs_of(&c["removed"]));
            let want = &ps["moves"][i];
            assert_eq!(
                format!("{},{}", i32::from(m), i32::from(rm)),
                ps_string(&want["changed"]),
                "変わったか {i}: {c}"
            );
            let got_items: Vec<String> = cat.items.iter().map(item_text).collect();
            assert_eq!(got_items, strs(&want["items"]), "目録 {i}: {c}");
            let got_notes: Vec<String> = n.items.values().map(|(k, x)| note_text(k, x)).collect();
            assert_eq!(sorted(got_notes), sorted(strs(&want["notes"])), "記録 {i}: {c}");
        }

        for (i, e) in exes.iter().enumerate() {
            assert_eq!(game_exes(e).join("|"), ps_string(&ps["exes"][i]), "exe {e}");
        }

        for (i, u) in units.iter().enumerate() {
            let dirs = strs(&u["dirs"]);
            let (cands, _) = crate::owned::game_candidates(&dirs, u["depth"].as_i64().unwrap() as i32).unwrap();
            let owned: Vec<updates::OwnedWork> = items(&u["owned"])
                .into_iter()
                .map(|o| updates::OwnedWork {
                    code: ps_string(&o["code"]),
                    path: ps_string(&o["path"]),
                    name: String::new(),
                    version: String::new(),
                })
                .collect();
            let got: Vec<String> = library_items(&cands, &dirs, &owned).iter().map(item_text).collect();
            // 並びは PowerShell 版では @{} の順で決まらないので、並べ替えて比べる
            assert_eq!(sorted(got), sorted(strs(&ps["units"][i]["lines"])), "作品の単位 {i}");
        }

        for (i, p) in pages.iter().enumerate() {
            let (code, body) = (ps_string(&p["code"]), ps_string(&p["body"]));
            let got = format!(
                "{}{SEP}{}",
                crate::stores::store_source_title(&code, &body),
                crate::stores::store_source_cover(&code, &body)
            );
            assert_eq!(got, ps_string(&ps["pages"][i]), "お店のページ {p}");
        }
        for (i, u) in urls.iter().enumerate() {
            let got = crate::stores::resolve_store_cover_url(&ps_string(&u["code"]), &ps_string(&u["url"]));
            assert_eq!(got, ps_string(&ps["urls"][i]), "表紙の URL {u}");
        }
        for (i, j) in infos.iter().enumerate() {
            let got = match covers::parse_dlsite_info(&ps_string(j)) {
                Ok(m) => m.iter().map(|(k, v)| [k.as_str(), &v.title, &v.image].join(SEP)).collect(),
                Err(_) => vec!["ERR".to_string()],
            };
            assert_eq!(sorted(got), sorted(strs(&ps["infos"][i]["lines"])), "DLsite の作品情報 {j}");
        }
        for (i, c) in gone.iter().enumerate() {
            let mut cat = Catalog {
                items: items_of(&c["items"]),
                ..Catalog::default()
            };
            let k = remove_gone(&mut cat, &strs(&c["dirs"]));
            let got = format!(
                "{k}{SEP}{}",
                cat.items.iter().map(|i| i.path.as_str()).collect::<Vec<_>>().join("|")
            );
            assert_eq!(got, ps_string(&ps["gone"][i]), "見つからない作品");
        }
        let multi = exes.iter().filter(|e| game_exes(e).len() >= 2).count();
        println!(
            "PowerShell と同じ：名前 {} 件・印とメモ {} 件・目録の書き換え {} 件・exe {} か所（2 つ以上 {multi}）・作品の単位 {} 回・お店のページ {} 件",
            names.len(),
            setnotes.len(),
            moves.len(),
            exes.len(),
            units.len(),
            pages.len() + urls.len() + infos.len()
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
