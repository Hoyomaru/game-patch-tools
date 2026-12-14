// 新しい版を取り込む（owned-import.ps1 と、owned-web-routes.ps1 の /api/updates/new-version*・後始末 'new-version'）。
// 落としたアーカイブを古い版の横に展開し、セーブを引き継いで古い版を片付け、フォルダ名の版を新しくします。ネットには何も送りません。
// 展開のしかた：
//   ・zip はこの exe で読む（名前は UTF-8 の印があれば UTF-8、なければ日本語の Windows の CP932。.NET の ZipFile と同じく、
//     圧縮は「なし」と deflate だけ）
//   ・7z・rar は 7-Zip か NanaZip があればそれで、なければ Windows に入っている tar.exe（libarchive）で
// ライブラリ（段 5）ができたら、遊んでいる途中の作品は断り（Assert-NotPlaying）、取り込んだあとに目録も直す（Update-LibraryAfterChanges）。
// 「重なった作品」の一覧から消えたものを外すのは段 6

use crate::dedupe::{self, DedupeGroup, DedupeItem, Remover, SaveInfo};
use crate::fsx;
use crate::jobs::{JobCtx, JobError, JobId, JobResult, Payload};
use crate::owned::leaf;
use crate::rename::{join, parent};
use crate::server::{ApiError, ApiResult, App, Req};
use crate::settings;
use crate::title::{ci_eq, ci_is_match};
use crate::updates::{self, BUSY, OwnedWork, body_text, folder_version_text, version_reads_back, versioned_name};
use crate::values::fold_ordinal;
use crate::winsys;
use chrono::{Local, TimeZone};
use fancy_regex::Regex;
use owned_core::pathsep::{SEP, SEP_STR};
use platform::sys::HideWindow;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufReader, Read, Write};
use std::path::{Component, Path};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 展開の途中に置く作業用のフォルダの名前の頭（古い版と同じフォルダに作る。最後は名前を変えるだけで済むように）
pub const TEMP_PREFIX: &str = ".gpt-import-";
/// アーカイブの中で数えないもの（Mac の付けるもの、エクスプローラーの付けるもの）
const JUNK_DIRS: [&str; 1] = ["__MACOSX"];
const JUNK_FILES: [&str; 3] = ["desktop.ini", "Thumbs.db", ".DS_Store"];

const OTHER_TOOL: &str = "ほかのツール（7-Zip など）で展開して、「展開したフォルダを選ぶ」で選んでください。";

// ---------- 展開のしかた ----------

/// Windows に入っている tar.exe（bsdtar）。Git などの GNU tar を拾わないよう、場所を決めて使う
fn tar_path() -> Option<String> {
    let root = std::env::var("SystemRoot").ok()?;
    let p = join(&root, "System32\\tar.exe");
    Path::new(&p).is_file().then_some(p)
}

/// 7-Zip（7z.exe）か NanaZip（NanaZipC.exe）
fn seven_zip_path() -> Option<String> {
    for var in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        let Ok(pf) = std::env::var(var) else { continue };
        if pf.is_empty() {
            continue;
        }
        let p = join(&pf, "7-Zip\\7z.exe");
        if Path::new(&p).is_file() {
            return Some(p);
        }
    }
    // NanaZip（ストアのアプリ）は WindowsApps の実行エイリアスで呼べる（エイリアスは開けないので、あるかだけ見る）
    let local = std::env::var("LOCALAPPDATA").ok().filter(|s| !s.is_empty())?;
    let n = join(&local, "Microsoft\\WindowsApps\\NanaZipC.exe");
    fs::symlink_metadata(&n).is_ok().then_some(n)
}

/// 7-Zip をどう探すか（テストでは決めて渡す）
#[derive(Debug, Clone)]
pub enum SevenZip {
    /// 探す
    Auto,
    /// この場所のもの（None なら使わない。テスト用）
    #[cfg(test)]
    Use(Option<String>),
}

impl SevenZip {
    fn resolve(&self) -> Option<String> {
        match self {
            SevenZip::Auto => seven_zip_path(),
            #[cfg(test)]
            SevenZip::Use(p) => p.clone().filter(|s| !s.is_empty()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Extractor {
    Zip,
    SevenZip(String),
    Tar(String),
    Nothing,
}

fn extractor(archive: &str, sz: Option<String>) -> Extractor {
    if archive.len() >= 4 && archive.is_char_boundary(archive.len() - 4) && archive[archive.len() - 4..].eq_ignore_ascii_case(".zip") {
        return Extractor::Zip;
    }
    if let Some(s) = sz {
        return Extractor::SevenZip(s);
    }
    match tar_path() {
        Some(t) => Extractor::Tar(t),
        None => Extractor::Nothing,
    }
}

static PART_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.part0*(\d+)\.rar$").unwrap());
static SPLIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.(\d{3}|z\d{2}|r\d{2})$").unwrap());
static ARCHIVE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.(zip|7z|rar)$").unwrap());

/// 取り込めるアーカイブの名前か。だめなら理由
pub fn archive_problem(path: &str) -> Option<&'static str> {
    let name = leaf(path);
    if let Some(n) = crate::title::ci_capture1(&PART_RE, name)
        && n.parse::<u64>().map_or(true, |v| v > 1)
    {
        return Some("分割したアーカイブの 2 つ目以降です。1 つ目（.part1.rar など）を選んでください。");
    }
    if ci_is_match(&SPLIT_RE, name) {
        return Some(
            "分割したアーカイブ（.001・.z01 など）は展開できません。ほかのツールで展開して、「展開したフォルダを選ぶ」で選んでください。",
        );
    }
    if !ci_is_match(&ARCHIVE_RE, name) {
        return Some("取り込めるのは zip・7z・rar のアーカイブか、展開したフォルダです。");
    }
    None
}

static PASSWORD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"passphrase|encrypt|wrong password").unwrap());
static SPACE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"no space|disk full|not enough space").unwrap());
static FILENAME_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"unreadable filename|failed to open").unwrap());
static BROKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"unrecognized archive format|truncated|damaged|corrupt|invalid|bad .* header|unsupported|can ?not open the file as archive|is not archive|unexpected end|data error|crc failed|headers error",
    )
    .unwrap()
});
static DELAYED_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"error exit delayed").unwrap());

/// 展開のエラーの文（tar.exe・7-Zip）を、することがわかる文にする
pub fn expand_error(err: &str) -> String {
    if ci_is_match(&PASSWORD_RE, err) {
        return format!("パスワード付きのアーカイブは展開できません。{OTHER_TOOL}");
    }
    if ci_is_match(&SPACE_RE, err) {
        return "ドライブの空きが足りないので、展開できませんでした。古い版と同じドライブの空きを増やしてください。".into();
    }
    if ci_is_match(&FILENAME_RE, err) {
        return format!(
            "名前に、この PC の文字コードで表せない文字（♥ など）があるので、Windows の機能では展開できませんでした。7-Zip か NanaZip を入れると展開できます。または、{OTHER_TOOL}"
        );
    }
    if ci_is_match(&BROKEN_RE, err) {
        return format!("アーカイブが壊れているか、読めない形式です。落とし直すか、{OTHER_TOOL}");
    }
    let last = err
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .rfind(|l| !l.trim().is_empty() && !ci_is_match(&DELAYED_RE, l))
        .unwrap_or("");
    format!("展開できませんでした（{}）。{OTHER_TOOL}", last.trim())
}

