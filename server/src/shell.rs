// Windows の窓とショートカット：フォルダ・ファイルを選ぶ窓（owned-web-routes.ps1 の /api/pick-folder・/api/pick-file）と、
// 初めて使うときに置くデスクトップのショートカットと、その知らせの窓（前の C# の起動役がしていたこと）。
// 選ぶ窓はエクスプローラーと同じ形（IFileOpenDialog）。PowerShell 版の FolderBrowserDialog（古い木の形）には合わせない。
// COM は、そのたびに作る STA のスレッドで使う（呼んだ側のスレッドの COM の状態に左右されないように）

use crate::server::{ApiError, ApiResult, App};
use crate::title::ci_eq;
use crate::values::{ps_string, truthy};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, IPersistFile,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Profile, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
    FileOpenDialog, IFileOpenDialog, IShellItem, IShellLinkW, KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderPath,
    SIGDN_FILESYSPATH, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetSystemMetrics, IDYES, LWA_ALPHA, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING,
    MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MESSAGEBOX_RESULT, MESSAGEBOX_STYLE, MessageBoxW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW,
    SetForegroundWindow, SetLayeredWindowAttributes, ShowWindow, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{HRESULT, HSTRING, Interface, PCWSTR, PWSTR};

/// 起動役の名前（exe・ショートカット・知らせの窓の題）
pub const LAUNCHER_NAME: &str = "所持チェック";

/// 「キャンセル」で閉じたときの答え（HRESULT_FROM_WIN32(ERROR_CANCELLED)）
const CANCELLED: HRESULT = HRESULT(0x8007_04C7_u32 as i32);

fn com_err(what: &str, e: &windows::core::Error) -> String {
    format!("{what}: {} (0x{:08X})", e.message(), e.code().0)
}

/// 今のスレッドで COM を STA として使う間だけ持つ
struct Apartment;

impl Apartment {
    fn enter() -> Result<Apartment, String> {
        // SAFETY: 引数は決まった値。うまくいったら（S_FALSE も含む）Drop で 1 回だけ CoUninitialize する
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        if hr.is_err() {
            return Err(format!("COM を使えません (0x{:08X})", hr.0));
        }
        Ok(Apartment)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: enter でうまくいった分を、同じスレッドで 1 回だけ戻す
        unsafe { CoUninitialize() };
    }
}

/// 新しい STA のスレッドで f を動かす。待つ間、tick を 0.5 秒ごとに呼ぶ
fn on_sta<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static, tick: impl Fn()) -> Result<T, String> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let r = Apartment::enter().and_then(|_a| f());
        let _ = tx.send(r);
    });
    loop {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(r) => return r,
            Err(RecvTimeoutError::Timeout) => tick(),
            Err(RecvTimeoutError::Disconnected) => return Err("窓のスレッドが止まりました".into()),
        }
    }
}

/// CoTaskMemAlloc で返された文字を受け取って手放す
fn take_co_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: p は API が返した、NUL で終わる文字。読んだあと 1 回だけ手放す
    let s = OsString::from_wide(unsafe { p.as_wide() }).to_string_lossy().into_owned();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

/// 既知のフォルダ（デスクトップ・ユーザーのフォルダ）。.NET の [Environment]::GetFolderPath と同じ場所
fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    // SAFETY: id は windows が定める GUID
    let p = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
    let s = take_co_string(p);
    (!s.is_empty()).then(|| PathBuf::from(s))
}

pub fn desktop_dir() -> Option<PathBuf> {
    known_folder(&FOLDERID_Desktop)
}

// ---------- 選ぶ窓 ----------

/// 何を選ぶか
#[derive(Clone, Debug)]
pub enum Pick {
    Folder,
    /// filters は（見せる名前、*.zip;*.7z のような形）の組
    File {
        filters: Vec<(String, String)>,
    },
}

/// 選ぶ窓の持ち主にする、見えない 1 点の窓。いちばん前に出す（後ろに隠れると気づかれない）
struct Owner(HWND);

