// Windows の部品：名前付き Mutex（二重起動の防止）、プロセスが生きているか、知らせの窓、画面（Edge のアプリ窓）を開く

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, STILL_ACTIVE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, ReleaseMutex, WaitForSingleObject,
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

fn shell_open(file: &str, params: Option<&str>) -> bool {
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