// ---------- 展開 ----------

/// 進み具合（done / total）を数えて裏の処理に知らせる
struct Prog<'a, 'b> {
    ctx: Option<&'a JobCtx<'b>>,
    done: i64,
    total: i64,
}

impl Prog<'_, '_> {
    fn set_total(&mut self, total: i64) {
        self.total = total;
        self.done = 0;
        self.show();
    }
    fn step(&mut self) {
        self.done += 1;
        self.show();
    }
    fn finish(&mut self) {
        self.done = self.total;
        self.show();
    }
    fn show(&self) {
        if let Some(c) = self.ctx {
            c.progress(self.done, self.total);
        }
    }
    fn cancelled(&self) -> bool {
        self.ctx.is_some_and(|c| c.cancelled())
    }
    fn say(&self, text: &str) {
        if let Some(c) = self.ctx {
            c.message(text);
        }
    }
}

struct ExtractOut {
    code: i32,
    /// 進み具合でない標準出力の空でない行の数
    out_count: i64,
    /// 標準エラーの行（最後の 30 行まで）
    err: String,
}

/// バイト列を行に分ける（.NET の ReadLine と同じく \r・\n・\r\n で区切る）。区切りごとに send を呼ぶ
fn read_lines(mut r: impl Read, mut send: impl FnMut(String)) {
    let mut r = BufReader::new(&mut r);
    let mut line: Vec<u8> = Vec::new();
    let mut after_cr = false;
    let mut buf = [0u8; 8192];
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        for &b in &buf[..n] {
            if after_cr && b == b'\n' {
                after_cr = false;
                continue;
            }
            after_cr = b == b'\r';
            if b == b'\r' || b == b'\n' {
                send(winsys::decode_oem(&line));
                line.clear();
            } else {
                line.push(b);
            }
        }
    }
    if !line.is_empty() {
        send(winsys::decode_oem(&line));
    }
}

/// 展開のコマンドを動かす。標準出力・標準エラーの行のうち progress（大文字小文字を区別しない頭）に当たるものを数えて進める。
/// 「やめる」が頼まれたら止めて Err(Cancelled)
fn run_extract(exe: &str, args: &[&str], prog: &mut Prog, progress: Option<&str>) -> Result<ExtractOut, JobError> {
    // パスワードを聞かれても答えない（標準入力は空）
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .hide_window()
        .spawn()
        .map_err(|e| JobError::User(format!("展開のコマンドを動かせません（{}）。{OTHER_TOOL}", fsx::error_text(&e))))?;
    let (tx, rx) = mpsc::channel::<(usize, Option<String>)>();
    let mut readers = Vec::new();
    for (k, pipe) in [
        (0usize, child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>)),
        (1, child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)),
    ] {
        let tx = tx.clone();
        readers.push(std::thread::spawn(move || {
            if let Some(p) = pipe {
                read_lines(p, |l| {
                    let _ = tx.send((k, Some(l)));
                });
            }
            let _ = tx.send((k, None));
        }));
    }
    drop(tx);
    let mut errs: Vec<String> = Vec::new();
    let mut out_count = 0;
    let mut open = 2;
    while open > 0 {
        if prog.cancelled() {
            let _ = child.kill();
            let until = Instant::now() + Duration::from_secs(10);
            while Instant::now() < until && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(50));
            }
            return Err(JobError::Cancelled);
        }
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok((_, None)) => open -= 1,
            Ok((k, Some(line))) => {
                let head =
                    progress.filter(|p| line.len() >= p.len() && line.is_char_boundary(p.len()) && line[..p.len()].eq_ignore_ascii_case(p));
                if head.is_some() {
                    prog.step();
                } else if k == 1 {
                    errs.push(line);
                    if errs.len() > 30 {
                        errs.remove(0);
                    }
                } else if !line.trim().is_empty() {
                    out_count += 1;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let status = child
        .wait()
        .map_err(|e| JobError::Bug(format!("展開のコマンドを待てません: {e}")))?;
    for r in readers {
        let _ = r.join();
    }
    Ok(ExtractOut {
        code: status.code().unwrap_or(-1),
        out_count,
        err: errs.join("\n"),
    })
}

/// 作業用に作ったフォルダを消す（作ったものなので、ごみ箱には送らない）。消せなくても止まらない
fn remove_temp(dir: &str) {
    if !dir.is_empty() && Path::new(dir).is_dir() {
        let _ = dedupe::force_remove(dir);
    }
}

const ZIP_BROKEN: &str = "パスワード付きか、壊れているか、読めない形式のアーカイブです。落とし直すか、ほかのツール（7-Zip など）で展開して、「展開したフォルダを選ぶ」で選んでください。";

fn zip_error(e: zip::result::ZipError) -> JobError {
    match e {
        zip::result::ZipError::Io(io) if io.kind() != std::io::ErrorKind::UnexpectedEof => JobError::User(fsx::error_text(&io)),
        _ => JobError::User(ZIP_BROKEN.into()),
    }
}

/// アーカイブの中の名前が Windows で使えるか（.NET Framework の GetFullPath が断るもの：" < > | ? * と制御文字、2 文字目より後ろの :）
fn usable_entry_path(combined: &str) -> bool {
    !combined.chars().any(|c| c < ' ' || "\"<>|?*".contains(c)) && !combined.char_indices().any(|(i, c)| c == ':' && i != 1)
}

/// zip を展開する。先に全部の名前を確かめ、外へ書き出す名前（..\・ドライブ名など）があれば何も書かない
fn expand_zip(archive: &str, dest: &str, prog: &mut Prog) -> Result<(), JobError> {
    let root = format!(
        "{}\\",
        fsx::full_path(dest)
            .ok_or_else(|| JobError::Bug(format!("展開先が使えません: {dest}")))?
            .trim_end_matches(SEP)
    );
    let f = fs::File::open(archive).map_err(|e| JobError::User(fsx::error_text(&e)))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(f)).map_err(zip_error)?;
    // パスワード付きは、中身を確かめずに書き出さないよう、先に暗号の印（汎用フラグの 1 ビット目）を見る
    let mut names: Vec<String> = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let e = zip.by_index_raw(i).map_err(zip_error)?;
        let flags = e.flags().as_u16();
        if flags & 1 != 0 {
            return Err(JobError::User(format!("パスワード付きのアーカイブは展開できません。{OTHER_TOOL}")));
        }
        let raw = e.name_raw();
        names.push(if flags & 0x0800 != 0 {
            String::from_utf8_lossy(raw).into_owned()
        } else {
            winsys::decode_codepage(raw, 932)
        });
    }
    // (中の番号, 書き出す場所, フォルダか)
    let mut todo: Vec<(usize, String, bool)> = Vec::new();
    let root_fold = fold_ordinal(&root);
    for (i, name) in names.iter().enumerate() {
        let rel = name.replace(['/', '\\'], SEP_STR);
        if rel.trim_matches(SEP).is_empty() {
            continue;
        }
        // Path.Combine：rel がドライブや \ から始まれば rel のまま
        let rooted = rel.starts_with(SEP) || rel.chars().nth(1) == Some(':');
        let combined = if rooted { rel.clone() } else { format!("{root}{rel}") };
        let full = usable_entry_path(&combined)
            .then(|| fsx::full_path(&combined))
            .flatten()
            .ok_or_else(|| {
                JobError::User(format!(
                    "アーカイブの中に Windows で使えない名前があるので、展開しませんでした（{rel}）。"
                ))
            })?;
        if !fold_ordinal(&full).starts_with(&root_fold) {
            return Err(JobError::User(
                "アーカイブの中に外へ書き出す名前（..\\ など）があるので、展開しませんでした。".into(),
            ));
        }
        todo.push((i, full, rel.ends_with(SEP)));
    }
    prog.set_total(todo.len() as i64);
    fs::create_dir_all(dest).map_err(|e| JobError::User(fsx::error_text(&e)))?;
    let io = |e: std::io::Error| JobError::User(fsx::error_text(&e));
    for (i, full, is_dir) in todo {
        if prog.cancelled() {
            return Err(JobError::Cancelled);
        }
        if is_dir {
            fs::create_dir_all(&full).map_err(io)?;
        } else {
            if let Some(p) = Path::new(&full).parent() {
                fs::create_dir_all(p).map_err(io)?;
            }
            let mut entry = zip.by_index(i).map_err(zip_error)?;
            let modified = entry.last_modified();
            let mut out = fs::File::create(&full).map_err(io)?;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = entry.read(&mut buf).map_err(|_| JobError::User(ZIP_BROKEN.into()))?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n]).map_err(io)?;
            }
            // .NET の ExtractToFile と同じく、中の日時（ローカル時刻）を書いた日時にする
            if let Some(t) = modified.and_then(|m| {
                Local
                    .with_ymd_and_hms(
                        i32::from(m.year()),
                        u32::from(m.month()),
                        u32::from(m.day()),
                        u32::from(m.hour()),
                        u32::from(m.minute()),
                        u32::from(m.second()),
                    )
                    .earliest()
            }) {
                let _ = out.set_modified(t.into());
            }
        }
        prog.step();
    }
    Ok(())
}

