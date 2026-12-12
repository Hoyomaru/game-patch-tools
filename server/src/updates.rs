// 更新（持っている作品の新しい版）の道順（owned-web-routes.ps1 の /api/updates*・/api/as-results・/api/check/as-import・
// /api/open-folder、owned-web-library.ps1 の /api/nav）と、その部品：
//   状態ファイル as-results.json（owned-web-core.ps1 の Read-WebState・Save-WebState）と、AS の途中結果のまとめ書き（Save-ASPending）
//   AS Patch Finder の結果を読む（owned-core.ps1 の ConvertFrom-ASRows）・持っている作品を集める（Get-OwnedWorks）
//   版の読み書き（owned-core.ps1 の Get-FolderVersion と owned-updates.ps1）
// 新しい版を取り込む（/api/updates/new-version）は import.rs。
// 名前を変えた・戻したあとはライブラリの目録も直し、遊んでいる途中の作品の名前は変えない（library.rs・playtime.rs）

use crate::bookmark_file::{escape_data_string, ps_compact_json};
use crate::fsx;
use crate::jobs::{JobError, Payload};
use crate::owned::{self, Candidates, Links, leaf, split_ext};
use crate::patterns;
use crate::rename::{self, RenameTarget, join, parent, safe_file_name};
use crate::server::{ApiError, ApiResult, App, Req};
use crate::settings::{self, read_json};
use crate::title::{NET_W, ci_eq, ci_group, ci_key, ci_replace, lower_invariant, upper_invariant};
use crate::values::{fold_ordinal, get_ci, items, ps_string, strict_bool, truthy};
use crate::wishlist::{Wish, read_wishlist};
use chrono::{Local, NaiveDateTime};
use fancy_regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const NOW_FORMAT: &str = "%Y-%m-%dT%H:%M:%S";

fn now_text() -> String {
    Local::now().format(NOW_FORMAT).to_string()
}

// ---------- 版 ----------

/// 版の文字（$script:VersionPartRe・Get-FolderVersion の式）。1 つ目が前の書き方（v / ver. / Version など）、2 つ目が数字の部分。
/// 大文字小文字を区別しない比べ方の形（ci_group が小文字にした名前）に当てる。.NET の \w は NET_W
static VERSION_PART_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"((?:(?<![a-z0-9])ver(?:sion)?\.?\s*|(?<![a-z0-9])v))(\d+(?:[._\-]\d+)*[a-z]?)(?![{w}.])",
        w = *NET_W
    ))
    .unwrap()
});
/// 版の頭の書き方（$script:VersionPrefixRe）
static VERSION_PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:ver(?:sion)?\.?\s*|v\s*)").unwrap());

/// フォルダ名・ファイル名から版を読む（「v1.02」「Ver.1.0.3」「ver23.11.13」など）。なければ空
pub fn folder_version(name: &str) -> String {
    ci_group(&VERSION_PART_RE, name, 2)
        .map(|(a, b)| name[a..b].replace('_', "."))
        .unwrap_or_default()
}

/// 比べるための版の形（頭の書き方を除いて小文字に）
pub fn version_key(v: &str) -> String {
    lower_invariant(&ci_replace(&VERSION_PREFIX_RE, v.trim(), ""))
}

/// フォルダ名に入れる版の文字。頭の書き方を除いて「v<数字>」にそろえる。「2023/11/13」の / は - にする
pub fn folder_version_text(v: &str) -> String {
    let d = safe_file_name(&ci_replace(&VERSION_PREFIX_RE, v.trim(), "").replace('/', "-"));
    if d.is_empty() { String::new() } else { format!("v{d}") }
}

/// s が suffix で終わる（OrdinalIgnoreCase）なら、その前を返す
fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let n = suffix.chars().count();
    let total = s.chars().count();
    if total < n {
        return None;
    }
    let start = s.char_indices().nth(total - n).map_or(s.len(), |(i, _)| i);
    (fold_ordinal(&s[start..]) == fold_ordinal(suffix)).then(|| &s[..start])
}

/// 新しい名前から、次に folder_version で new_ver と同じ版が読めるか（読めない版の文字で名前を変えないため）
pub fn version_reads_back(new_name: &str, new_ver: &str, ext: &str) -> bool {
    let base = if ext.is_empty() {
        new_name
    } else {
        strip_suffix_ci(new_name, ext).unwrap_or(new_name)
    };
    let got = folder_version(base);
    !got.is_empty() && ci_eq(&version_key(&got), &version_key(new_ver))
}

/// 名前の版の部分（folder_version が読むのと同じ、最初に当たったもの）の数字だけを new_ver に変える。
/// 版がなければ最後に「 new_ver」を足す。ext（アーカイブの拡張子）は最後に付ける
pub fn versioned_name(name: &str, new_ver: &str, ext: &str) -> String {
    let digits = ci_replace(&VERSION_PREFIX_RE, new_ver.trim(), "");
    let out = match ci_group(&VERSION_PART_RE, name, 2) {
        Some((a, b)) => format!("{}{digits}{}", &name[..a], &name[b..]),
        None => format!("{name} {new_ver}"),
    };
    out + ext
}

// ---------- AS Patch Finder の結果 ----------

/// 1 作品の AS の結果。kind は 見つかった / なし / エラー / 未検索
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AsItem {
    pub found: bool,
    pub kind: String,
    pub version: String,
    pub url: String,
    pub title: String,
    pub mark: String,
    /// 手元と比べて（新しい版あり など）
    pub cmp: String,
    /// 比べたときの手元の版
    pub local_ver: String,
    pub patch: bool,
    pub count: i64,
}

/// RJ 番号 → AS の結果（鍵は PowerShell の @{} と同じく大文字小文字を区別しない。入れた順を覚える）
#[derive(Debug, Clone, Default)]
pub struct AsInfo {
    items: Vec<(String, AsItem)>,
    index: HashMap<String, usize>,
}

