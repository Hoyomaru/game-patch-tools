// Windows の部品：名前付き Mutex（二重起動の防止・保存の順番待ち）、プロセスが生きているか・動いているプロセスの名前、
// 知らせの窓、画面（Edge のアプリ窓）やファイルを開く

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, STILL_ACTIVE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{GetLongPathNameW, MoveFileExW};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, ReleaseMutex, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW, SW_SHOWNORMAL};

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

/// 名前付き Mutex。取れたら動いている間ずっと持つ。
/// Windows の Mutex は取ったスレッドでしか手放せないので、作ったスレッドで release を呼ぶこと
pub struct InstanceMutex {
    handle: HANDLE,
    held: bool,
}

impl InstanceMutex {
    /// 作って、待たずに取ろうとする。前の持ち主が手放さずに終わっていた（abandoned）ときも取れたとみなす
    pub fn try_acquire(name: &str) -> std::io::Result<InstanceMutex> {
        let w = wide(name);
        // SAFETY: w は 0 で終わる UTF-16。返った HANDLE は Drop で閉じる
        let handle = unsafe { CreateMutexW(null_mut(), 0, w.as_ptr()) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: handle は上で作った有効な Mutex
        let r = unsafe { WaitForSingleObject(handle, 0) };
        Ok(InstanceMutex {
            handle,
            held: r == WAIT_OBJECT_0 || r == WAIT_ABANDONED,
        })
    }

    pub fn held(&self) -> bool {
        self.held
    }

    /// 手放す（終わる途中になったら。動いている処理を待つ間に起動されたら、新しく起動できるように）
    pub fn release(&mut self) {
        if self.held {
            // SAFETY: このスレッドが持っている Mutex
            unsafe { ReleaseMutex(self.handle) };
            self.held = false;
        }
    }
}

impl Drop for InstanceMutex {
    fn drop(&mut self) {
        self.release();
        // SAFETY: CreateMutexW で作った HANDLE を 1 回だけ閉じる
        unsafe { CloseHandle(self.handle) };
    }
}

/// そのプロセスが動いているか
pub fn process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: 開けたら必ず閉じる
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code: u32 = 0;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok && code == STILL_ACTIVE as u32
    }
}

/// 知らせの窓（エラーの印つき）
pub fn error_box(text: &str, caption: &str) {
    let t = wide(text);
    let c = wide(caption);
    // SAFETY: どちらも 0 で終わる UTF-16
    unsafe { MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | MB_ICONERROR) };
}

/// 名前付き Mutex を取るまで待ち、closure を動かしてから手放す（ほかのプロセスの PowerShell 版とも順番を守る）。
/// 前の持ち主が手放さずに終わっていた（abandoned）ときも取れたとみなす。作れなければ待たずに動かす
pub fn with_named_mutex<T>(name: &str, f: impl FnOnce() -> T) -> T {
    let w = wide(name);
    // SAFETY: w は 0 で終わる UTF-16。作れた HANDLE は最後に閉じる
    let handle = unsafe { CreateMutexW(null_mut(), 0, w.as_ptr()) };
    if handle.is_null() {
        return f();
    }
    // SAFETY: handle は上で作った有効な Mutex
    let r = unsafe { WaitForSingleObject(handle, INFINITE) };
    let held = r == WAIT_OBJECT_0 || r == WAIT_ABANDONED;
    struct Release(HANDLE, bool);
    impl Drop for Release {
        fn drop(&mut self) {
            // SAFETY: 取ったスレッドで手放し、HANDLE を 1 回だけ閉じる（closure が panic しても）
            unsafe {
                if self.1 {
                    ReleaseMutex(self.0);
                }
                CloseHandle(self.0);
            }
        }
    }
    let _release = Release(handle, held);
    f()
}

/// パスに ~ があれば、短い名前（8.3 形式）を長い名前に直す（.NET Framework の GetFullPath と同じ）。直せなければそのまま
pub fn long_path(p: &Path) -> PathBuf {
    if !p.as_os_str().encode_wide().any(|c| c == u16::from(b'~')) {
        return p.to_path_buf();
    }
    let w = wide(p);
    let mut buf = vec![0u16; 1024];
    loop {
        // SAFETY: w は 0 で終わる UTF-16。buf の長さを渡す
        let n = unsafe { GetLongPathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if n == 0 {
            return p.to_path_buf();
        }
        if n < buf.len() {
            return PathBuf::from(OsString::from_wide(&buf[..n]));
        }
        buf.resize(n + 1, 0);
    }
}

/// 名前を変える（Rename-Item と同じく、先に同じ名前のものがあれば変えずに失敗する。
/// std::fs::rename は先にあるファイルを置き換えるので使わない）
pub fn move_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    let (f, t) = (wide(from), wide(to));
    // SAFETY: どちらも 0 で終わる UTF-16
    if unsafe { MoveFileExW(f.as_ptr(), t.as_ptr(), 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// 動いているプロセスの名前（拡張子 .exe を外したもの。重複あり）
pub fn process_names() -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: 写しの HANDLE は最後に閉じる。PROCESSENTRY32W は dwSize を入れてから渡す
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..len]);
            let stem = match name.len().checked_sub(4) {
                Some(i) if name.is_char_boundary(i) && name[i..].eq_ignore_ascii_case(".exe") => name[..i].to_string(),
                _ => name,
            };
            out.push(stem);
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

pub fn shell_open(file: &str, params: Option<&str>) -> bool {
    let verb = wide("open");
    let f = wide(file);
    let p = params.map(wide);
    // SAFETY: 文字はどれも 0 で終わる UTF-16。戻り値が 32 より大きければ成功
    let r = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            f.as_ptr(),
            p.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    r as usize > 32
}

/// 画面を Edge のアプリ窓で開く。Edge で開けなければ、ふだんのブラウザで開く
pub fn open_app_window(url: &str) {
    if !shell_open("msedge.exe", Some(&format!("--app={url}"))) {
        shell_open(url, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutex_is_exclusive_across_handles() {
        let name = format!("Local\\owned-web-test-{}", std::process::id());
        let mut a = InstanceMutex::try_acquire(&name).unwrap();
        assert!(a.held());
        // 別のスレッドからは取れない（同じスレッドだと Mutex は取り直せてしまう）
        let n2 = name.clone();
        assert!(
            !std::thread::spawn(move || InstanceMutex::try_acquire(&n2).unwrap().held())
                .join()
                .unwrap()
        );
        a.release();
        let n3 = name.clone();
        assert!(
            std::thread::spawn(move || InstanceMutex::try_acquire(&n3).unwrap().held())
                .join()
                .unwrap()
        );
    }

    #[test]
    fn alive() {
        assert!(process_alive(std::process::id()));
        assert!(!process_alive(0));
    }
}
