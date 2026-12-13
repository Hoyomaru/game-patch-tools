// Edge のブックマークを、Edge が全部終わるのを待ってからバックアップで戻す（窓なしの別プロセス。前の owned-restore.ps1）。
// Ludifolio の画面も Edge で開いているので、画面のサーバーではなく、この別プロセスが待つ。
// サーバーが自分の exe を「-Restore」付きで起動する（bookmark_tools::start_restore_helper）。引数は owned-restore.ps1 と同じ名前。
// 状態は -StatusPath の JSON に書く：waiting（待っている）→ done・timeout・failed（サーバーが cancelled にすることもある）

use crate::bookmark_file::{self, ps_compact_json};
use crate::fsx;
use crate::shell::{self, BoxIcon};
use crate::title::ci_eq;
use crate::winsys;
use chrono::Local;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct RestoreArgs {
    /// 戻すバックアップ
    pub source: PathBuf,
    /// 戻し先の Bookmarks
    pub target: PathBuf,
    /// 戻す前の分を置く場所
    pub backup_dir: PathBuf,
    pub status_path: PathBuf,
    /// このプロセスが全部終わるのを待つ（空なら待たない）
    pub wait_process: String,
    pub timeout_seconds: u64,
    /// 窓のない Edge がこの秒数残っていたら、終わらせてよいか聞く
    pub end_background_after_seconds: u64,
    /// 知らせの窓を出さない（テスト用）
    pub no_ui: bool,
    /// -NoUI のとき、終わらせてよいかに「はい」と答える（テスト用）
    pub yes_to_end_background: bool,
}

/// 戻す処理として起動されたか（最初の引数が -Restore）
pub fn is_restore(args: &[String]) -> bool {
    args.first().is_some_and(|a| ci_eq(a, "-Restore"))
}

/// 引数を読む（最初の -Restore を含む）
pub fn parse(items: &[String]) -> Result<RestoreArgs, String> {
    let mut a = RestoreArgs {
        source: PathBuf::new(),
        target: PathBuf::new(),
        backup_dir: PathBuf::new(),
        status_path: PathBuf::new(),
        wait_process: "msedge".into(),
        timeout_seconds: 600,
        end_background_after_seconds: 20,
        no_ui: false,
        yes_to_end_background: false,
    };
    let mut it = items.iter().skip(1);
    while let Some(raw) = it.next() {
        let Some(name) = raw.strip_prefix('-') else {
            return Err(format!("知らない引数です: {raw}"));
        };
        let mut value = || it.next().cloned().ok_or_else(|| format!("-{name} の値がありません"));
        let number = |v: String| v.trim().parse::<u64>().map_err(|_| format!("-{name} の値が数ではありません: {v}"));
        match name.to_ascii_lowercase().as_str() {
            "source" => a.source = PathBuf::from(value()?),
            "target" => a.target = PathBuf::from(value()?),
            "backupdir" => a.backup_dir = PathBuf::from(value()?),
            "statuspath" => a.status_path = PathBuf::from(value()?),
            "waitprocess" => a.wait_process = value()?,
            "timeoutseconds" => a.timeout_seconds = number(value()?)?,
            "endbackgroundafterseconds" => a.end_background_after_seconds = number(value()?)?,
            "noui" => a.no_ui = true,
            "yestoendbackground" => a.yes_to_end_background = true,
            _ => return Err(format!("知らない引数です: {raw}")),
        }
    }
    for (v, n) in [
        (&a.source, "Source"),
        (&a.target, "Target"),
        (&a.backup_dir, "BackupDir"),
        (&a.status_path, "StatusPath"),
    ] {
        if v.as_os_str().is_empty() {
            return Err(format!("-{n} がありません"));
        }
    }
    Ok(a)
}

/// 戻す処理として動かし、終わりのコードを返す（引数を読めなければ 2）
pub fn main(items: &[String]) -> i32 {
    match parse(items) {
        Ok(a) => std::panic::catch_unwind(|| run(&a)).unwrap_or_else(|p| {
            let msg = format!("panic: {}", crate::jobs::panic_text(&p));
            Restorer::new(&a).fail(&msg)
        }),
        Err(e) => {
            if !items.iter().any(|x| ci_eq(x, "-NoUI")) {
                winsys::error_box(&format!("Edge のブックマークを戻せませんでした。\n\n{e}"), shell::LAUNCHER_NAME);
            }
            2
        }
    }
}