/// 7-Zip（NanaZip）で展開する。-p に違う文字を渡しておき、パスワード付きは聞かずに失敗させる
fn expand_seven_zip(exe: &str, archive: &str, dest: &str, prog: &mut Prog) -> Result<(), JobError> {
    let list = run_extract(exe, &["l", "-ba", "-pX", archive], prog, None)?;
    if list.code != 0 {
        return Err(JobError::User(expand_error(&list.err)));
    }
    prog.set_total(list.out_count);
    fs::create_dir_all(dest).map_err(|e| JobError::User(fsx::error_text(&e)))?;
    let out = format!("-o{dest}");
    let r = run_extract(exe, &["x", "-y", "-bb1", "-bsp0", "-pX", &out, archive], prog, Some("- "))?;
    if r.code != 0 {
        return Err(JobError::User(expand_error(&r.err)));
    }
    Ok(())
}

/// Windows の tar.exe で展開する（7-Zip がないとき）。-v の「x 名前」の行で進み具合を数える
fn expand_tar(exe: &str, archive: &str, dest: &str, prog: &mut Prog) -> Result<(), JobError> {
    let list = run_extract(exe, &["-tf", archive], prog, None)?;
    if list.code != 0 {
        return Err(JobError::User(expand_error(&list.err)));
    }
    prog.set_total(list.out_count);
    fs::create_dir_all(dest).map_err(|e| JobError::User(fsx::error_text(&e)))?;
    let r = run_extract(exe, &["-xvf", archive, "-C", dest], prog, Some("x "))?;
    if r.code != 0 {
        return Err(JobError::User(expand_error(&r.err)));
    }
    Ok(())
}

/// archive を dest（まだないこと）へ展開する。失敗した・やめたときは dest を消してから Err
fn expand_archive(archive: &str, dest: &str, prog: &mut Prog, seven_zip: &SevenZip) -> Result<(), JobError> {
    if Path::new(dest).exists() {
        return Err(JobError::User(format!("展開先がもうあります: {dest}")));
    }
    let r = match extractor(archive, seven_zip.resolve()) {
        Extractor::Zip => expand_zip(archive, dest, prog),
        Extractor::SevenZip(exe) => expand_seven_zip(&exe, archive, dest, prog),
        Extractor::Tar(exe) => expand_tar(&exe, archive, dest, prog),
        Extractor::Nothing => Err(JobError::User(
            "7z・rar を展開できるものがありません。7-Zip か NanaZip を入れるか、ほかのツールで展開して、「展開したフォルダを選ぶ」で選んでください。".into(),
        )),
    };
    match r {
        Ok(()) => {
            prog.finish();
            Ok(())
        }
        Err(e) => {
            remove_temp(dest);
            Err(e)
        }
    }
}

/// 展開したものの中身の場所：中が 1 つのフォルダだけ（数えないものは除く）で、そこがゲームの印のあるフォルダでなければ、その中へ入る（3 階層まで）。
/// 「作品.zip の中の 作品\Game.exe」を「新しい名前\作品\Game.exe」にしないため
pub fn content_root(dir: &str) -> String {
    let mut cur = dir.to_string();
    for _ in 0..3 {
        if dedupe::is_game_folder(&cur) {
            break;
        }
        let Ok(rd) = fs::read_dir(&cur) else { break };
        let (mut files, mut dirs) = (0, Vec::new());
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir() || (t.is_symlink() && e.path().is_dir()));
            if is_dir {
                if !JUNK_DIRS.iter().any(|j| ci_eq(j, &name)) {
                    dirs.push(join(&cur, &name));
                }
            } else if !JUNK_FILES.iter().any(|j| ci_eq(j, &name)) {
                files += 1;
            }
        }
        if files > 0 || dirs.len() != 1 {
            break;
        }
        cur = dirs.remove(0);
    }
    cur
}

/// 3 階層下までにゲームの印のあるフォルダがあるか
pub fn has_game(dir: &str) -> bool {
    dedupe::is_game_folder(&dedupe::game_root(dir))
}

pub use crate::rename::same_or_under;

/// [IO.Path]::GetPathRoot（"C:\"・"\\server\share\" など）
fn path_root(p: &str) -> String {
    let mut s = String::new();
    for c in Path::new(p).components() {
        match c {
            Component::Prefix(x) => s.push_str(&x.as_os_str().to_string_lossy()),
            Component::RootDir => s.push(SEP),
            _ => break,
        }
    }
    s
}

/// GetFileNameWithoutExtension
fn name_without_ext(path: &str) -> String {
    let l = leaf(path);
    l.rfind('.').map_or(l, |i| &l[..i]).to_string()
}

// ---------- 計画と取り込み ----------