impl Owner {
    fn new() -> Option<Owner> {
        // SAFETY: 決まった値で窓を作る。作れたら Drop で 1 回だけ壊す
        unsafe {
            let (cx, cy) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                &HSTRING::from("STATIC"),
                &HSTRING::from(LAUNCHER_NAME),
                WS_POPUP,
                cx / 2,
                cy / 2,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .ok()?;
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            Some(Owner(hwnd))
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: new で作った窓を、作ったスレッドで 1 回だけ壊す
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// 選ぶ窓を出して、選んだパスを返す（キャンセルなら None）。STA のスレッドで呼ぶこと
fn show_open(kind: &Pick, title: &str, folder: Option<&Path>) -> Result<Option<String>, String> {
    // SAFETY: COM の呼び出し。渡す文字（HSTRING）は呼び出しの間ずっと生きている
    unsafe {
        let d: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).map_err(|e| com_err("選ぶ窓を作れません", &e))?;
        // カレントディレクトリを変えない（サーバーの動きに響かないように）
        let mut opts = d.GetOptions().map_err(|e| com_err("選ぶ窓の設定を読めません", &e))?
            | FOS_FORCEFILESYSTEM
            | FOS_NOCHANGEDIR
            | FOS_PATHMUSTEXIST;
        match kind {
            Pick::Folder => opts |= FOS_PICKFOLDERS,
            Pick::File { filters } => {
                opts |= FOS_FILEMUSTEXIST;
                // 見せる名前と形の文字は SetFileTypes の間だけ要る
                let names: Vec<HSTRING> = filters.iter().map(|(n, _)| HSTRING::from(n.as_str())).collect();
                let specs: Vec<HSTRING> = filters.iter().map(|(_, s)| HSTRING::from(s.as_str())).collect();
                let fs: Vec<COMDLG_FILTERSPEC> = names
                    .iter()
                    .zip(&specs)
                    .map(|(n, s)| COMDLG_FILTERSPEC {
                        pszName: PCWSTR(n.as_ptr()),
                        pszSpec: PCWSTR(s.as_ptr()),
                    })
                    .collect();
                if !fs.is_empty() {
                    d.SetFileTypes(&fs).map_err(|e| com_err("ファイルの種類を設定できません", &e))?;
                    d.SetFileTypeIndex(1).map_err(|e| com_err("ファイルの種類を設定できません", &e))?;
                }
            }
        }
        d.SetOptions(opts).map_err(|e| com_err("選ぶ窓を設定できません", &e))?;
        d.SetTitle(&HSTRING::from(title))
            .map_err(|e| com_err("選ぶ窓の題を設定できません", &e))?;
        // 最初に開く場所（なければ Windows が覚えている場所）
        if let Some(dir) = folder.filter(|p| p.is_dir())
            && let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir), None)
        {
            let _ = d.SetFolder(&item);
        }
        let owner = Owner::new();
        let shown = d.Show(owner.as_ref().map(|o| o.0));
        drop(owner);
        match shown {
            Err(e) if e.code() == CANCELLED => return Ok(None),
            Err(e) => return Err(com_err("選ぶ窓を出せません", &e)),
            Ok(()) => {}
        }
        let item = d.GetResult().map_err(|e| com_err("選んだものを読めません", &e))?;
        let path = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|e| com_err("選んだもののパスを読めません", &e))?;
        Ok(Some(take_co_string(path)))
    }
}

/// 選ぶ窓を出して待つ。窓を開いている間は、画面が開いているとみなす
/// （ほかの要求は窓を閉じるまで待たされ、合図も届かないので、そのままだと合図が途絶えたとして終わってしまう）
pub fn pick(app: &App, kind: Pick, title: String, folder: Option<PathBuf>) -> Result<Option<String>, String> {
    on_sta(
        move || show_open(&kind, &title, folder.as_deref()),
        || app.life().last_ping = Instant::now(),
    )
}