fn leaf(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

struct Restorer<'a> {
    a: &'a RestoreArgs,
    cancel_path: PathBuf,
}

/// 待つ間に起きたこと
enum Waited {
    /// 待つものがいなくなった
    Gone,
    /// 時間切れ
    Timeout,
    /// 「やめる」が押された
    Cancelled,
}

impl<'a> Restorer<'a> {
    fn new(a: &'a RestoreArgs) -> Self {
        let mut c = a.status_path.clone().into_os_string();
        c.push(".cancel");
        Restorer {
            a,
            cancel_path: PathBuf::from(c),
        }
    }

    fn write_status(&self, state: &str, message: &str, before: &str) -> Result<(), String> {
        let o = json!({
            "state": state, "pid": std::process::id(), "source": leaf(&self.a.source),
            "target": self.a.target.to_string_lossy(), "before": before,
            "at": Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(), "message": message,
        });
        fsx::write_text_safely(&self.a.status_path, &ps_compact_json(&o)).map_err(|e| fsx::error_text(&e))
    }

    fn note(&self, text: &str, icon: BoxIcon) {
        if !self.a.no_ui {
            shell::note_box(text, icon);
        }
    }

    /// 画面のサーバーが「やめる」を押されたら真。サーバーは状態を cancelled にするほか、横に <状態>.cancel の印を置く。
    /// 状態はこのプロセスも書くので上書きしてしまうことがあるが、印はこのプロセスが書かないので、消えない
    fn cancelled(&self) -> bool {
        if self.cancel_path.exists() {
            return true;
        }
        std::fs::read_to_string(&self.a.status_path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok())
            .and_then(|v| {
                v.as_object()
                    .and_then(|o| crate::values::get_ci(o, "state"))
                    .map(crate::values::ps_string)
            })
            .is_some_and(|s| ci_eq(&s, "cancelled"))
    }

    /// やめたことを状態に書いて終わる（戻さない）
    fn exit_cancelled(&self) -> i32 {
        let _ = self.write_status("cancelled", "やめたので、戻していません。", "");
        0
    }

    fn fail(&self, msg: &str) -> i32 {
        let _ = self.write_status("failed", msg, "");
        self.note(&format!("Edge のブックマークを戻せませんでした。\n\n{msg}"), BoxIcon::Error);
        1
    }

    /// 待つプロセス（この Windows のサインインの分だけ。ほかのユーザーの Edge は見ない）
    fn waiting(&self) -> Vec<u32> {
        if self.a.wait_process.is_empty() {
            return Vec::new();
        }
        winsys::processes_in_my_session(&self.a.wait_process)
    }

    fn any_window(pids: &[u32]) -> bool {
        let w = winsys::pids_with_main_window();
        pids.iter().any(|p| w.contains(p))
    }

    /// 窓が全部閉じているのに裏で動き続けている Edge（スタートアップ ブーストなど）を、聞いてから終わらせる。
    /// 終わらせたら Some(true)。聞いている間に「やめる」が押されたら None
    fn stop_background_if_allowed(&self) -> Option<bool> {
        let procs = self.waiting();
        if procs.is_empty() || Self::any_window(&procs) {
            return Some(false);
        }
        let yes = if self.a.no_ui {
            self.a.yes_to_end_background
        } else {
            shell::ask_box(
                "Edge の窓は全部閉じましたが、Edge が裏で動き続けています（スタートアップ ブーストや、閉じても拡張機能を動かし続ける設定のため）。\n\n裏の Edge を終わらせて、ブックマークを戻しますか？\n（「いいえ」なら、Edge が終わるのをそのまま待ちます）",
            )
        };
        if !yes {
            return Some(false);
        }
        // 聞いている間に画面で「やめる」が押されていたら、Edge を終わらせない
        if self.cancelled() {
            return None;
        }
        // 聞いている間に窓を開いていたら、終わらせない
        let procs = self.waiting();
        if Self::any_window(&procs) {
            return Some(false);
        }
        for pid in procs {
            winsys::wait_exit_or_kill(pid, 0);
        }
        std::thread::sleep(Duration::from_secs(1));
        Some(true)
    }

