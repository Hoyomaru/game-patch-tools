// テストで使う部品：PowerShell 版（powershell.exe 5.1）に同じものを通して比べる「突き合わせ」と、決まった並びの乱数

use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// リポジトリの一番上（owned-core.ps1 のある場所）
pub fn repo() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
}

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

/// PowerShell のスクリプトを動かし、-Out に書いた JSON を返す。スクリプトは -Root（リポジトリ）・-In（input の JSON）・-Out を受け取る。
/// スクリプトの中は ASCII だけにする（BOM なしでも 5.1 が読める）
pub fn run_ps(script: &str, input: &Value) -> Value {
    let dir = temp_dir("ps");
    let (ps1, inp, out) = (dir.join("diff.ps1"), dir.join("in.json"), dir.join("out.json"));
    assert!(script.is_ascii(), "スクリプトは ASCII だけにしてください");
    std::fs::write(&ps1, script).unwrap();
    std::fs::write(&inp, serde_json::to_vec(input).unwrap()).unwrap();
    let st = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&ps1)
        .arg("-Root")
        .arg(repo())
        .arg("-In")
        .arg(&inp)
        .arg("-Out")
        .arg(&out)
        .status()
        .expect("powershell.exe を起動できません");
    assert!(st.success(), "PowerShell が失敗しました");
    let text = std::fs::read_to_string(&out).unwrap();
    let v = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    v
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

/// 決まった並びの乱数（毎回同じものを作る）
pub struct Lcg(pub u64);

impl Lcg {
    pub fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }

    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.next(v.len())]
    }
}