/// 要求の title（なければ既定の文言）
fn body_title(body: Option<&Value>, default: &str) -> String {
    match body.and_then(|b| b.get("title")) {
        Some(t) if truthy(t) => ps_string(t),
        _ => default.to_string(),
    }
}

fn post_pick_folder(app: &App, req: &crate::server::Req) -> ApiResult {
    let title = body_title(req.body.as_ref(), "フォルダを選ぶ");
    let path = pick(app, Pick::Folder, title, None).map_err(ApiError::Bug)?;
    Ok(json!({ "path": path }).into())
}

/// ファイルを選ぶ窓の種類と、最初に開く場所（アーカイブはダウンロードのフォルダ）
fn file_pick_of(kind: &str) -> (Pick, Option<PathBuf>) {
    let all = ("すべてのファイル".to_string(), "*.*".to_string());
    if ci_eq(kind, "archive") {
        let dl = known_folder(&FOLDERID_Profile).map(|p| p.join("Downloads")).filter(|p| p.is_dir());
        let filters = vec![("アーカイブ（zip・7z・rar）".to_string(), "*.zip;*.7z;*.rar".to_string()), all];
        (Pick::File { filters }, dl)
    } else {
        (Pick::File { filters: vec![all] }, None)
    }
}

fn post_pick_file(app: &App, req: &crate::server::Req) -> ApiResult {
    let body = req.body.as_ref();
    let title = body_title(body, "ファイルを選ぶ");
    let kind = body.and_then(|b| b.get("kind")).map(ps_string).unwrap_or_default();
    let (pick_kind, folder) = file_pick_of(&kind);
    let path = pick(app, pick_kind, title, folder).map_err(ApiError::Bug)?;
    Ok(json!({ "path": path }).into())
}

pub fn register(app: &mut App) {
    app.route("POST", "/api/pick-folder", post_pick_folder);
    app.route("POST", "/api/pick-file", post_pick_file);
}

// ---------- ショートカット ----------
// IShellLinkW（Unicode）で作る。WScript.Shell はパスを地域設定の文字コードに変換するので、
// 日本語でない Windows では「所持チェック」が化けて作れない（日本語の Windows でも é などは e に化ける）

/// ショートカットを作る（あれば上書き）
pub fn create_shortcut(lnk: &Path, target: &Path, work_dir: &Path, description: &str) -> Result<(), String> {
    let (lnk, target, work_dir, description) = (
        lnk.to_path_buf(),
        target.to_path_buf(),
        work_dir.to_path_buf(),
        description.to_string(),
    );
    on_sta(
        move || {
            // SAFETY: COM の呼び出し。渡す文字は呼び出しの間ずっと生きている
            unsafe {
                let link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| com_err("ショートカットを作れません", &e))?;
                link.SetPath(&HSTRING::from(target.as_path()))
                    .map_err(|e| com_err("行き先を設定できません", &e))?;
                link.SetWorkingDirectory(&HSTRING::from(work_dir.as_path()))
                    .map_err(|e| com_err("作業フォルダを設定できません", &e))?;
                link.SetDescription(&HSTRING::from(description.as_str()))
                    .map_err(|e| com_err("説明を設定できません", &e))?;
                let file: IPersistFile = link.cast().map_err(|e| com_err("ショートカットを保存できません", &e))?;
                file.Save(&HSTRING::from(lnk.as_path()), true)
                    .map_err(|e| com_err("ショートカットを保存できません", &e))
            }
        },
        || {},
    )
}