impl AsInfo {
    pub fn get(&self, code: &str) -> Option<&AsItem> {
        self.index.get(&ci_key(code)).map(|&i| &self.items[i].1)
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    fn get_or_insert(&mut self, code: &str, make: impl FnOnce() -> AsItem) -> &mut AsItem {
        let i = match self.index.get(&ci_key(code)) {
            Some(&i) => i,
            None => {
                self.items.push((code.to_string(), make()));
                self.index.insert(ci_key(code), self.items.len() - 1);
                self.items.len() - 1
            }
        };
        &mut self.items[i].1
    }
    /// other の結果で上書きする（$info[$k] = $w[$k]）
    pub fn merge(&mut self, other: AsInfo) {
        for (k, v) in other.items {
            *self.get_or_insert(&k, AsItem::default) = v;
        }
    }
}

/// 見出し（列の名前の並び）と行（セルの並びの並び）から、作品ごとの結果を作る。列は見出しの名前で探す
/// （AS Patch Finder の版によって列の数が違うため）。見出しに要る列がなければ Err（画面に出す文言）
pub fn from_as_rows(head: &[String], rows: &[Vec<String>]) -> Result<AsInfo, String> {
    let mut col: HashMap<String, usize> = HashMap::new();
    for (i, h) in head.iter().enumerate() {
        let h = if i == 0 { h.trim_start_matches('\u{feff}') } else { h.as_str() };
        col.insert(ci_key(h), i);
    }
    for need in ["作品コード", "種類", "最新", "URL"] {
        if !col.contains_key(&ci_key(need)) {
            return Err(format!("AS Patch Finder の TSV ではないようです（「{need}」の列がありません）。"));
        }
    }
    let get = |cells: &[String], name: &str| {
        col.get(&ci_key(name))
            .filter(|&&i| i < cells.len())
            .map(|&i| cells[i].clone())
            .unwrap_or_default()
    };
    let (i_code, i_kind, i_latest) = (col[&ci_key("作品コード")], col[&ci_key("種類")], col[&ci_key("最新")]);
    let mut res = AsInfo::default();
    for cells in rows {
        if cells.concat().trim().is_empty() {
            continue;
        }
        let n = cells.len();
        let code = if i_code < n {
            upper_invariant(cells[i_code].trim())
        } else {
            String::new()
        };
        if code.is_empty() {
            continue;
        }
        let kind = if i_kind < n { cells[i_kind].clone() } else { String::new() };
        let cur = res.get_or_insert(&code, || AsItem {
            mark: get(cells, "印"),
            ..AsItem::default()
        });
        if ["なし", "エラー", "未検索"].iter().any(|k| ci_eq(&kind, k)) {
            if !cur.found {
                cur.kind = kind;
            }
            continue;
        }
        cur.found = true;
        cur.kind = "見つかった".into();
        cur.count += 1;
        if i_latest < n && ci_eq(&cells[i_latest], "★") {
            cur.version = get(cells, "バージョン");
            cur.url = get(cells, "URL");
            cur.title = get(cells, patterns::AS_TITLE_COLUMN);
            cur.patch = ci_eq(&get(cells, "パッチ/翻訳"), "○");
            cur.cmp = get(cells, "手元と比べて");
            cur.local_ver = get(cells, "手元の版");
        } else if cur.url.is_empty() {
            cur.url = get(cells, "URL");
        }
    }
    Ok(res)
}

// ---------- 状態ファイル（as-results.json） ----------
// ReceivedAt: AS の結果を受け取った日時 / Head・Rows: AS Patch Finder の見出しと行（TSV と同じ項目）
// Owned: 持っている作品 / OwnedAt: それを集めた日時 / MissingDirs: そのとき見つからなかったゲームフォルダ / UnreadableDirs: 開けなかったフォルダ
// CheckStartedAt: 「AS で更新を調べる」で AS に渡した日時 / Done・DoneAt: AS Patch Finder が全部調べ終えたか・その日時
// Logs: 版を直した作品の RJ番号 → 戻すための記録（rename-logs の中のファイル）
// WishHead・WishRows・WishReceivedAt: 「持っていない作品を AS で検索」の結果（照らし合わせの画面で読み込んだもの）

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OwnedWork {
    pub code: String,
    pub path: String,
    pub name: String,
    /// フォルダ名から読んだ版
    pub version: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WebState {
    pub received_at: Option<String>,
    pub head: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub owned: Vec<OwnedWork>,
    pub owned_at: Option<String>,
    pub missing_dirs: Vec<String>,
    pub unreadable_dirs: Vec<String>,
    pub check_started_at: Option<String>,
    pub done: bool,
    pub done_at: Option<String>,
    /// RJ 番号 → 記録ファイル（鍵は大文字小文字を区別しない）
    pub logs: Vec<(String, String)>,
    pub wish_head: Vec<String>,
    pub wish_rows: Vec<Vec<String>>,
    pub wish_received_at: Option<String>,
}

impl WebState {
    pub fn log_of(&self, code: &str) -> &str {
        self.logs.iter().find(|(k, _)| ci_eq(k, code)).map_or("", |(_, v)| v.as_str())
    }
    pub fn set_log(&mut self, code: &str, log: String) {
        match self.logs.iter_mut().find(|(k, _)| ci_eq(k, code)) {
            Some(x) => x.1 = log,
            None => self.logs.push((code.to_string(), log)),
        }
    }
}

/// @($x | ForEach-Object { [string]$_ })
fn str_list(v: &Value) -> Vec<String> {
    items(v).into_iter().map(ps_string).collect()
}

/// @(foreach ($r in @($x)) { , [string[]]@($r) })
fn row_list(v: &Value) -> Vec<Vec<String>> {
    items(v).into_iter().map(str_list).collect()
}

fn parse_state(v: &Value) -> WebState {
    let mut s = WebState::default();
    let Some(o) = v.as_object() else { return s };
    let get = |k: &str| get_ci(o, k).filter(|x| !x.is_null());
    let text = |k: &str| get(k).filter(|x| truthy(x)).map(ps_string);
    s.received_at = text("ReceivedAt");
    s.owned_at = text("OwnedAt");
    s.check_started_at = text("CheckStartedAt");
    s.done_at = text("DoneAt");
    s.wish_received_at = text("WishReceivedAt");
    if let Some(x) = get("WishHead") {
        s.wish_head = str_list(x);
    }
    if let Some(x) = get("WishRows") {
        s.wish_rows = row_list(x);
    }
    s.done = get("Done").is_some_and(truthy);
    if let Some(Value::Object(logs)) = get("Logs") {
        for (k, v) in logs {
            s.set_log(k, ps_string(v));
        }
    }
    if let Some(x) = get("Head") {
        s.head = str_list(x);
    }
    if let Some(x) = get("MissingDirs") {
        s.missing_dirs = str_list(x);
    }
    if let Some(x) = get("UnreadableDirs") {
        s.unreadable_dirs = str_list(x);
    }
    if let Some(x) = get("Rows") {
        s.rows = row_list(x);
    }
    if let Some(x) = get("Owned") {
        s.owned = items(x)
            .into_iter()
            .map(|w| {
                let f = |k: &str| w.as_object().and_then(|m| get_ci(m, k)).map(ps_string).unwrap_or_default();
                OwnedWork {
                    code: f("Code"),
                    path: f("Path"),
                    name: f("Name"),
                    version: f("Version"),
                }
            })
            .collect();
    }
    s
}

/// ないときは空の形。壊れていたら横に写して（次の保存で消えないように）空の形
pub fn read_web_state(path: &Path) -> WebState {
    if !path.exists() {
        return WebState::default();
    }
    match read_json(path) {
        Ok(v) => parse_state(&v),
        Err(_) => {
            let _ = fsx::save_broken_copy(path);
            WebState::default()
        }
    }
}

/// 書く（字下げしない。AS の結果が数千行あると、字下げでファイルが何倍にもなる）
pub fn save_web_state(path: &Path, s: &WebState) -> std::io::Result<()> {
    let logs: Map<String, Value> = s.logs.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
    let owned: Vec<Value> = s
        .owned
        .iter()
        .map(|o| json!({ "Code": o.code, "Path": o.path, "Name": o.name, "Version": o.version }))
        .collect();
    let o = json!({
        "ReceivedAt": s.received_at, "OwnedAt": s.owned_at,
        "CheckStartedAt": s.check_started_at, "Done": s.done, "DoneAt": s.done_at, "Logs": logs,
        "WishReceivedAt": s.wish_received_at, "WishHead": s.wish_head, "WishRows": s.wish_rows,
        "Head": s.head, "Rows": s.rows, "Owned": owned, "MissingDirs": s.missing_dirs, "UnreadableDirs": s.unreadable_dirs,
    });
    fsx::write_text_safely(path, &ps_compact_json(&o))
}

// ---------- AS の途中結果のまとめ書き ----------
// AS Patch Finder は 1 作品調べるたびに「全部の結果」を送ってくる。そのたびに大きな as-results.json を
// 書き直すと、ウイルス対策ソフトなどとぶつかりやすいので、途中の結果はメモリに置き、SAVE_EVERY ごとにまとめて書く。
// 状態を読む所は read_now（メモリの途中結果を重ねる）、書く所は save_now を使う

const SAVE_EVERY: Duration = Duration::from_secs(30);

struct Pending {
    head: Vec<String>,
    rows: Vec<Vec<String>>,
    received_at: String,
}

#[derive(Default)]
pub struct UpdatesState {
    pending: Option<Pending>,
    /// 前に書いた（書こうとした）とき。None はずっと前
    saved_at: Option<Instant>,
}

/// 状態ファイルを読み、メモリの途中結果を重ねる
pub fn read_now(app: &App) -> WebState {
    let mut s = read_web_state(&app.paths.state);
    if let Some(p) = &app.updates().pending {
        s.head = p.head.clone();
        s.rows = p.rows.clone();
        s.received_at = Some(p.received_at.clone());
    }
    s
}

/// read_now で読んだ状態を書く。書けたら途中結果は要らない
pub fn save_now(app: &App, s: &WebState) -> std::io::Result<()> {
    save_web_state(&app.paths.state, s)?;
    let mut u = app.updates();
    u.pending = None;
    u.saved_at = Some(Instant::now());
    Ok(())
}

/// 途中結果があり、前に書いてから SAVE_EVERY たった（または force）なら書く。戻り値: 書いたか。
/// 書けなければ途中結果を残したまま Err（次に呼ばれたときに書き直す）
pub fn save_pending(app: &App, force: bool) -> std::io::Result<bool> {
    {
        let mut u = app.updates();
        if u.pending.is_none() {
            return Ok(false);
        }
        if !force && u.saved_at.is_some_and(|t| t.elapsed() < SAVE_EVERY) {
            return Ok(false);
        }
        // 書けなかったときも、次に試すのは SAVE_EVERY 後（サーバーのループで何度も待たない）
        u.saved_at = Some(Instant::now());
    }
    let s = read_now(app);
    save_now(app, &s)?;
    Ok(true)
}

/// save_pending。書けなければ記録に残して続ける
pub fn save_pending_logged(app: &App, force: bool) {
    if let Err(e) = save_pending(app, force) {
        app.log(&format!("AS の途中の結果を書けませんでした\n{e}"));
    }
}

/// AS の結果（見出しと行）を確かめてから保存する。戻り値は作品の数。
/// done: AS Patch Finder が全部調べ終えたとき（TSV の読み込みも、調べ終えたものとして扱う）。このときはすぐ書く。
/// 途中の結果はメモリに置き、まとめて書く。書けなくても結果はメモリに残り、次の機会に書くので、失敗にはしない
fn save_as_rows(app: &App, head: Vec<String>, rows: Vec<Vec<String>>, done: bool) -> Result<usize, ApiError> {
    let info = from_as_rows(&head, &rows).map_err(ApiError::User)?;
    let at = now_text();
    app.updates().pending = Some(Pending {
        head,
        rows,
        received_at: at.clone(),
    });
    if done {
        let mut st = read_now(app);
        st.done = true;
        st.done_at = Some(at);
        save_now(app, &st).map_err(|e| ApiError::Bug(format!("as-results.json を書けません: {e}")))?;
    } else {
        save_pending_logged(app, false);
    }
    Ok(info.len())
}

/// TSV の中身を見出しと行に分ける（空の行は飛ばす）。空なら Err
fn split_tsv(text: &str) -> Result<(Vec<String>, Vec<Vec<String>>), ApiError> {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .filter(|l| !l.trim().is_empty())
        .collect();
    let Some(first) = lines.first() else {
        return Err(ApiError::User("ファイルが空です。".into()));
    };
    let cells = |l: &str| l.split('\t').map(String::from).collect::<Vec<_>>();
    Ok((cells(first), lines[1..].iter().map(|l| cells(l)).collect()))
}

// ---------- 持っている作品 ----------

/// 持っている作品を探すための作品の一覧：今の気になるリストと、ブックマークのバックアップ（消したブックマーク＝持っている作品が残っている）。
/// 同じ RJ番号は 1 つにまとめる（作品名がわからないものは、ほかで見つかった作品名で埋める）
pub fn owned_wishlist(sources: &[String], folder: &str, backup_dir: &Path) -> Result<Vec<Wish>, String> {
    let mut out: Vec<Wish> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for w in read_wishlist(sources, folder)? {
        if let std::collections::hash_map::Entry::Vacant(e) = index.entry(ci_key(&w.code)) {
            e.insert(out.len());
            out.push(w);
        }
    }
    let files: Vec<String> = std::fs::read_dir(backup_dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .filter(|e| rename::strip_prefix_ci(&e.file_name().to_string_lossy(), "Bookmarks-").is_some())
                .map(|e| e.path().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    if !files.is_empty() {
        for w in read_wishlist(&files, "")? {
            match index.get(&ci_key(&w.code)) {
                None => {
                    index.insert(ci_key(&w.code), out.len());
                    out.push(w);
                }
                Some(&i) if out[i].title.is_empty() && !w.title.is_empty() => out[i].title = w.title,
                Some(_) => {}
            }
        }
    }
    Ok(out)
}

/// 持っている作品（RJ番号がわかるもの）を集める。
///   ・今の気になるリストと、ブックマークのバックアップを照らし合わせて「持っている」になったもの
///   ・フォルダ名に RJ番号が入っているもの
pub fn owned_works(
    sources: &[String],
    folder: &str,
    backup_dir: &Path,
    cands: &Candidates,
    threshold: f64,
    links: &Links,
) -> Result<Vec<OwnedWork>, String> {
    let wishes = owned_wishlist(sources, folder, backup_dir)?;
    let mut out: Vec<OwnedWork> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut put = |out: &mut Vec<OwnedWork>, w: OwnedWork, replace: bool| match index.get(&ci_key(&w.code)) {
        Some(&i) if replace => out[i] = w,
        Some(_) => {}
        None => {
            index.insert(ci_key(&w.code), out.len());
            out.push(w);
        }
    };
    for r in owned::compare_owned(&wishes, cands, threshold, Some(links)) {
        if r.status == "owned" {
            let w = OwnedWork {
                code: r.code,
                path: r.match_path,
                name: r.match_name,
                version: String::new(),
            };
            put(&mut out, w, true);
        }
    }
    for c in &cands.list {
        if let Some(code) = &c.code {
            let w = OwnedWork {
                code: code.clone(),
                path: c.path.clone(),
                name: c.name.clone(),
                version: String::new(),
            };
            put(&mut out, w, false);
        }
    }
    for o in &mut out {
        o.version = folder_version(&o.name);
    }
    Ok(out)
}

// ---------- 更新の行 ----------

#[derive(Debug, Clone)]
struct UpdateRow {
    code: String,
    path: String,
    name: String,
    is_archive: bool,
    folder_ver: String,
    local_ver: String,
    latest: String,
    url: String,
    title: String,
    fixed: bool,
}

/// 持っている作品のうち、AS の結果で「新しい版あり」のものを並べる。
/// フォルダ名の版が AS の最新と同じものは fixed（直した）にして後ろへ
/// （比べたときの手元の版とは比べない。AS Patch Finder で手で入れた版は、フォルダ名と違うことがあるため）
fn update_rows(owned: &[OwnedWork], info: &AsInfo) -> Vec<UpdateRow> {
    let mut rows: Vec<UpdateRow> = owned
        .iter()
        .filter(|o| !o.code.is_empty())
        .filter_map(|o| {
            let i = info.get(&o.code).filter(|i| ci_eq(&i.cmp, "新しい版あり"))?;
            let folder_ver = folder_version(&o.name);
            let fk = version_key(&folder_ver);
            Some(UpdateRow {
                code: o.code.clone(),
                path: o.path.clone(),
                name: o.name.clone(),
                is_archive: Path::new(&o.path).is_file(),
                fixed: !fk.is_empty() && ci_eq(&fk, &version_key(&i.version)),
                folder_ver,
                local_ver: i.local_ver.clone(),
                latest: i.version.clone(),
                url: i.url.clone(),
                title: i.title.clone(),
            })
        })
        .collect();
    rows.sort_by_key(|r| (r.fixed, ci_key(&r.code)));
    rows
}

fn is_https(url: &str) -> bool {
    url.get(..8).is_some_and(|h| h.eq_ignore_ascii_case("https://"))
}

/// 画面に渡す形。suggested は「版を ○○ に」に入れる版。undo_log はこの作品の版を直したときの記録（「戻す」に使う）。
/// スレッドの URL は https のものだけ渡す（javascript: などを画面のリンクにしない）
fn update_dto(r: &UpdateRow, undo_log: &str) -> Value {
    json!({
        "code": r.code, "title": r.title, "name": r.name, "path": r.path, "isArchive": r.is_archive,
        "localVer": r.local_ver, "folderVer": r.folder_ver, "latest": r.latest,
        "url": if is_https(&r.url) { r.url.as_str() } else { "" }, "fixed": r.fixed, "undoLog": undo_log,
        "suggested": if r.latest.is_empty() { String::new() } else { folder_version_text(&r.latest) },
    })
}

/// 更新の行（AS の結果がまだない・持っている作品がないときは空）。AS の結果の形が違えば Err
fn update_dtos(st: &WebState) -> Result<Vec<Value>, String> {
    if st.received_at.is_none() || st.owned.is_empty() {
        return Ok(Vec::new());
    }
    let info = from_as_rows(&st.head, &st.rows)?;
    Ok(update_rows(&st.owned, &info)
        .iter()
        .map(|r| update_dto(r, st.log_of(&r.code)))
        .collect())
}

/// AS に渡してから 24 時間たつまでで、まだ調べ終わっていなければ「調べている途中」
fn checking(st: &WebState) -> bool {
    let Some(at) = st.check_started_at.as_deref().filter(|_| !st.done) else {
        return false;
    };
    let parsed = NaiveDateTime::parse_from_str(at, NOW_FORMAT).or_else(|_| NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S%.f"));
    let Ok(t) = parsed else {
        return false;
    };
    (Local::now().naive_local() - t).num_milliseconds() < 24 * 3600 * 1000
}

// ---------- 照らし合わせの画面で使うもの ----------

/// 照らし合わせで使う AS の結果：更新で受け取ったものに、読み込んだ「気になる」の結果を重ねる
pub fn as_info_for_check(app: &App) -> AsInfo {
    let st = read_now(app);
    let mut info = AsInfo::default();
    if st.received_at.is_some()
        && let Ok(i) = from_as_rows(&st.head, &st.rows)
    {
        info = i;
    }
    if st.wish_received_at.is_some()
        && let Ok(w) = from_as_rows(&st.wish_head, &st.wish_rows)
    {
        info.merge(w);
    }
    info
}

/// 照らし合わせの行の「as」
pub fn as_dto(a: &AsItem) -> Value {
    json!({ "found": a.found, "kind": a.kind, "version": a.version, "url": if is_https(&a.url) { a.url.as_str() } else { "" } })
}

// ---------- 道順 ----------

pub(crate) fn body_get<'a>(req: &'a Req, name: &str) -> Option<&'a Value> {
    req.body.as_ref().and_then(Value::as_object).and_then(|b| get_ci(b, name))
}

pub(crate) fn body_text(req: &Req, name: &str) -> String {
    body_get(req, name).map(ps_string).unwrap_or_default()
}

fn get_updates(app: &App) -> ApiResult {
    let st = read_now(app);
    let rows = update_dtos(&st).map_err(ApiError::User)?;
    Ok(json!({
        "receivedAt": st.received_at, "ownedAt": st.owned_at, "ownedCount": st.owned.len(),
        "missingDirs": st.missing_dirs, "unreadableDirs": st.unreadable_dirs, "hasResults": st.received_at.is_some(), "rows": rows,
        "checking": checking(&st), "done": st.done, "doneAt": st.done_at, "checkStartedAt": st.check_started_at,
    })
    .into())
}

/// 裏の処理から後始末に渡すもの
struct OwnedOutput {
    owned: Vec<OwnedWork>,
    missing: Vec<String>,
    unreadable: Vec<String>,
}

/// 持っている作品を集める（裏の処理）。結果は終わったあとサーバー側で保存し、AS Patch Finder に渡す URL にする
fn post_check(app: &App, _: &Req) -> ApiResult {
    let s = settings::current(app)?;
    if s.game_dirs.is_empty() {
        return Err(ApiError::User("設定で「ゲームフォルダ」を足してください。".into()));
    }
    let links_path = app.paths.links.clone();
    let backups = app.paths.backups.clone();
    let id = app
        .jobs
        .start(
            "owned",
            Box::new(move |ctx| {
                ctx.message("ゲームフォルダを調べています…");
                let missing = s.game_dirs.iter().filter(|d| !Path::new(d).exists()).cloned().collect();
                let (cands, unreadable) = owned::game_candidates(&s.game_dirs, s.depth)?;
                ctx.check_cancel()?;
                ctx.message("持っている作品を集めています…");
                let links = owned::read_links(&links_path);
                let owned = owned_works(&s.sources, &s.bookmark_folder, &backups, &cands, s.threshold, &links).map_err(JobError::User)?;
                ctx.keep(OwnedOutput {
                    owned,
                    missing,
                    unreadable,
                });
                Ok(Value::Null)
            }),
        )
        .map_err(ApiError::User)?;
    Ok(json!({ "id": id }).into())
}

fn finish_owned(app: &App, _: Value, payload: Option<Payload>) -> Result<Value, ApiError> {
    let out = payload
        .and_then(|p| p.0.downcast::<OwnedOutput>().ok())
        .ok_or_else(|| ApiError::Bug("持っている作品の結果がありません".into()))?;
    let mut st = read_now(app);
    let now = now_text();
    st.owned = out.owned.clone();
    st.owned_at = Some(now.clone());
    st.missing_dirs = out.missing.clone();
    st.unreadable_dirs = out.unreadable.clone();
    if !out.owned.is_empty() {
        st.check_started_at = Some(now);
        st.done = false;
        st.done_at = None;
    }
    save_now(app, &st).map_err(|e| ApiError::Bug(format!("as-results.json を書けません: {e}")))?;
    if out.owned.is_empty() {
        return Err(ApiError::User(
            "RJ番号がわかる持っている作品が見つかりませんでした。設定の気になるリストとゲームフォルダを確かめてください。".into(),
        ));
    }
    let parts: Vec<String> = out
        .owned
        .iter()
        .map(|o| {
            if o.version.is_empty() {
                o.code.clone()
            } else {
                format!("{}~{}", o.code, escape_data_string(&o.version))
            }
        })
        .collect();
    let url = format!(
        "https://www.anime-sharing.com/search/#apf-owned={}&apf-return={}.{}",
        parts.join(","),
        app.port,
        app.token
    );
    if url.encode_utf16().count() > 30000 {
        return Err(ApiError::User(format!("作品が多すぎて渡せません（{} 作品）。", out.owned.len())));
    }
    Ok(json!({
        "url": url, "ownedCount": out.owned.len(), "withVersion": out.owned.iter().filter(|o| !o.version.is_empty()).count(),
        "missingDirs": out.missing, "unreadableDirs": out.unreadable,
    }))
}

fn post_as_results(app: &App, req: &Req) -> ApiResult {
    let head = body_get(req, "head").filter(|h| truthy(h));
    let Some(head) = head.filter(|_| req.body.as_ref().is_some_and(truthy)) else {
        return Err(ApiError::User("AS Patch Finder の結果ではないようです。".into()));
    };
    let head = str_list(head);
    let rows = row_list(body_get(req, "rows").unwrap_or(&Value::Null));
    let done = strict_bool(body_get(req, "done"), "done", Some(false))?;
    let count = save_as_rows(app, head, rows, done)?;
    Ok(json!({ "ok": true, "count": count }).into())
}

fn post_import(app: &App, req: &Req) -> ApiResult {
    let (head, rows) = split_tsv(&body_text(req, "text"))?;
    let count = save_as_rows(app, head, rows, true)?;
    Ok(json!({ "ok": true, "count": count }).into())
}

/// 「持っていない作品を AS で検索」の結果（AS Patch Finder で保存した TSV）を読み込む。更新の結果とは別に残す
fn post_check_as_import(app: &App, req: &Req) -> ApiResult {
    let (head, rows) = split_tsv(&body_text(req, "text"))?;
    let info = from_as_rows(&head, &rows).map_err(ApiError::User)?;
    let mut st = read_now(app);
    st.wish_head = head;
    st.wish_rows = rows;
    st.wish_received_at = Some(now_text());
    save_now(app, &st).map_err(|e| ApiError::Bug(format!("as-results.json を書けません: {e}")))?;
    Ok(json!({ "ok": true, "count": info.len() }).into())
}

/// 版を直す計画
struct VersionPlan {
    st: WebState,
    /// st.owned の中の場所
    index: usize,
    old_name: String,
    new_name: String,
}

fn version_plan(app: &App, code: &str, version: &str) -> Result<VersionPlan, ApiError> {
    let st = read_now(app);
    let Some(index) = st.owned.iter().position(|o| ci_eq(&o.code, code)) else {
        return Err(ApiError::User(
            "その作品が見つかりません。「AS で更新を調べる」をやり直してください。".into(),
        ));
    };
    let o = &st.owned[index];
    let ver = folder_version_text(version);
    let readable = "数字と . - _ で入れてください（1.10 / v1.10 / 2023-11-13 など）。";
    if ver.is_empty() {
        return Err(ApiError::User(format!("版を入れてください。{readable}")));
    }
    let ext = if Path::new(&o.path).is_file() {
        split_ext(leaf(&o.path)).1.to_string()
    } else {
        String::new()
    };
    let old_name = leaf(&o.path).to_string();
    let new_name = versioned_name(&o.name, &ver, &ext);
    if new_name == old_name {
        return Err(ApiError::User("フォルダ名は変わりません（もうその版になっています）。".into()));
    }
    if !version_reads_back(&new_name, &ver, &ext) {
        return Err(ApiError::User(format!("「{ver}」はフォルダ名の版として読めない形です。{readable}")));
    }
    Ok(VersionPlan {
        st,
        index,
        old_name,
        new_name,
    })
}

/// 持っている作品の 1 件の場所を変える（名前を変えた・戻したあと）
pub(crate) fn set_owned_path(o: &mut OwnedWork, new_path: &str) {
    let l = leaf(new_path).to_string();
    o.path = new_path.to_string();
    o.name = if Path::new(new_path).is_file() {
        // GetFileNameWithoutExtension（最後の . より前）
        l.rfind('.').map_or(l.clone(), |i| l[..i].to_string())
    } else {
        l
    };
    o.version = folder_version(&o.name);
}

fn post_preview(app: &App, req: &Req) -> ApiResult {
    let p = version_plan(app, &body_text(req, "code"), &body_text(req, "version"))?;
    Ok(json!({ "oldName": p.old_name, "newName": p.new_name }).into())
}

pub(crate) const BUSY: &str = "ほかの処理が動いています。終わるのを待ってください。";

fn post_rename(app: &App, req: &Req) -> ApiResult {
    if app.jobs.is_busy() {
        return Err(ApiError::User(BUSY.into()));
    }
    let mut p = version_plan(app, &body_text(req, "code"), &body_text(req, "version"))?;
    let path = p.st.owned[p.index].path.clone();
    app.assert_not_playing(std::slice::from_ref(&path), "フォルダ名を直してください")?;
    // 1 つの作品の名前を変える。記録・owned-links.json の書き換えは invoke_folder_rename に任せる（「フォルダ名を戻す…」で戻せる）
    if path.is_empty() || !Path::new(&path).exists() {
        return Err(ApiError::User("元のフォルダが見つかりません".into()));
    }
    let new_path = join(&parent(&path), &p.new_name);
    if !ci_eq(&p.new_name, &p.old_name) && Path::new(&new_path).exists() {
        return Err(ApiError::User("同じ名前のものがもうあります".into()));
    }
    let target = RenameTarget {
        path: path.clone(),
        old_name: p.old_name.clone(),
        new_name: p.new_name.clone(),
        new_path: new_path.clone(),
    };
    let r = rename::invoke_folder_rename(&[target], &app.paths.rename_logs, Some(&app.paths.links))
        .map_err(|e| ApiError::Bug(format!("名前を変えられません: {e}")))?;
    if r.done != 1 {
        let why = r.failed.first().map_or("名前を変えられませんでした".to_string(), |f| f.1.clone());
        return Err(ApiError::User(why));
    }
    crate::library::update_after_changes(app, &[(path.clone(), new_path.clone())], &[], &[]);
    let code = p.st.owned[p.index].code.clone();
    set_owned_path(&mut p.st.owned[p.index], &new_path);
    p.st.set_log(&code, r.log.clone());
    crate::check::clear_candidates(app);
    save_now(app, &p.st).map_err(|e| ApiError::Bug(format!("as-results.json を書けません: {e}")))?;
    let row = update_dtos(&p.st)
        .map_err(ApiError::User)?
        .into_iter()
        .find(|r| ci_eq(r["code"].as_str().unwrap_or(""), &code));
    Ok(json!({ "row": row, "log": r.log, "newName": p.new_name }).into())
}

/// フォルダ名を変えた記録で元に戻す（更新の画面・フォルダ名の画面の両方から）。更新の状態ファイルの場所も直す
pub fn undo_rename(app: &App, log: &str) -> ApiResult {
    if app.jobs.is_busy() {
        return Err(ApiError::User(BUSY.into()));
    }
    let dirs = [app.paths.rename_logs.to_string_lossy().into_owned()];
    if !fsx::path_under_dirs(log, &dirs) || !Path::new(log).is_file() {
        return Err(ApiError::User("その記録は戻せません。".into()));
    }
    let entries = rename::read_log_entries(Path::new(log)).map_err(ApiError::Bug)?;
    let r = rename::undo_folder_rename(Path::new(log), Some(&app.paths.links)).map_err(ApiError::Bug)?;
    crate::library::update_after_changes(app, &r.moves, &[], &[]);
    let mut st = read_now(app);
    for e in &entries {
        let f = |k: &str| e.as_object().and_then(|o| get_ci(o, k)).map(ps_string).unwrap_or_default();
        let (old, new) = (f("old"), f("new"));
        if old.is_empty() || !Path::new(&old).exists() || (!new.is_empty() && Path::new(&new).exists()) {
            continue;
        }
        for o in st.owned.iter_mut().filter(|o| ci_eq(&o.path, &new)) {
            set_owned_path(o, &old);
        }
    }
    if r.done > 0 {
        st.logs.retain(|(_, v)| !ci_eq(v, log));
        crate::check::clear_candidates(app);
    }
    save_now(app, &st).map_err(|e| ApiError::Bug(format!("as-results.json を書けません: {e}")))?;
    let skipped: Vec<Value> = r.skipped.iter().map(|(n, why)| json!({ "name": n, "reason": why })).collect();
    Ok(json!({ "done": r.done, "skipped": skipped }).into())
}

fn post_open_folder(app: &App, req: &Req) -> ApiResult {
    let path = body_text(req, "path");
    let s = settings::current(app)?;
    if !fsx::path_under_dirs(&path, &s.game_dirs) {
        return Err(ApiError::User("ゲームフォルダの中のものだけ開けます。".into()));
    }
    let p = Path::new(&path);
    if !p.exists() {
        return Err(ApiError::User(format!("見つかりません: {path}")));
    }
    if p.is_file() {
        crate::winsys::shell_open("explorer.exe", Some(&format!("/select,\"{path}\"")));
    } else {
        crate::winsys::shell_open("explorer.exe", Some(&format!("\"{path}\"")));
    }
    Ok(json!({ "ok": true }).into())
}

/// メニューの数：新しい版があって、まだ直していない作品の数と、遊んでいる作品の数
fn get_nav(app: &App) -> ApiResult {
    let updates = update_dtos(&read_now(app))
        .map(|rows| rows.iter().filter(|r| r["fixed"] != true).count())
        .unwrap_or(0);
    let playing = app.play().sessions.len();
    Ok(json!({ "updates": updates, "playing": playing }).into())
}

pub fn register(app: &mut App) {
    app.route("GET", "/api/updates", |app, _| get_updates(app));
    app.route("POST", "/api/updates/check", post_check);
    app.finisher("owned", finish_owned);
    app.route("POST", "/api/as-results", post_as_results);
    app.route("POST", "/api/updates/import", post_import);
    app.route("POST", "/api/updates/preview", post_preview);
    app.route("POST", "/api/updates/rename", post_rename);
    app.route("POST", "/api/updates/undo", |app, req| undo_rename(app, &body_text(req, "log")));
    app.route("POST", "/api/open-folder", post_open_folder);
    app.route("POST", "/api/check/as-import", post_check_as_import);
    app.route("GET", "/api/nav", |app, _| get_nav(app));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn versions() {
        assert_eq!(folder_version("架空の冒険2 v1.02 [RJ01000001]"), "1.02");
        assert_eq!(folder_version("game_v1_2"), "1.2");
        assert_eq!(folder_version("Ver.1.0.3"), "1.0.3");
        assert_eq!(folder_version("dev1.0"), "");
        assert_eq!(folder_version("v1.0.zip"), "");
        assert_eq!(version_key(" Ver. 1.10A "), "1.10a");
        assert_eq!(folder_version_text("2023/11/13"), "v2023-11-13");
        assert_eq!(folder_version_text("v"), "");
        assert_eq!(
            versioned_name("架空の冒険2 v1.02 [RJ01000001]", "v1.10", ""),
            "架空の冒険2 v1.10 [RJ01000001]"
        );
        assert_eq!(versioned_name("架空の冒険", "v2", ".ZIP"), "架空の冒険 v2.ZIP");
        assert!(version_reads_back("架空の冒険 v2.ZIP", "v2", ".zip"));
        assert!(!version_reads_back("架空の冒険 v最新", "v最新", ""));
    }

    #[test]
    fn patterns_are_copied_from_powershell() {
        let read = |f: &str| std::fs::read_to_string(crate::testutil::repo().join(f)).unwrap();
        let (core, upd) = (read("owned-core.ps1"), read("owned-updates.ps1"));
        // 手で書いたもの（.NET の (?i) と \w を、小文字にした名前と NET_W に変えたほかは同じ）
        let part = r"(?i)((?:(?<![a-z0-9])ver(?:sion)?\.?\s*|(?<![a-z0-9])v))(\d+(?:[._\-]\d+)*[a-z]?)(?![\w.])";
        assert!(upd.contains(&format!("'{part}'")), "owned-updates.ps1 の版の式が変わりました");
        assert!(
            upd.contains(r"'^(?i)(?:ver(?:sion)?\.?\s*|v\s*)'"),
            "owned-updates.ps1 の版の頭の式が変わりました"
        );
        let folder = r"'(?i)(?:(?<![a-z0-9])ver(?:sion)?\.?\s*|(?<![a-z0-9])v)(\d+(?:[._\-]\d+)*[a-z]?)(?![\w.])'";
        assert!(core.contains(folder), "Get-FolderVersion の式が変わりました");
        assert!(core.contains(&format!("$cur.Title = & $get $cells '{}'", patterns::AS_TITLE_COLUMN)));
    }

    #[test]
    fn as_rows() {
        let head = s(&["\u{feff}作品コード", "種類", "最新", "バージョン", "URL", "手元と比べて", "印"]);
        let rows = vec![
            s(&[" rj01000001 ", "スレッド", "", "v0.9", "https://x/old", "", "★印"]),
            s(&["RJ01000001", "スレッド", "★", "v1.10", "https://x/new", "新しい版あり"]),
            s(&["RJ01000002", "なし"]),
            s(&["", ""]),
            s(&["RJ01000003"]),
        ];
        let info = from_as_rows(&head, &rows).unwrap();
        assert_eq!(info.len(), 3);
        let a = info.get("rj01000001").unwrap();
        assert_eq!(
            (a.found, a.count, a.version.as_str(), a.url.as_str()),
            (true, 2, "v1.10", "https://x/new")
        );
        assert_eq!(a.mark, "★印");
        assert_eq!(info.get("RJ01000002").unwrap().kind, "なし");
        assert!(from_as_rows(&s(&["作品コード"]), &[]).unwrap_err().contains("「種類」"));
    }

    #[test]
    fn state_round_trip_and_broken() {
        let d = temp_dir("state");
        let p = d.join("as-results.json");
        assert_eq!(read_web_state(&p), WebState::default());
        let mut st = WebState {
            received_at: Some("2026-12-01T10:00:00".into()),
            head: s(&["作品コード", "<&'>"]),
            rows: vec![s(&["RJ01000001", "x"]), vec![]],
            owned: vec![OwnedWork {
                code: "RJ01000001".into(),
                path: r"C:\g\a".into(),
                name: "a".into(),
                version: String::new(),
            }],
            done: true,
            ..WebState::default()
        };
        st.set_log("rj01000001", "l1".into());
        st.set_log("RJ01000001", "l2".into());
        save_web_state(&p, &st).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.starts_with(r#"{"ReceivedAt":"2026-12-01T10:00:00","OwnedAt":null,"#), "{text}");
        assert!(text.contains(r"\u003c\u0026\u0027\u003e"));
        assert_eq!(read_web_state(&p), st);
        std::fs::write(&p, "{ 壊れた").unwrap();
        assert_eq!(read_web_state(&p), WebState::default());
        assert!(
            std::fs::read_dir(&d)
                .unwrap()
                .any(|e| e.unwrap().file_name().to_string_lossy().contains(".broken-"))
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn tsv_split() {
        let (h, r) = split_tsv("a\tb\r\n\r\n  \nc\td\n").unwrap();
        assert_eq!(h, s(&["a", "b"]));
        assert_eq!(r, vec![s(&["c", "d"])]);
        assert!(split_tsv(" \r\n").is_err());
    }
}

/// PowerShell 版（owned-core.ps1・owned-rename.ps1・owned-updates.ps1・owned-web-core.ps1）と同じ答えになるかの突き合わせ
#[cfg(test)]
mod ps_diff {
    use super::*;
    use crate::testutil::{Lcg, run_ps, temp_dir};

    /// 記録の区切り（文字に出てこないもの）
    const SEP: &str = "\u{1}";

    const SCRIPT: &str = r#"param([string]$Root, [string]$In, [string]$Out)
$ErrorActionPreference = 'Stop'
. (Join-Path $Root 'owned-core.ps1')
. (Join-Path $Root 'owned-rename.ps1')
. (Join-Path $Root 'owned-updates.ps1')
. (Join-Path $Root 'owned-web-core.ps1')
$inp = ConvertFrom-Json ([IO.File]::ReadAllText($In, [Text.Encoding]::UTF8))
$SEP = [string][char]1
$ver = New-Object System.Collections.Generic.List[string]
foreach ($c in $inp.ver) {
  $s = [string]$c.s; $v = [string]$c.v; $e = [string]$c.e
  $vt = ConvertTo-FolderVersionText $v
  $nn = New-VersionedName $s $vt $e
  $ver.Add(((Get-FolderVersion $s), (ConvertTo-VersionKey $s), $vt, (ConvertTo-SafeFileName $s), $nn, [int](Test-VersionReadBack $nn $vt $e)) -join $SEP)
}
$as = New-Object System.Collections.Generic.List[string]
$i = 0
foreach ($c in $inp.as) {
  try {
    $rows = @(foreach ($r in @($c.rows)) { , [string[]]@($r) })
    $info = ConvertFrom-ASRows ([string[]]@($c.head)) $rows
    foreach ($k in $info.Keys) {
      $x = $info[$k]
      $as.Add(($i, $k, [int]$x.Found, $x.Kind, $x.Version, $x.Url, $x.Title, $x.Mark, $x.Cmp, $x.LocalVer, [int]$x.Patch, $x.Count) -join $SEP)
    }
  } catch { $as.Add(($i, 'ERR', $_.Exception.Message) -join $SEP) }
  $i++
}
foreach ($c in $inp.state) {
  Save-WebState ([string]$c.out) (Read-WebState ([string]$c.in))
}
$bad = New-Object System.Collections.Generic.List[string]
$cands = Get-GameCandidates @($inp.games) 2 $bad
$links = Read-OwnedLinks ([string]$inp.links)
$owned = New-Object System.Collections.Generic.List[string]
foreach ($t in 0.3, 0.95) {
  foreach ($o in @(Get-OwnedWorks @($inp.sources) '' ([string]$inp.backups) $cands $t $links)) { $owned.Add(($t, $o.Code, $o.Path, $o.Name, $o.Version) -join $SEP) }
}
$o = [ordered]@{ ver = [string[]]$ver.ToArray(); as = [string[]]$as.ToArray(); owned = [string[]]$owned.ToArray() }
[IO.File]::WriteAllText($Out, (ConvertTo-Json -InputObject $o -Compress -Depth 3), (New-Object Text.UTF8Encoding $false))
"#;

    /// 版の文字の部品（大文字小文字・全角・.NET と Rust で小文字がちがう文字も混ぜる）
    const VER_PARTS: &[&str] = &[
        "v",
        "V",
        "ver",
        "Ver.",
        "VERSION ",
        "version",
        "_v",
        "x",
        "dev",
        "1",
        "1.02",
        "1_2",
        "10.3a",
        "2023-11-13",
        "2023/11/13",
        "１.２",
        "β",
        "a",
        "B",
        " ",
        ".",
        "[",
        "]",
        "(",
        ")",
        "RJ01000001",
        "架空の冒険",
        "\u{212A}",
        "\u{130}",
        "\u{1C5}",
        "\t",
        "...",
        "v1.0.zip",
        "最新",
        ":",
        "?",
        "_",
        "-",
        "　",
        "v 3",
        "Ver 2.1b",
        "\u{7}",
        "|",
        " v1.02",
        "_v2.0b ",
        " Ver.3 ",
        " version 10_2",
        "[v1.1]",
    ];

    fn make_text(r: &mut Lcg, parts: &[&str], max: usize) -> String {
        (0..1 + r.next(max)).map(|_| *r.pick(parts)).collect()
    }

    fn as_cases(r: &mut Lcg) -> Vec<(Vec<String>, Vec<Vec<String>>)> {
        let cols = [
            "作品コード",
            "種類",
            "見つけ方",
            "最新",
            "バージョン",
            "パッチ/翻訳",
            "URL",
            patterns::AS_TITLE_COLUMN,
            "印",
            "手元の版",
            "手元と比べて",
        ];
        let codes = [
            " rj01000001 ",
            "RJ01000001",
            "RJ01000002",
            "vj012345",
            "ｒｊ０１",
            "",
            " ",
            "RJ01000003\t",
            "架空",
        ];
        let kinds = ["スレッド", "なし", "エラー", "未検索", "", "ナシ", "コード"];
        let mut out = Vec::new();
        for k in 0..60 {
            let mut head: Vec<String> = cols.iter().map(|c| c.to_string()).collect();
            // 並びを変える・列を外す・BOM・大文字小文字・同じ名前の列
            for _ in 0..r.next(4) {
                let (a, b) = (r.next(head.len()), r.next(head.len()));
                head.swap(a, b);
            }
            if k % 7 == 3 {
                head.remove(r.next(head.len()));
            }
            if k % 5 == 1 {
                head[0] = format!("\u{feff}{}", head[0]);
            }
            if k % 6 == 2 {
                let i = head.iter().position(|h| h == "URL").unwrap_or(0);
                head[i] = "url".into();
            }
            if k % 9 == 4 {
                head.push("バージョン".into());
            }
            let rows = (0..r.next(12))
                .map(|_| {
                    let n = r.next(head.len() + 2);
                    head.iter()
                        .take(n)
                        .map(|h| match h.trim_start_matches('\u{feff}') {
                            "作品コード" => r.pick(&codes).to_string(),
                            "種類" => r.pick(&kinds).to_string(),
                            "最新" => r.pick(&["★", "", "☆"]).to_string(),
                            "パッチ/翻訳" => r.pick(&["○", "", "×"]).to_string(),
                            "手元と比べて" => r.pick(&["新しい版あり", "同じ", ""]).to_string(),
                            _ => make_text(r, VER_PARTS, 3),
                        })
                        .collect()
                })
                .collect();
            out.push((head, rows));
        }
        out
    }

    /// 状態ファイルの作り物（壊れたもの・型のちがう値も）
    fn state_cases() -> Vec<String> {
        vec![
            r#"{"ReceivedAt":"2026-12-01T10:00:00","OwnedAt":"2026-12-01T09:00:00","CheckStartedAt":"2026-12-01T09:00:01","Done":true,"DoneAt":"2026-12-01T11:00:00","Logs":{"RJ01000001":"C:\\l\\rename-1.json","rj01000002":"x"},"WishReceivedAt":"2026-12-02T10:00:00","WishHead":["作品コード","種類"],"WishRows":[["RJ01000003","なし"]],"Head":["作品コード","<&'>"],"Rows":[["RJ01000001","スレッド"],[]],"Owned":[{"Code":"RJ01000001","Path":"C:\\g\\a v1","Name":"a v1","Version":"1"}],"MissingDirs":["D:\\x"],"UnreadableDirs":[]}"#.into(),
            r#"{"receivedat":"","Done":"yes","Logs":{"A":1,"B":null,"C":[1,2]},"Head":"作品コード","Rows":[null,["a",null,["b","c"],3,true]],"Owned":{"Code":5,"Path":null},"MissingDirs":null,"WishRows":"abc","DoneAt":0}"#.into(),
            r#"{"Owned":[{"code":"RJ1"},"文字",null],"Rows":[],"Head":[],"Done":0,"Logs":true}"#.into(),
            "{ 壊れた".into(),
            String::new(),
            "{}".into(),
        ]
    }

    fn sorted_logs(mut s: WebState) -> WebState {
        s.logs.sort();
        s
    }

    #[test]
    fn same_as_powershell() {
        let d = temp_dir("psdiff-updates");
        let mut r = Lcg(20261213);
        let exts = ["", ".zip", ".ZIP", ".7z", ".rar"];
        let ver_cases: Vec<(String, String, String)> = (0..1500)
            .map(|_| {
                (
                    make_text(&mut r, VER_PARTS, 6),
                    make_text(&mut r, VER_PARTS, 3),
                    r.pick(&exts).to_string(),
                )
            })
            .collect();
        let as_cases = as_cases(&mut r);

        // 状態ファイル：PowerShell が読んで書いたもの・Rust が書いたものを PowerShell が読んで書いたもの
        let mut state_in = Vec::new();
        let mut mine_states = Vec::new();
        for (i, text) in state_cases().iter().enumerate() {
            let p = d.join(format!("state-{i}.json"));
            std::fs::write(&p, text).unwrap();
            let mine = read_web_state(&p);
            // 壊れていたら写しを作るので、読むたびに元に戻す
            std::fs::write(&p, text).unwrap();
            let rs = d.join(format!("rust-{i}.json"));
            save_web_state(&rs, &mine).unwrap();
            state_in.push(json!({ "in": p, "out": d.join(format!("ps-{i}.json")) }));
            state_in.push(json!({ "in": rs, "out": d.join(format!("psr-{i}.json")) }));
            mine_states.push((i, mine));
        }

        // 持っている作品：ゲームフォルダ・気になるリスト・ブックマークのバックアップ・確かめた対応
        let games = d.join("games");
        for n in [
            "架空の冒険2 v1.02 [RJ01000001]",
            "架空の旅路",
            "夜明けの物語 Ver.2",
            "RJ01000004 別の作品 ver2.0",
            "game_v1_3 (RJ01000005)",
            "まちがいの館",
            "data",
        ] {
            std::fs::create_dir_all(games.join(n)).unwrap();
        }
        std::fs::write(games.join("架空の宝箱 v3.zip"), "x").unwrap();
        let url = |c: &str| format!("https://www.dlsite.com/maniax/work/=/product_id/{c}.html");
        let src = d.join("list.txt");
        std::fs::write(
            &src,
            format!(
                "{} 架空の旅路\n{}\n{} 夜明けの物語\n{} まちがいの館 外伝\n",
                url("RJ01000006"),
                url("RJ01000001"),
                url("RJ01000007"),
                url("RJ01000011")
            ),
        )
        .unwrap();
        let backups = d.join("bookmark-backups");
        std::fs::create_dir_all(&backups).unwrap();
        let bm = |items: &[(&str, &str)]| {
            let children: Vec<Value> = items
                .iter()
                .map(|(c, n)| json!({ "type": "url", "name": format!("{n} | DLsite"), "url": url(c) }))
                .collect();
            json!({ "roots": { "bookmark_bar": { "name": "bar", "type": "folder", "children": children } } }).to_string()
        };
        std::fs::write(
            backups.join("Bookmarks-Edge-20261201-000000"),
            bm(&[("RJ01000008", "架空の宝箱"), ("RJ01000001", "架空の冒険2"), ("RJ01000006", "別名")]),
        )
        .unwrap();
        std::fs::write(
            backups.join("bookmarks-chrome-20261202-000000"),
            bm(&[("RJ01000012", "まちがいの館")]),
        )
        .unwrap();
        std::fs::write(backups.join("other.json"), bm(&[("RJ01000009", "架空の旅路")])).unwrap();
        let links = d.join("owned-links.json");
        let maybe = games.join("まちがいの館").to_string_lossy().into_owned();
        owned::update_links(&links, |l| {
            owned::set_link(l, "RJ01000011", &maybe, true);
            owned::set_link(l, "RJ01000012", &maybe, false);
        })
        .unwrap();
        let sources = vec![src.to_string_lossy().into_owned()];
        let game_dirs = vec![games.to_string_lossy().into_owned()];

        let input = json!({
            "ver": ver_cases.iter().map(|(s, v, e)| json!({ "s": s, "v": v, "e": e })).collect::<Vec<_>>(),
            "as": as_cases.iter().map(|(h, rows)| json!({ "head": h, "rows": rows })).collect::<Vec<_>>(),
            "state": state_in,
            "games": game_dirs,
            "sources": sources,
            "backups": backups,
            "links": links,
        });
        let ps = run_ps(SCRIPT, &input);
        let strs = |k: &str| -> Vec<String> { ps[k].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect() };

        let ver: Vec<String> = ver_cases
            .iter()
            .map(|(s, v, e)| {
                let vt = folder_version_text(v);
                let nn = versioned_name(s, &vt, e);
                let rb = (version_reads_back(&nn, &vt, e) as i32).to_string();
                [folder_version(s), version_key(s), vt, safe_file_name(s), nn, rb].join(SEP)
            })
            .collect();
        let mut as_rows = Vec::new();
        for (i, (h, rows)) in as_cases.iter().enumerate() {
            match from_as_rows(h, rows) {
                Ok(info) => {
                    for (k, x) in &info.items {
                        as_rows.push(
                            [
                                i.to_string(),
                                k.clone(),
                                (x.found as i32).to_string(),
                                x.kind.clone(),
                                x.version.clone(),
                                x.url.clone(),
                                x.title.clone(),
                                x.mark.clone(),
                                x.cmp.clone(),
                                x.local_ver.clone(),
                                (x.patch as i32).to_string(),
                                x.count.to_string(),
                            ]
                            .join(SEP),
                        );
                    }
                }
                Err(e) => as_rows.push([i.to_string(), "ERR".into(), e].join(SEP)),
            }
        }
        // PowerShell の @{} は並びが決まらないので、並べ替えて比べる
        as_rows.sort();
        let mut ps_as = strs("as");
        ps_as.sort();
        let (cands, _) = owned::game_candidates(&game_dirs, 2).unwrap();
        let links_read = owned::read_links(&links);
        let mut owned_rows = Vec::new();
        for t in [0.3, 0.95] {
            for o in owned_works(&sources, "", &backups, &cands, t, &links_read).unwrap() {
                owned_rows.push([t.to_string(), o.code, o.path, o.name, o.version].join(SEP));
            }
        }

        let mut report = Vec::new();
        for (what, mine, theirs) in [
            ("版", &ver, strs("ver")),
            ("AS の結果", &as_rows, ps_as),
            ("持っている作品", &owned_rows, strs("owned")),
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
        for (i, mine) in &mine_states {
            for kind in ["ps", "psr"] {
                let theirs = read_web_state(&d.join(format!("{kind}-{i}.json")));
                if sorted_logs(theirs.clone()) != sorted_logs(mine.clone()) {
                    report.push(format!("状態ファイル {kind}-{i}：\n  Rust {mine:?}\n  PS   {theirs:?}"));
                }
            }
        }
        // 確かめたいことが入っているか（作り物が偏っていないか）
        let readable = ver.iter().filter(|v| !v.starts_with(SEP)).count();
        assert!(readable > 300, "版が読める名前が少なすぎます（{readable} 件）");
        assert!(as_rows.iter().any(|x| x.contains("ERR")) && as_rows.iter().any(|x| x.contains("見つかった")));
        assert!(owned_rows.len() >= 10, "{owned_rows:?}");
        assert!(report.is_empty(), "PowerShell 版とちがいます\n{}", report.join("\n"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