#[derive(Debug, Clone)]
pub struct ImportPlan {
    pub code: String,
    pub old_path: String,
    pub old_is_archive: bool,
    pub old_saves: Option<SaveInfo>,
    pub old_can_recycle: bool,
    pub source: String,
    pub source_is_archive: bool,
    pub source_can_recycle: bool,
    pub new_name: String,
    pub new_path: String,
}

/// 取り込みの計画。owned は持っている作品の 1 件。source は落としたアーカイブか、展開したフォルダ。だめなら Err（することがわかる文）
pub fn import_plan(owned: &OwnedWork, source: &str, version: &str, game_dirs: &[String]) -> Result<ImportPlan, String> {
    let old = owned.path.trim_end_matches(SEP).to_string();
    if old.is_empty() || !Path::new(&old).exists() {
        return Err("古い版が見つかりません。「AS で更新を調べる」をやり直してください。".into());
    }
    if !fsx::path_under_dirs(&old, game_dirs) {
        return Err("古い版が設定のゲームフォルダの中にないので、取り込めません。".into());
    }
    let source = source.trim();
    if source.is_empty() {
        return Err("取り込むアーカイブか、展開したフォルダを選んでください。".into());
    }
    let source = fsx::full_path(source)
        .ok_or_else(|| format!("その場所は使えません: {source}"))?
        .trim_end_matches(SEP)
        .to_string();
    let is_file = Path::new(&source).is_file();
    if !is_file && !Path::new(&source).is_dir() {
        return Err(format!("見つかりません: {source}"));
    }

    let old_is_archive = Path::new(&old).is_file();
    let readable = "数字と . - _ で入れてください（1.10 / v1.10 / 2023-11-13 など）。";
    let ver = folder_version_text(version);
    if ver.is_empty() {
        return Err(format!("新しい版を入れてください。{readable}"));
    }
    let old_name = if old_is_archive {
        name_without_ext(&old)
    } else {
        leaf(&old).to_string()
    };
    let new_name = versioned_name(&old_name, &ver, "");
    if !version_reads_back(&new_name, &ver, "") {
        return Err(format!("「{ver}」はフォルダ名の版として読めない形です。{readable}"));
    }
    let new_path = join(&parent(&old), &new_name);
    if ci_eq(&new_path, &old) {
        return Err("古い版と同じ名前になります。新しい版を入れてください。".into());
    }

    if is_file {
        if let Some(why) = archive_problem(&source) {
            return Err(why.into());
        }
    } else {
        if same_or_under(&source, &old) || same_or_under(&old, &source) {
            return Err(
                "古い版のフォルダ（とその中・それを含むフォルダ）は選べません。新しい版を展開したフォルダを選んでください。".into(),
            );
        }
        if game_dirs.iter().any(|g| !g.is_empty() && same_or_under(g, &source)) {
            return Err("ゲームフォルダそのもの（とそれを含むフォルダ）は選べません。".into());
        }
        if !ci_eq(&path_root(&source), &path_root(&old)) {
            return Err(
                "古い版と別のドライブのフォルダは取り込めません。アーカイブを選ぶか、フォルダを古い版と同じドライブへ移してから選んでください。"
                    .into(),
            );
        }
        if !has_game(&source) {
            return Err("そのフォルダにはゲームが見つかりません（.exe・www などがありません）。".into());
        }
    }
    // 展開したフォルダが、もう新しい名前で古い版の横にあるときは、それを使う
    let in_place = !is_file && ci_eq(&source, &new_path);
    if !in_place && Path::new(&new_path).exists() {
        return Err(format!("同じ名前のものがもうあります: {new_name}"));
    }
    Ok(ImportPlan {
        code: owned.code.clone(),
        old_saves: if old_is_archive { None } else { dedupe::saves_of(&old) },
        old_can_recycle: dedupe::recycle_available(&old),
        source_can_recycle: is_file && dedupe::recycle_available(&source),
        old_path: old,
        old_is_archive,
        source,
        source_is_archive: is_file,
        new_name,
        new_path,
    })
}

#[derive(Debug, Clone, Default)]
pub struct ImportResult {
    pub new_path: String,
    pub old_path: String,
    pub old_removed: bool,
    /// ごみ箱へ送った
    pub old_recycled: bool,
    pub saves_backed_up: usize,
    pub saves_copied: usize,
    pub save_backup_dir: String,
    /// 消した記録（なければ空）
    pub log: String,
    pub archive_removed: bool,
    pub notes: Vec<String>,
}

/// 取り込みのしかた
pub struct ImportOptions<'a> {
    /// true：重なった作品と同じく、セーブを退避して新しい版へ写し、古い版を消す / false：新しい版にセーブを写すだけ
    pub recycle_old: bool,
    /// ごみ箱が使えない場所の古い版も消してよいか（元に戻せない）
    pub hard_ok: bool,
    /// 全部うまくいったときだけ、落としたアーカイブをごみ箱へ（ごみ箱が使えない場所なら送らずに知らせる）
    pub recycle_archive: bool,
    pub log_dir: &'a Path,
    pub links_path: Option<&'a Path>,
    pub save_backup_dir: Option<&'a Path>,
    pub remover: &'a Remover,
    pub seven_zip: SevenZip,
}