/// ショートカットの行き先（そのままの形。環境変数を広げない。テストで確かめる用）
#[cfg(test)]
pub fn shortcut_target(lnk: &Path) -> Result<String, String> {
    use windows::Win32::System::Com::STGM_READ;
    use windows::Win32::UI::Shell::SLGP_RAWPATH;
    let lnk = lnk.to_path_buf();
    on_sta(
        move || {
            // SAFETY: COM の呼び出し。buf は GetPath の間ずっと生きている
            unsafe {
                let link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| com_err("ショートカットを読めません", &e))?;
                let file: IPersistFile = link.cast().map_err(|e| com_err("ショートカットを読めません", &e))?;
                file.Load(&HSTRING::from(lnk.as_path()), STGM_READ)
                    .map_err(|e| com_err("ショートカットを読めません", &e))?;
                let mut buf = vec![0u16; 32768];
                link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
                    .map_err(|e| com_err("行き先を読めません", &e))?;
                let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
                Ok(OsString::from_wide(&buf[..n]).to_string_lossy().into_owned())
            }
        },
        || {},
    )
}

/// デスクトップに「所持チェック」のショートカットを置く（もうあれば置かない）。
/// 返すのは知らせの文言（置かなかったときは None。置けなかったときは、理由を log に渡し、exe から開くように知らせる）
pub fn place_desktop_shortcut(exe: &Path, desktop: &Path, log: impl FnOnce(&str)) -> Option<String> {
    let lnk = desktop.join(format!("{LAUNCHER_NAME}.lnk"));
    if lnk.exists() {
        return None;
    }
    let dir = exe.parent().unwrap_or(Path::new("."));
    match create_shortcut(&lnk, exe, dir, "所持チェックを開く") {
        Ok(()) => Some(format!(
            "デスクトップに「{LAUNCHER_NAME}」を置きました。\n\n次からはそこ（またはこのフォルダの {LAUNCHER_NAME}.exe）から開くと、ターミナルの窓が出ません。"
        )),
        Err(e) => {
            log(&format!("デスクトップにショートカットを作れませんでした（{e}）"));
            Some(format!(
                "次からはこのフォルダの {LAUNCHER_NAME}.exe から開くと、ターミナルの窓が出ません。"
            ))
        }
    }
}

/// 初めて使ったことの印（置き場に置く。あれば、ショートカットを置かない・知らせない）
pub const FIRST_RUN_MARK: &str = "owned-first-run.done";

/// 初めて使うときだけ、デスクトップに「所持チェック」のショートカットを置き、知らせの文言を返す。
/// exe の名前が「所持チェック.exe」のときだけ（テストや組み立てたままの owned-web.exe では置かない）。
/// 一度通ったら印を書くので、あとでショートカットを消しても置き直さない。
/// 前から使っている人は、PowerShell 版のときのショートカット（同じパスを指す）があるので、印を書くだけ
pub fn first_run_notice(exe: &Path, data_dir: &Path, desktop: Option<&Path>, log: impl Fn(&str)) -> Option<String> {
    if exe.file_stem().and_then(|s| s.to_str()) != Some(LAUNCHER_NAME) {
        return None;
    }
    let mark = data_dir.join(FIRST_RUN_MARK);
    if mark.exists() {
        return None;
    }
    let notice = desktop.and_then(|d| place_desktop_shortcut(exe, d, &log));
    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    if let Err(e) = crate::fsx::write_text_safely(&mark, &stamp) {
        log(&format!("{FIRST_RUN_MARK} を書けませんでした（{}）", crate::fsx::error_text(&e)));
    }
    notice
}

/// 知らせの窓の印
#[derive(Debug, Clone, Copy)]
pub enum BoxIcon {
    Information,
    Warning,
    Error,
}

/// 窓を出して、押されたボタンを返す（いちばん前に出す。ほかの窓の後ろに隠れると気づかれない）
fn message_box(text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    let (t, c) = (HSTRING::from(text), HSTRING::from(LAUNCHER_NAME));
    // SAFETY: 文字は呼び出しの間ずっと生きている
    unsafe { MessageBoxW(None, &t, &c, style | MB_TOPMOST | MB_SETFOREGROUND) }
}