    /// 待つプロセスが全部終わるまで待つ
    fn wait(&self) -> Waited {
        let start = Instant::now();
        let until = start + Duration::from_secs(self.a.timeout_seconds);
        let mut asked = false;
        loop {
            if self.cancelled() {
                return Waited::Cancelled;
            }
            if self.waiting().is_empty() {
                // 閉じた直後にまた起動することがあるので、少しおいてもう一度確かめる
                if self.a.wait_process.is_empty() {
                    return Waited::Gone;
                }
                std::thread::sleep(Duration::from_secs(2));
                if self.waiting().is_empty() {
                    return Waited::Gone;
                }
            }
            if Instant::now() >= until {
                return Waited::Timeout;
            }
            if !asked && start.elapsed() >= Duration::from_secs(self.a.end_background_after_seconds) {
                let procs = self.waiting();
                // 窓のある Edge が残っているうちは聞かない（聞くのは、窓が全部閉じたあと 1 回だけ）
                if !procs.is_empty() && !Self::any_window(&procs) {
                    asked = true;
                    match self.stop_background_if_allowed() {
                        None => return Waited::Cancelled,
                        Some(true) => continue,
                        Some(false) => {}
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    fn run(&self) -> Result<i32, String> {
        self.write_status("waiting", "", "")?;
        // waiting を書く直前に「やめる」が押されていると、サーバーの書いた cancelled を上書きしているので、印で確かめ直す
        if self.cancelled() {
            return Ok(self.exit_cancelled());
        }
        if !self.a.source.is_file() {
            return Err(format!("戻すバックアップが見つかりません（{}）。", leaf(&self.a.source)));
        }
        match self.wait() {
            Waited::Cancelled => return Ok(self.exit_cancelled()),
            Waited::Timeout => {
                // [math]::Round と同じく、ちょうど半分は偶数へ
                let min = ((self.a.timeout_seconds as f64) / 60.0).round_ties_even().max(1.0) as u64;
                self.write_status(
                    "timeout",
                    &format!("{min} 分たっても Edge が終わらなかったので、戻していません。"),
                    "",
                )?;
                self.note(
                    &format!(
                        "{min} 分たっても Edge が終わらなかったので、ブックマークは戻していません。\n\nEdge は、窓を全部閉じても裏で動き続けることがあります（タスクトレイのアイコンや、設定の「スタートアップ ブースト」「Microsoft Edge が終了してもバックグラウンドの拡張機能とアプリの実行を続行する」）。それも終わらせてから、もう一度戻してください。"
                    ),
                    BoxIcon::Warning,
                );
                return Ok(0);
            }
            Waited::Gone => {}
        }
        // 戻す直前にもう一度（Edge が終わるのを待つ最後の 2 秒の間に押されたとき）
        if self.cancelled() {
            return Ok(self.exit_cancelled());
        }
        let before = bookmark_file::backup_file(&self.a.target, &self.a.backup_dir, "before-restore")
            .map_err(|e| format!("ブックマークのバックアップを取れません: {}", fsx::error_text(&e)))?;
        std::fs::copy(&self.a.source, &self.a.target).map_err(|e| format!("バックアップを戻せません: {}", fsx::error_text(&e)))?;
        let before = leaf(&before);
        self.write_status("done", "", &before)?;
        self.note(
            &format!("Edge のブックマークを戻しました。Edge を起動して確かめてください。\n\n戻す前の分は {before} に残してあります。"),
            BoxIcon::Information,
        );
        Ok(0)
    }
}

/// 戻す処理の本体。終わりのコード（失敗は 1）
pub fn run(a: &RestoreArgs) -> i32 {
    let r = Restorer::new(a);
    // 起動する前に画面で「やめる」が押されていたら、何もしない
    if r.cancelled() {
        return r.exit_cancelled();
    }
    match r.run() {
        Ok(code) => code,
        Err(msg) => r.fail(&msg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("owned-restore-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("bk")).unwrap();
        std::fs::write(d.join("Bookmarks"), "今の中身").unwrap();
        std::fs::write(d.join("bk").join("Bookmarks-Edge-20260101-000000"), "戻す中身").unwrap();
        d
    }

    fn args_for(d: &Path, source: &str) -> RestoreArgs {
        parse(&s(&[
            "-Restore",
            "-Source",
            &d.join("bk").join(source).to_string_lossy(),
            "-Target",
            &d.join("Bookmarks").to_string_lossy(),
            "-BackupDir",
            &d.join("bk").to_string_lossy(),
            "-StatusPath",
            &d.join("restore-status.json").to_string_lossy(),
            "-WaitProcess",
            "",
            "-NoUI",
        ]))
        .unwrap()
    }

    fn status(d: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(d.join("restore-status.json")).unwrap()).unwrap()
    }

    #[test]
    fn parses_same_names_as_powershell_any_case() {
        assert!(is_restore(&s(&["-restore"])) && !is_restore(&s(&["-DataDir", "x"])) && !is_restore(&[]));
        let a = parse(&s(&[
            "-Restore",
            "-source",
            "a",
            "-TARGET",
            "b",
            "-BackupDir",
            "c",
            "-StatusPath",
            "d",
            "-TimeoutSeconds",
            "30",
            "-EndBackgroundAfterSeconds",
            "1",
            "-YesToEndBackground",
        ]))
        .unwrap();
        assert_eq!(
            (a.wait_process.as_str(), a.timeout_seconds, a.end_background_after_seconds),
            ("msedge", 30, 1)
        );
        assert!(a.yes_to_end_background && !a.no_ui);
        assert!(parse(&s(&["-Restore", "-Source", "a"])).unwrap_err().contains("-Target"));
        assert!(parse(&s(&["-Restore", "-Nope"])).is_err());
        assert!(
            parse(&s(&[
                "-Restore",
                "-Source",
                "a",
                "-Target",
                "b",
                "-BackupDir",
                "c",
                "-StatusPath",
                "d",
                "-TimeoutSeconds",
                "x"
            ]))
            .is_err()
        );
    }

    #[test]
    fn restores_now_when_nothing_to_wait_for_and_keeps_before() {
        let d = temp("now");
        assert_eq!(run(&args_for(&d, "Bookmarks-Edge-20260101-000000")), 0);
        let st = status(&d);
        assert_eq!(st["state"], "done");
        assert_eq!(st["pid"], std::process::id());
        assert_eq!(std::fs::read_to_string(d.join("Bookmarks")).unwrap(), "戻す中身");
        let before = st["before"].as_str().unwrap().to_string();
        assert!(before.contains("before-restore"), "{before}");
        assert_eq!(std::fs::read_to_string(d.join("bk").join(&before)).unwrap(), "今の中身");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_backup_fails_with_reason() {
        let d = temp("missing");
        assert_eq!(run(&args_for(&d, "ない")), 1);
        let st = status(&d);
        assert_eq!(st["state"], "failed");
        assert!(st["message"].as_str().unwrap().contains("バックアップ"));
        assert_eq!(std::fs::read_to_string(d.join("Bookmarks")).unwrap(), "今の中身");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cancel_mark_or_cancelled_state_stops_before_restoring() {
        // 印があれば、状態が上書きされていても戻さない
        let d = temp("mark");
        std::fs::write(d.join("restore-status.json"), r#"{"state":"starting","pid":0}"#).unwrap();
        std::fs::write(d.join("restore-status.json.cancel"), "cancel").unwrap();
        assert_eq!(run(&args_for(&d, "Bookmarks-Edge-20260101-000000")), 0);
        assert_eq!(status(&d)["state"], "cancelled");
        assert_eq!(std::fs::read_to_string(d.join("Bookmarks")).unwrap(), "今の中身");
        let _ = std::fs::remove_dir_all(&d);
        // 起動する前に cancelled（大文字小文字は区別しない）
        let d = temp("state");
        std::fs::write(d.join("restore-status.json"), r#"{"State":"Cancelled","pid":0}"#).unwrap();
        assert_eq!(run(&args_for(&d, "Bookmarks-Edge-20260101-000000")), 0);
        assert_eq!(status(&d)["state"], "cancelled");
        assert_eq!(std::fs::read_to_string(d.join("Bookmarks")).unwrap(), "今の中身");
        let _ = std::fs::remove_dir_all(&d);
    }
}