/// 取り込む。新しい版を置く前の失敗・やめたときは、古い版に触らずに Err。置いたあとの失敗（古い版を消せないなど）は notes で知らせる
pub fn invoke_import(plan: &ImportPlan, o: &ImportOptions, ctx: Option<&JobCtx>) -> Result<ImportResult, JobError> {
    let (old, new) = (plan.old_path.as_str(), plan.new_path.as_str());
    let mut prog = Prog { ctx, done: 0, total: 0 };
    let mut out = ImportResult {
        new_path: new.to_string(),
        old_path: old.to_string(),
        ..Default::default()
    };

    // ---- 始める前に確かめ直す ----
    if !Path::new(old).exists() {
        return Err(JobError::User("古い版が見つかりません。".into()));
    }
    let in_place = !plan.source_is_archive && ci_eq(&plan.source, new);
    if !in_place && Path::new(new).exists() {
        return Err(JobError::User(format!("同じ名前のものがもうあります: {}", plan.new_name)));
    }
    if !Path::new(&plan.source).exists() {
        return Err(JobError::User(format!("見つかりません: {}", plan.source)));
    }
    if o.recycle_old && !plan.old_can_recycle && !o.hard_ok {
        return Err(JobError::User(
            "古い版はごみ箱が使えない場所（USB メモリやネットワークのドライブなど）にあり、消すと元に戻せません。消してよいか確かめてから、もう一度押してください。".into(),
        ));
    }

    // ---- 1. 新しい版を古い版の横に置く ----
    if plan.source_is_archive {
        let tmp = join(&parent(old), &format!("{TEMP_PREFIX}{}", Local::now().format("%Y%m%d-%H%M%S-%3f")));
        prog.say("展開しています…");
        expand_archive(&plan.source, &tmp, &mut prog, &o.seven_zip)?;
        let placed = (|| {
            let content = content_root(&tmp);
            if !has_game(&content) {
                return Err(JobError::User(
                    "アーカイブの中にゲームが見つかりませんでした（.exe・www などがありません）。パッチだけのアーカイブかもしれません。古い版はそのままです。".into(),
                ));
            }
            if prog.cancelled() {
                return Err(JobError::Cancelled);
            }
            if Path::new(new).exists() {
                return Err(JobError::User(format!("同じ名前のものがもうあります: {}", plan.new_name)));
            }
            winsys::move_no_replace(Path::new(&content), Path::new(new)).map_err(|e| JobError::User(fsx::error_text(&e)))
        })();
        remove_temp(&tmp);
        placed?;
    } else if !in_place {
        prog.say("フォルダを移しています…");
        winsys::move_no_replace(Path::new(&plan.source), Path::new(new)).map_err(|e| {
            JobError::User(format!(
                "展開したフォルダを移せませんでした（{}）。そのフォルダを開いているアプリを閉じてください。",
                fsx::error_text(&e)
            ))
        })?;
    }
    // ここから先は「やめる」を見ない（新しい版はもう置いたので、終わりまで進める）

    // ---- 2. セーブと古い版 ----
    if o.recycle_old {
        prog.say("古い版のセーブを退避して、古い版を消しています…");
        let keep = DedupeItem::new(new, false);
        let mut del = DedupeItem::new(old, plan.old_is_archive);
        del.delete = true;
        del.can_recycle = plan.old_can_recycle;
        del.size = if plan.old_is_archive {
            fs::metadata(old).map_or(-1, |m| m.len() as i64)
        } else {
            dedupe::scan_of(old).size as i64
        };
        let group = DedupeGroup {
            key: plan.new_name.clone(),
            items: vec![keep, del],
            ..Default::default()
        };
        let r = dedupe::dedupe_delete(&[group], o.log_dir, o.links_path, o.remover, "copy", o.save_backup_dir)
            .map_err(|e| JobError::Bug(format!("古い版を消す記録を書けません: {e}")))?;
        out.old_removed = r.done >= 1;
        out.saves_backed_up = r.saves_backed_up;
        out.saves_copied = r.saves_copied;
        out.save_backup_dir = r.save_backup_dir;
        out.log = r.log;
        out.notes.extend(r.save_notes);
        for (_, why) in r.failed {
            out.notes.push(format!(
                "古い版を消せませんでした（{why}）。新しい版は置いてあります。古い版は「重なった作品」で消せます。"
            ));
        }
    } else if !plan.old_is_archive
        && let Some(saves) = dedupe::saves_of(old)
    {
        if saves.too_big {
            out.notes
                .push("古い版のセーブらしいものが 1 GB を超える（か多すぎる）ので、写していません。".into());
        } else if dedupe::saves_of(new).is_some() {
            out.notes.push(
                "新しい版にもうセーブがあるので、古い版のセーブは写していません（混ぜると、片方のセーブが見えなくなることがあるため）。古い版は残してあります。".into(),
            );
        } else {
            prog.say("セーブを写しています…");
            let rels = dedupe::save_target_rels(old, &saves.files, new);
            match dedupe::copy_save_files(old, &saves.files, new, Some(&rels)) {
                Ok((c, _)) => out.saves_copied = c,
                Err(e) => out.notes.push(format!("セーブを写せませんでした（{e}）。古い版に残っています。")),
            }
        }
    }

    // ---- 3. 落としたアーカイブ ----
    if o.recycle_archive && plan.source_is_archive && Path::new(&plan.source).exists() {
        if o.recycle_old && !out.old_removed {
            out.notes.push("古い版を消せなかったので、落としたアーカイブは残しました。".into());
        } else if !plan.source_can_recycle {
            out.notes
                .push("落としたアーカイブはごみ箱が使えない場所にあるので、残しました。".into());
        } else {
            match (o.remover)(&plan.source, true, true) {
                Ok(()) => out.archive_removed = true,
                Err(e) => out.notes.push(format!("落としたアーカイブをごみ箱へ送れませんでした（{e}）。")),
            }
        }
    }
    out.old_recycled = out.old_removed && plan.old_can_recycle;
    Ok(out)
}

// ---------- 道順 ----------

/// 取り込むもの：作品（code）と、新しい版（source：アーカイブか展開したフォルダ）と、フォルダ名に入れる版
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewVersion {
    pub code: String,
    pub source: String,
    pub version: String,
}

impl NewVersion {
    fn of(req: &Req) -> NewVersion {
        NewVersion {
            code: body_text(req, "code"),
            source: body_text(req, "source"),
            version: body_text(req, "version"),
        }
    }
}

/// 取り込みの計画（持っている作品を状態ファイルから探してから）
fn new_version_plan(app: &App, nv: &NewVersion) -> Result<ImportPlan, ApiError> {
    let st = updates::read_now(app);
    let Some(o) = st.owned.iter().find(|o| ci_eq(&o.code, &nv.code)) else {
        return Err(ApiError::User(
            "その作品が見つかりません。「AS で更新を調べる」をやり直してください。".into(),
        ));
    };
    let s = settings::current(app)?;
    let plan = import_plan(o, &nv.source, &nv.version, &s.game_dirs).map_err(ApiError::User)?;
    app.assert_not_playing(std::slice::from_ref(&plan.old_path), "取り込んでください")?;
    Ok(plan)
}

/// 取り込みの下見（POST /api/updates/new-version/preview の中身）
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewVersionPreview {
    pub old_name: String,
    pub old_is_archive: bool,
    pub new_name: String,
    pub source_name: String,
    pub source_is_archive: bool,
    pub old_can_recycle: bool,
    pub source_can_recycle: bool,
    /// 古い版のセーブ（なければ None）
    pub old_saves: Option<OldSaves>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OldSaves {
    pub count: i64,
    pub latest: String,
    /// 多すぎて写さない
    pub too_big: bool,
}

fn post_preview(app: &App, req: &Req) -> ApiResult {
    Ok(json!(preview_new_version(app, &NewVersion::of(req))?).into())
}

/// 新しい版を取り込んだら何が起きるか（何も変えない）
pub fn preview_new_version(app: &App, nv: &NewVersion) -> Result<NewVersionPreview, ApiError> {
    let p = new_version_plan(app, nv)?;
    Ok(NewVersionPreview {
        old_name: leaf(&p.old_path).to_string(),
        old_is_archive: p.old_is_archive,
        new_name: p.new_name.clone(),
        source_name: leaf(&p.source).to_string(),
        source_is_archive: p.source_is_archive,
        old_can_recycle: p.old_can_recycle,
        source_can_recycle: p.source_can_recycle,
        old_saves: p.old_saves.as_ref().map(|s| OldSaves {
            count: s.count as i64,
            latest: s.latest_text(),
            too_big: s.too_big,
        }),
    })
}

/// 取り込むときの扱い
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ImportChoice {
    /// 古い版をごみ箱へ送る（偽なら残す）
    pub recycle_old: bool,
    /// うまくいったら、落としたアーカイブをごみ箱へ送る
    pub recycle_archive: bool,
    /// ごみ箱が使えない場所の古い版を、元に戻せない形で消してよい
    pub hard: bool,
}

/// 裏の処理から後始末に渡すもの
struct ImportOutput {
    result: ImportResult,
    code: String,
    new_name: String,
    source: String,
    old_mode: String,
}

fn post_new_version(app: &App, req: &Req) -> ApiResult {
    if app.jobs.is_busy() {
        return Err(ApiError::User(BUSY.into()));
    }
    let old_mode = body_text(req, "old");
    if !["recycle", "keep"].iter().any(|m| ci_eq(m, &old_mode)) {
        return Err(ApiError::User("old は recycle か keep です。".into()));
    }
    let archive_mode = body_text(req, "archive");
    if !["keep", "recycle"].iter().any(|m| ci_eq(m, &archive_mode)) {
        return Err(ApiError::User("archive は keep か recycle です。".into()));
    }
    let choice = ImportChoice {
        recycle_old: ci_eq(&old_mode, "recycle"),
        recycle_archive: ci_eq(&archive_mode, "recycle"),
        hard: ci_eq(&body_text(req, "hard"), "yes"),
    };
    Ok(json!({ "id": start_new_version(app, &NewVersion::of(req), choice)? }).into())
}

/// 新しい版を取り込んだ結果（裏の処理 new-version の結果）
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    pub new_name: String,
    pub new_path: String,
    pub old_removed: bool,
    /// ごみ箱へ送った
    pub old_recycled: bool,
    /// 古い版のしかた（recycle・keep）
    pub old_mode: String,
    pub saves_backed_up: usize,
    pub saves_copied: usize,
    pub save_backup_dir: String,
    pub archive_removed: bool,
    pub notes: Vec<String>,
}