/// 知らせの窓（OK だけ）
pub fn note_box(text: &str, icon: BoxIcon) {
    let icon = match icon {
        BoxIcon::Information => MB_ICONINFORMATION,
        BoxIcon::Warning => MB_ICONWARNING,
        BoxIcon::Error => MB_ICONERROR,
    };
    message_box(text, MB_OK | icon);
}

/// 知らせの窓（情報の印）
pub fn notice_box(text: &str) {
    note_box(text, BoxIcon::Information);
}

/// 「はい」「いいえ」で聞く窓。「はい」なら真
pub fn ask_box(text: &str) -> bool {
    message_box(text, MB_YESNO | MB_ICONQUESTION) == IDYES
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IDCANCEL, IDOK, PostMessageW, WM_COMMAND};

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("owned-web-shell-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn shortcut_keeps_names_outside_the_code_page() {
        // 地域設定の文字コード（日本語なら CP932）で表せない名前でも、そのままの名前と行き先で作る
        let d = temp("lnk");
        let target_dir = d.join("Café ✓ 所持");
        std::fs::create_dir_all(&target_dir).unwrap();
        let exe = target_dir.join(format!("{LAUNCHER_NAME}.exe"));
        std::fs::write(&exe, b"").unwrap();
        let lnk = d.join("Ünïcode ✓ 所持チェック.lnk");
        create_shortcut(&lnk, &exe, &target_dir, "説明").unwrap();
        assert!(lnk.is_file());
        assert_eq!(shortcut_target(&lnk).unwrap(), exe.to_string_lossy());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn desktop_shortcut_only_when_missing() {
        let d = temp("desk");
        let desktop = d.join("Desktop");
        std::fs::create_dir_all(&desktop).unwrap();
        let exe = d.join(format!("{LAUNCHER_NAME}.exe"));
        std::fs::write(&exe, b"").unwrap();
        let no_log = |e: &str| panic!("{e}");
        let first = place_desktop_shortcut(&exe, &desktop, no_log).unwrap();
        assert!(first.starts_with("デスクトップに「所持チェック」を置きました。"), "{first}");
        let lnk = desktop.join(format!("{LAUNCHER_NAME}.lnk"));
        assert_eq!(shortcut_target(&lnk).unwrap(), exe.to_string_lossy());
        // もうあれば置かない（知らせもしない）
        assert_eq!(place_desktop_shortcut(&exe, &desktop, no_log), None);
        // 置けないとき（置き場がない）は、理由を記録に回し、exe から開くように知らせる
        let logged = std::cell::RefCell::new(String::new());
        let none = place_desktop_shortcut(&exe, &d.join("ない"), |e| logged.borrow_mut().push_str(e));
        assert!(none.unwrap().starts_with("次からはこのフォルダの 所持チェック.exe"));
        assert!(
            logged.borrow().starts_with("デスクトップにショートカットを作れませんでした"),
            "{}",
            logged.borrow()
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn first_run_only_once_and_only_as_launcher() {
        let d = temp("first");
        let (desktop, data) = (d.join("Desktop"), d.join("data"));
        std::fs::create_dir_all(&desktop).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let no_log = |e: &str| panic!("{e}");
        let lnk = desktop.join(format!("{LAUNCHER_NAME}.lnk"));
        // 組み立てたままの名前（owned-web.exe）では何もしない（印も書かない）
        let dev = d.join("owned-web.exe");
        assert_eq!(first_run_notice(&dev, &data, Some(&desktop), no_log), None);
        assert!(!data.join(FIRST_RUN_MARK).exists() && !lnk.exists());
        // 所持チェック.exe の初回：置いて知らせ、印を書く
        let exe = d.join(format!("{LAUNCHER_NAME}.exe"));
        let first = first_run_notice(&exe, &data, Some(&desktop), no_log).unwrap();
        assert!(first.starts_with("デスクトップに「所持チェック」を置きました。"), "{first}");
        assert_eq!(shortcut_target(&lnk).unwrap(), exe.to_string_lossy());
        assert!(data.join(FIRST_RUN_MARK).is_file());
        // 2 回目：ショートカットを消していても置き直さない
        std::fs::remove_file(&lnk).unwrap();
        assert_eq!(first_run_notice(&exe, &data, Some(&desktop), no_log), None);
        assert!(!lnk.exists());
        // 前から使っている人（印はないが、ショートカットはある）：知らせず、印だけ書く
        let data2 = d.join("data2");
        std::fs::create_dir_all(&data2).unwrap();
        create_shortcut(&lnk, &exe, &d, "前の").unwrap();
        assert_eq!(first_run_notice(&exe, &data2, Some(&desktop), no_log), None);
        assert!(data2.join(FIRST_RUN_MARK).is_file());
        // デスクトップの場所が分からないときも、印は書く（知らせない）
        let data3 = d.join("data3");
        std::fs::create_dir_all(&data3).unwrap();
        assert_eq!(first_run_notice(&exe, &data3, None, no_log), None);
        assert!(data3.join(FIRST_RUN_MARK).is_file());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn file_kinds_and_titles() {
        let (k, dir) = file_pick_of("ARCHIVE");
        let Pick::File { filters } = k else { panic!() };
        assert_eq!(
            filters[0],
            ("アーカイブ（zip・7z・rar）".to_string(), "*.zip;*.7z;*.rar".to_string())
        );
        assert_eq!(filters[1].1, "*.*");
        assert!(dir.is_none_or(|d| d.ends_with("Downloads")));
        let (k, dir) = file_pick_of("");
        let Pick::File { filters } = k else { panic!() };
        assert_eq!(filters, vec![("すべてのファイル".to_string(), "*.*".to_string())]);
        assert!(dir.is_none());
        assert_eq!(body_title(None, "既定"), "既定");
        assert_eq!(body_title(Some(&json!({ "title": "" })), "既定"), "既定");
        assert_eq!(body_title(Some(&json!({ "title": 5 })), "既定"), "5");
        assert_eq!(body_title(Some(&json!({ "title": "題" })), "既定"), "題");
        assert!(desktop_dir().is_some());
    }

    /// 窓を出して、題で探して、ボタンを押したことにする（画面のある PC だけで動く。cargo test -- --ignored）
    fn press(kind: Pick, folder: &Path, button: i32) -> Result<Option<String>, String> {
        let title = format!("owned-web-test-{}-{button}", std::process::id());
        let (t2, f2) = (title.clone(), folder.to_path_buf());
        let h = std::thread::spawn(move || on_sta(move || show_open(&kind, &t2, Some(&f2)), || {}));
        let until = Instant::now() + Duration::from_secs(20);
        let hwnd = loop {
            // SAFETY: 題の文字は呼び出しの間ずっと生きている
            if let Ok(h) = unsafe { FindWindowW(PCWSTR::null(), &HSTRING::from(title.as_str())) } {
                break h;
            }
            assert!(Instant::now() < until, "選ぶ窓が出ません");
            std::thread::sleep(Duration::from_millis(100));
        };
        std::thread::sleep(Duration::from_millis(500));
        // SAFETY: 見つけた窓に WM_COMMAND を送るだけ
        unsafe { PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(button as usize), LPARAM(0)) }.unwrap();
        h.join().unwrap()
    }

    #[test]
    #[ignore]
    fn dialog_cancel_and_ok() {
        let d = temp("pick");
        assert_eq!(press(Pick::Folder, &d, IDCANCEL.0), Ok(None));
        // 何も選ばずに「フォルダーの選択」なら、開いているフォルダ
        let got = press(Pick::Folder, &d, IDOK.0).unwrap().unwrap();
        assert_eq!(Path::new(&got), d.as_path());
        let (k, _) = file_pick_of("archive");
        assert_eq!(press(k, &d, IDCANCEL.0), Ok(None));
        let _ = std::fs::remove_dir_all(&d);
    }
}
