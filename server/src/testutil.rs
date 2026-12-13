// テストで使う部品：テストごとの一時フォルダと、短い名前（8.3 形式）

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

/// テストごとの一時フォルダ（呼ぶたびに別の名前。テストは同じプロセスの中で同時に動く）
pub fn temp_dir(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "owned-web-test-{}-{}-{name}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// temp_dir と同じだが、短い名前（CI の一時フォルダは RUNNER~1 のようになっている）を長い名前に直したもの
pub fn long_temp_dir(name: &str) -> PathBuf {
    let d = temp_dir(name);
    let c = std::fs::canonicalize(&d).unwrap().to_string_lossy().into_owned();
    PathBuf::from(c.strip_prefix(r"\\?\").unwrap_or(&c))
}

/// 短い名前（8.3 形式。CI の一時フォルダは RUNNER~1 のようになっている）。作れなければそのまま
pub fn short_path(p: &std::path::Path) -> String {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let w: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    let mut buf = vec![0u16; 1024];
    // SAFETY: w は 0 で終わる UTF-16。buf の長さを渡す
    let n = unsafe { windows_sys::Win32::Storage::FileSystem::GetShortPathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return p.to_string_lossy().into_owned();
    }
    std::ffi::OsString::from_wide(&buf[..n]).to_string_lossy().into_owned()
}