impl JobResult for Imported {}

/// 新しい版を取り込む裏の処理を始める。答えは処理の id（結果は Imported）
pub fn start_new_version(app: &App, nv: &NewVersion, choice: ImportChoice) -> Result<JobId<Imported>, ApiError> {
    if app.jobs.is_busy() {
        return Err(ApiError::User(BUSY.into()));
    }
    let plan = new_version_plan(app, nv)?;
    let hard = choice.hard;
    let old_mode = if choice.recycle_old { "recycle" } else { "keep" }.to_string();
    let log_dir = app.paths.rename_logs.clone();
    let links = app.paths.links.clone();
    let backups = app.paths.save_backups.clone();
    let no_recycle = app.args.no_recycle;
    app.jobs
        .start_for(
            "new-version",
            Box::new(move |ctx| {
                let remover: &Remover = if no_recycle {
                    &dedupe::no_recycle_remove
                } else {
                    &dedupe::default_remove
                };
                let opts = ImportOptions {
                    recycle_old: choice.recycle_old,
                    hard_ok: hard,
                    recycle_archive: choice.recycle_archive,
                    log_dir: &log_dir,
                    links_path: Some(&links),
                    save_backup_dir: Some(&backups),
                    remover,
                    seven_zip: SevenZip::Auto,
                };
                let result = invoke_import(&plan, &opts, Some(ctx))?;
                ctx.keep(ImportOutput {
                    result,
                    code: plan.code.clone(),
                    new_name: plan.new_name.clone(),
                    source: plan.source.clone(),
                    old_mode,
                });
                Ok(Value::Null)
            }),
        )
        .map_err(ApiError::User)
}

fn finish_new_version(app: &App, _: Value, payload: Option<Payload>) -> Result<Value, ApiError> {
    let out = payload
        .and_then(|p| p.0.downcast::<ImportOutput>().ok())
        .ok_or_else(|| ApiError::Bug("取り込みの結果がありません".into()))?;
    let r = &out.result;
    let mut st = updates::read_now(app);
    for o in st.owned.iter_mut().filter(|o| ci_eq(o.path.trim_end_matches(SEP), &r.old_path)) {
        updates::set_owned_path(o, &r.new_path);
    }
    st.logs.retain(|(k, _)| !ci_eq(k, &out.code));
    updates::save_now(app, &st).map_err(|e| ApiError::Bug(format!("as-results.json を書けません: {e}")))?;
    // ライブラリの行は新しい版へ移す（印・メモ・遊んだ時間はそのまま）。ごみ箱へ送ったアーカイブが目録にあれば外す
    let removed: Vec<(String, String)> = if r.archive_removed {
        vec![(out.source.clone(), r.new_path.clone())]
    } else {
        Vec::new()
    };
    crate::library::update_after_changes(
        app,
        &[(r.old_path.clone(), r.new_path.clone())],
        &removed,
        std::slice::from_ref(&r.new_path),
    );
    // 重なった作品の一覧から、もうないもの（入れ替えた古い版・ごみ箱へ送ったアーカイブ）を外す
    crate::tools::prune_dedupe(app);
    crate::check::clear_candidates(app);
    Ok(Imported {
        new_name: out.new_name,
        new_path: r.new_path.clone(),
        old_removed: r.old_removed,
        old_recycled: r.old_recycled,
        old_mode: out.old_mode,
        saves_backed_up: r.saves_backed_up,
        saves_copied: r.saves_copied,
        save_backup_dir: r.save_backup_dir.clone(),
        archive_removed: r.archive_removed,
        notes: r.notes.clone(),
    }
    .into_value())
}

