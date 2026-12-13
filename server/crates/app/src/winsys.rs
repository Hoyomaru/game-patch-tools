// OS の部品は platform クレート（server/crates/platform の sys）に移した。ここは今までの呼び名（crate::winsys::…）を残すだけ

pub use platform::sys::*;

/// この名前（拡張子 .exe を除く。大文字小文字は区別しない）で動いているプロセスのうち、
/// このプロセスと同じサインイン（セッション）のもの（Get-Process -Name … | Where-Object SessionId -eq …）
pub fn processes_in_my_session(name: &str) -> Vec<u32> {
    platform::sys::processes_in_my_session(|stem| crate::title::ci_eq(stem, name))
}