pub fn register(app: &mut App) {
    app.route("POST", "/api/updates/new-version/preview", post_preview);
    app.route("POST", "/api/updates/new-version", post_new_version);
    app.finisher("new-version", finish_new_version);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;
    use std::path::PathBuf;

    pub(super) fn put(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    pub(super) fn s(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    /// zip を作る（名前は UTF-8。/ で終わるものはフォルダ）
    pub(super) fn make_zip(path: &Path, files: &[(&str, &str)]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
        let opt = zip::write::SimpleFileOptions::default();
        for (name, text) in files {
            if name.ends_with('/') {
                z.add_directory(*name, opt).unwrap();
            } else {
                z.start_file(*name, opt).unwrap();
                z.write_all(text.as_bytes()).unwrap();
            }
        }
        z.finish().unwrap();
    }

    /// dir の中のファイル（相対パス=中身）を並べたもの
    pub(super) fn listing(dir: &Path) -> Vec<String> {
        fn walk(base: &Path, d: &Path, out: &mut Vec<String>) {
            let Ok(rd) = fs::read_dir(d) else { return };
            for e in rd.flatten() {
                let p = e.path();
                let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
                if p.is_dir() {
                    out.push(format!("{rel}\\"));
                    walk(base, &p, out);
                } else {
                    out.push(format!("{rel}={}", fs::read_to_string(&p).unwrap_or_default()));
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, dir, &mut out);
        out.sort();
        out
    }

    fn user_err(r: Result<(), JobError>) -> String {
        match r {
            Err(JobError::User(m)) => m,
            other => panic!("利用者向けの失敗ではありません: {other:?}"),
        }
    }

    fn none() -> Prog<'static, 'static> {
        Prog {
            ctx: None,
            done: 0,
            total: 0,
        }
    }

    #[test]
    fn archive_names() {
        assert_eq!(archive_problem("C:\\dl\\作品 v1.10.zip"), None);
        assert_eq!(archive_problem("a.7Z"), None);
        assert_eq!(archive_problem("a.part1.rar"), None);
        assert_eq!(archive_problem("a.part01.rar"), None);
        assert!(archive_problem("a.part2.rar").unwrap().contains("2 つ目以降"));
        assert!(archive_problem("a.7z.001").unwrap().contains("分割したアーカイブ（"));
        assert!(archive_problem("a.z01").unwrap().contains("分割したアーカイブ（"));
        assert!(archive_problem("a.tar.gz").unwrap().contains("zip・7z・rar"));
        assert_eq!(extractor("x.ZIP", None), Extractor::Zip);
        assert_eq!(extractor("x.7z", Some("7z.exe".into())), Extractor::SevenZip("7z.exe".into()));
    }

    #[test]
    fn expand_errors() {
        assert!(expand_error("ERROR: Wrong password : x").starts_with("パスワード付き"));
        assert!(expand_error("tar.exe: Unrecognized archive format").starts_with("アーカイブが壊れて"));
        assert!(expand_error("tar.exe: x: Unreadable filename").contains("7-Zip か NanaZip"));
        assert!(expand_error("No space left on device").starts_with("ドライブの空き"));
        assert_eq!(
            expand_error("first\r\n  something odd  \nError exit delayed from previous errors.\n"),
            format!("展開できませんでした（something odd）。{OTHER_TOOL}")
        );
        assert_eq!(expand_error(""), format!("展開できませんでした（）。{OTHER_TOOL}"));
    }

    #[test]
    fn lines_like_dotnet() {
        let mut got = Vec::new();
        read_lines(&b"a\r\nb\rc\n\nd"[..], |l| got.push(l));
        assert_eq!(got, ["a", "b", "c", "", "d"]);
    }

    #[test]
    fn zip_expand_and_refuse() {
        let d = temp_dir("import-zip");
        let zip = d.join("作品 v1.10.zip");
        make_zip(
            &zip,
            &[
                ("作品/", ""),
                ("作品/Game.exe", "new"),
                ("作品/www/img♥.png", "p"),
                ("作品/save/", ""),
            ],
        );
        let dest = s(&d.join("out"));
        let mut prog = none();
        expand_archive(&s(&zip), &dest, &mut prog, &SevenZip::Use(None)).unwrap();
        assert_eq!((prog.done, prog.total), (4, 4));
        assert_eq!(
            listing(Path::new(&dest)),
            [
                "作品\\",
                "作品\\Game.exe=new",
                "作品\\save\\",
                "作品\\www\\",
                "作品\\www\\img♥.png=p"
            ]
        );
        // 展開先がもうあれば触らない
        let e = user_err(expand_archive(&s(&zip), &dest, &mut none(), &SevenZip::Use(None)));
        assert!(e.starts_with("展開先がもうあります"));
        assert!(Path::new(&dest).join("作品\\Game.exe").exists());

        // 外へ書き出す名前・使えない名前は、何も書かずに断る
        for (name, want) in [
            ("../evil.txt", "外へ書き出す"),
            ("a/b:c.txt", "使えない名前"),
            ("x/<y>.txt", "使えない名前"),
        ] {
            let z = d.join("bad.zip");
            make_zip(&z, &[("ok/Game.exe", "x"), (name, "evil")]);
            let out = d.join("bad-out");
            let e = user_err(expand_archive(&s(&z), &s(&out), &mut none(), &SevenZip::Use(None)));
            assert!(e.contains(want), "{name}: {e}");
            assert!(!out.exists());
            assert!(!d.join("evil.txt").exists());
        }

        // 壊れたもの
        let broken = d.join("broken.zip");
        fs::write(&broken, b"PK\x03\x04 this is not a zip").unwrap();
        let out = d.join("broken-out");
        assert_eq!(
            user_err(expand_archive(&s(&broken), &s(&out), &mut none(), &SevenZip::Use(None))),
            ZIP_BROKEN
        );
        assert!(!out.exists());

        // パスワード付き（暗号の印を立てる）は中身を書き出さずに断る
        let enc = d.join("enc.zip");
        make_zip(&enc, &[("a/Game.exe", "secret")]);
        let mut bytes = fs::read(&enc).unwrap();
        for i in 0..bytes.len().saturating_sub(4) {
            match &bytes[i..i + 4] {
                b"PK\x03\x04" => bytes[i + 6] |= 1,
                b"PK\x01\x02" => bytes[i + 8] |= 1,
                _ => {}
            }
        }
        fs::write(&enc, bytes).unwrap();
        let out = d.join("enc-out");
        assert!(user_err(expand_archive(&s(&enc), &s(&out), &mut none(), &SevenZip::Use(None))).starts_with("パスワード付き"));
        assert!(!out.exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn tar_and_seven_zip() {
        let d = temp_dir("import-tar");
        // tar.exe も 7-Zip も、拡張子ではなく中身で zip とわかる
        let a = d.join("game v2.7z");
        make_zip(&a, &[("game/Game.exe", "new"), ("game/www/a.png", "p")]);
        let want = ["game\\", "game\\Game.exe=new", "game\\www\\", "game\\www\\a.png=p"];
        if tar_path().is_some() {
            let out = d.join("tar-out");
            let mut prog = none();
            expand_archive(&s(&a), &s(&out), &mut prog, &SevenZip::Use(None)).unwrap();
            assert_eq!(listing(&out), want);
            assert_eq!(prog.done, prog.total);
            let bad = d.join("bad.7z");
            fs::write(&bad, "not an archive").unwrap();
            let out = d.join("tar-bad");
            assert!(user_err(expand_archive(&s(&bad), &s(&out), &mut none(), &SevenZip::Use(None))).starts_with("アーカイブが壊れて"));
            assert!(!out.exists());
        }
        if let Some(sz) = seven_zip_path() {
            let out = d.join("7z-out");
            let mut prog = none();
            expand_archive(&s(&a), &s(&out), &mut prog, &SevenZip::Use(Some(sz))).unwrap();
            assert_eq!(listing(&out), want);
            // 7-Zip の一覧はファイルだけ（フォルダの行は zip に入っていなければ出ない）
            assert_eq!((prog.done, prog.total), (2, 2));
        }
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn content_roots() {
        let d = temp_dir("import-root");
        put(&d, "a\\作品\\Game.exe", "x");
        put(&d, "b\\__MACOSX\\x", "x");
        put(&d, "b\\Thumbs.db", "x");
        put(&d, "b\\作品\\Game.exe", "x");
        put(&d, "c\\x\\y\\z\\w\\Game.exe", "x");
        put(&d, "e\\readme.txt", "x");
        put(&d, "e\\作品\\Game.exe", "x");
        put(&d, "f\\作品\\www\\index.html", "x");
        assert_eq!(content_root(&s(&d.join("a"))), s(&d.join("a\\作品")));
        assert_eq!(content_root(&s(&d.join("b"))), s(&d.join("b\\作品")));
        assert_eq!(content_root(&s(&d.join("c"))), s(&d.join("c\\x\\y\\z")));
        assert_eq!(content_root(&s(&d.join("e"))), s(&d.join("e")));
        assert_eq!(content_root(&s(&d.join("f"))), s(&d.join("f\\作品")));
        assert!(has_game(&s(&d.join("e"))));
        assert!(!has_game(&s(&d.join("c"))));
        assert!(same_or_under("C:\\A\\b\\", "c:\\a"));
        assert!(!same_or_under("C:\\Ab", "C:\\A"));
        assert_eq!(path_root("C:\\x\\y"), "C:\\");
        let _ = fs::remove_dir_all(&d);
    }

    /// 持っている作品 1 つ（セーブあり）とゲームフォルダ
    fn setup(name: &str) -> (PathBuf, PathBuf, OwnedWork, Vec<String>) {
        // 選んだものは長い名前に直るので、古い版も長い名前にしておく（短い名前のままだと「古い版の中」と見分けられない。PowerShell 版も同じ）
        let d = crate::testutil::long_temp_dir(name);
        let games = d.join("Games");
        let old = games.join("RJ01000080 かくうのげーむ v1.00");
        put(&old, "Game.exe", "old");
        put(&old, "www\\save\\file1.rpgsave", "old-save");
        let o = OwnedWork {
            code: "RJ01000080".into(),
            path: s(&old),
            name: "RJ01000080 かくうのげーむ v1.00".into(),
            version: "1.00".into(),
        };
        (d.clone(), games.clone(), o, vec![s(&games)])
    }

    fn opts<'a>(d: &'a Path, recycle_old: bool, recycle_archive: bool, links: &'a Path) -> ImportOptions<'a> {
        ImportOptions {
            recycle_old,
            hard_ok: false,
            recycle_archive,
            log_dir: d,
            links_path: Some(links),
            save_backup_dir: Some(d),
            remover: &dedupe::no_recycle_remove,
            seven_zip: SevenZip::Use(None),
        }
    }

    #[test]
    fn plan_checks() {
        let (d, games, o, dirs) = setup("import-plan");
        let zip = d.join("dl\\RJ01000080 v1.10.zip");
        make_zip(&zip, &[("x/Game.exe", "n")]);
        let p = import_plan(&o, &format!("  {}  ", s(&zip)), "v1.10", &dirs).unwrap();
        assert_eq!(p.new_name, "RJ01000080 かくうのげーむ v1.10");
        assert_eq!(p.new_path, s(&games.join("RJ01000080 かくうのげーむ v1.10")));
        assert!(p.source_is_archive && !p.old_is_archive);
        assert_eq!(p.old_saves.as_ref().map(|x| x.count), Some(1));
        let err = |src: &str, ver: &str| import_plan(&o, src, ver, &dirs).unwrap_err();
        assert!(err(&s(&zip), "あ").contains("読めない形"));
        assert!(err(&s(&zip), "").starts_with("新しい版を入れてください"));
        assert!(err(&s(&zip), "v1.00").starts_with("古い版と同じ名前"));
        assert!(err("", "1.1").starts_with("取り込むアーカイブか"));
        assert!(err(&s(&d.join("nai.zip")), "1.1").starts_with("見つかりません"));
        assert!(err(&o.path, "1.1").starts_with("古い版のフォルダ"));
        assert!(err(&s(&games), "1.1").starts_with("古い版のフォルダ"));
        put(&d, "dl\\nogame\\readme.txt", "x");
        assert!(err(&s(&d.join("dl\\nogame")), "1.1").contains("ゲームが見つかりません"));
        put(&games, "RJ01000080 かくうのげーむ v1.20\\Game.exe", "x");
        assert!(err(&s(&zip), "1.20").starts_with("同じ名前のものがもうあります"));
        // もう新しい名前で横にある展開したフォルダは、それを使う
        let p = import_plan(&o, &s(&games.join("RJ01000080 かくうのげーむ v1.20")), "1.20", &dirs).unwrap();
        assert!(!p.source_is_archive);
        // ゲームフォルダの外の古い版
        assert!(
            import_plan(&o, &s(&zip), "1.1", &[s(&d.join("other"))])
                .unwrap_err()
                .contains("ゲームフォルダの中にない")
        );
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn import_archive_recycle_old() {
        let (d, games, o, dirs) = setup("import-archive");
        let zip = d.join("dl\\RJ01000080 v1.10.zip");
        make_zip(&zip, &[("かくうのげーむ/Game.exe", "new"), ("かくうのげーむ/www/img.png", "p")]);
        let links = d.join("owned-links.json");
        let plan = import_plan(&o, &s(&zip), "v1.10", &dirs).unwrap();
        let r = invoke_import(&plan, &opts(&d, true, true, &links), None).unwrap();
        assert!(r.old_removed, "{:?}", r.notes);
        assert_eq!((r.saves_backed_up, r.saves_copied), (1, 1));
        let new = games.join("RJ01000080 かくうのげーむ v1.10");
        assert_eq!(fs::read_to_string(new.join("Game.exe")).unwrap(), "new");
        assert_eq!(fs::read_to_string(new.join("www\\save\\file1.rpgsave")).unwrap(), "old-save");
        assert!(!Path::new(&o.path).exists());
        assert!(r.archive_removed && !zip.exists());
        assert!(!r.log.is_empty() && !r.save_backup_dir.is_empty());
        let left: Vec<_> = fs::read_dir(&games)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(TEMP_PREFIX))
            .collect();
        assert!(left.is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn import_folder_keep_old() {
        let (d, games, o, dirs) = setup("import-folder");
        let folder = d.join("dl\\展開した");
        put(&folder, "Game.exe", "new");
        let links = d.join("owned-links.json");
        let plan = import_plan(&o, &s(&folder), "1.10", &dirs).unwrap();
        let r = invoke_import(&plan, &opts(&d, false, true, &links), None).unwrap();
        assert!(!r.old_removed && !r.archive_removed);
        assert_eq!(r.saves_copied, 1);
        assert!(Path::new(&o.path).exists() && !folder.exists());
        let new = games.join("RJ01000080 かくうのげーむ v1.10");
        assert_eq!(fs::read_to_string(new.join("www\\save\\file1.rpgsave")).unwrap(), "old-save");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn import_without_game_leaves_old() {
        let (d, games, o, dirs) = setup("import-nogame");
        let zip = d.join("dl\\patch.zip");
        make_zip(&zip, &[("patch/readme.txt", "x")]);
        let links = d.join("owned-links.json");
        let plan = import_plan(&o, &s(&zip), "1.20", &dirs).unwrap();
        let e = user_err(invoke_import(&plan, &opts(&d, true, false, &links), None).map(|_| ()));
        assert!(e.contains("ゲームが見つかりません"));
        assert!(Path::new(&o.path).join("www\\save\\file1.rpgsave").exists());
        let names: Vec<String> = fs::read_dir(&games)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["RJ01000080 かくうのげーむ v1.00"]);
        // ごみ箱が使えない古い版は、確かめの印がなければ何もしない
        let mut p2 = plan.clone();
        p2.old_can_recycle = false;
        let e = user_err(invoke_import(&p2, &opts(&d, true, false, &links), None).map(|_| ()));
        assert!(e.contains("元に戻せません"));
        let _ = fs::remove_dir_all(&d);
    }
}
