// Edge のブックマークを戻す別プロセス（exe を「-Restore …」付きで動かす。src/restore.rs）と、サーバーからそれを使う
// 「バックアップから戻す：Edge」（前は tests/owned-restore.Tests.ps1 と、tests/owned-web-server-bookmarks.Tests.ps1 の最後の Describe）。
// 本物の exe と、Edge の代わりの写した ping を動かす。プロセスの名前で待つ・終わらせるのは Windows だけなので、Windows だけで回す。
// Pester の Describe 1 つを #[test] 1 つにする。別プロセスだけのものは It を #[test] 1 つずつにした（前の結果を使わないので）。
// 作品名・パスはすべて架空のもの
#![cfg(windows)]

mod common;
use common::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Child;

struct RestoreDir {
    dir: PathBuf,
    source: PathBuf,
    target: PathBuf,
}

/// 今のブックマークと、戻すバックアップ（New-RestoreDir）
fn new_restore_dir(name: &str) -> RestoreDir {
    let dir = temp_dir(name);
    let target = dir.join("Bookmarks");
    let source = dir.join("bk").join("Bookmarks-Edge-20260101-000000");
    write(&target, "今の中身");
    write(&source, "戻す中身");
    RestoreDir { dir, source, target }
}

fn restore_args(t: &RestoreDir, source: &Path, wait: &str, timeout: u32, extra: &[&str]) -> Vec<String> {
    let mut a = args(&[
        "-Restore",
        "-Source",
        &s(source),
        "-Target",
        &s(&t.target),
        "-BackupDir",
        &s(&t.dir.join("bk")),
        "-StatusPath",
        &s(&t.dir.join("restore-status.json")),
        "-WaitProcess",
        wait,
        "-TimeoutSeconds",
        &timeout.to_string(),
        "-NoUI",
    ]);
    a.extend(args(extra));
    a
}

/// 別プロセスを最後まで動かし、状態ファイルの中身を返す（Invoke-Restore）
fn invoke_restore(t: &RestoreDir, source: &Path, wait: &str, timeout: u32, extra: &[&str]) -> Value {
    let mut p = spawn(&restore_args(t, source, wait, timeout, extra));
    assert!(wait_exit(&mut p, 120), "別プロセスが終わりません");
    read_json(&t.dir.join("restore-status.json"))
}

fn target_text(t: &RestoreDir) -> String {
    std::fs::read_to_string(&t.target).unwrap()
}

/// バックアップの置き場の、戻す前の分（Bookmarks-*before-restore-*）
fn before_files(bk: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(bk)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with("Bookmarks-") && n.contains("before-restore-")
        })
        .map(|e| e.path())
        .collect()
}

// ---------- Describe: Edge のブックマークを戻す別プロセス ----------

#[test]
fn restores_at_once_when_nothing_to_wait() {
    // It: 待つものがなければすぐ戻し、戻す前の分も残す
    let t = new_restore_dir("r1");
    let st = invoke_restore(&t, &t.source, "", 20, &[]);
    assert_eq!(st["state"], "done", "{st}");
    assert_eq!(target_text(&t), "戻す中身");
    let before = before_files(&t.dir.join("bk"));
    assert_eq!(before.len(), 1);
    assert_eq!(st["before"], before[0].file_name().unwrap().to_string_lossy().as_ref());
    assert_eq!(std::fs::read_to_string(&before[0]).unwrap(), "今の中身");
}

#[test]
fn times_out_when_wait_process_stays() {
    // It: 待つプロセスが終わらなければ時間切れで、ファイルは変えない
    let t = new_restore_dir("r2");
    let fake = FakeWait::new(&t.dir);
    let mut ping = fake.start(30);
    let st = invoke_restore(&t, &t.source, &fake.name, 2, &[]);
    kill(&mut ping);
    assert_eq!(st["state"], "timeout", "{st}");
    assert_eq!(target_text(&t), "今の中身");
}

#[test]
fn restores_after_wait_process_ends() {
    // It: 待つプロセスが終わったら戻す
    let t = new_restore_dir("r3");
    let fake = FakeWait::new(&t.dir);
    let mut ping = fake.start(3);
    let st = invoke_restore(&t, &t.source, &fake.name, 30, &[]);
    assert!(has_exited(&mut ping));
    assert_eq!(st["state"], "done", "{st}");
    assert_eq!(target_text(&t), "戻す中身");
}

#[test]
fn fails_without_backup() {
    // It: バックアップがなければ failed で理由
    let t = new_restore_dir("r4");
    let st = invoke_restore(&t, &t.dir.join("bk").join("ない"), "", 20, &[]);
    assert_eq!(st["state"], "failed", "{st}");
    assert!(st["message"].as_str().unwrap().contains("バックアップ"), "{st}");
    assert_eq!(target_text(&t), "今の中身");
}

#[test]
fn ends_background_process_when_answered_yes() {
    // It: 窓のないプロセスが裏で動き続けるなら、聞いて（はい）終わらせてから戻す
    let t = new_restore_dir("r5");
    let fake = FakeWait::new(&t.dir);
    let mut ping = fake.start(60);
    let st = invoke_restore(
        &t,
        &t.source,
        &fake.name,
        30,
        &["-EndBackgroundAfterSeconds", "1", "-YesToEndBackground"],
    );
    let ended = has_exited(&mut ping);
    kill(&mut ping);
    assert_eq!(st["state"], "done", "{st}");
    assert!(ended);
    assert_eq!(target_text(&t), "戻す中身");
}

#[test]
fn cancel_mark_wins_over_overwritten_status() {
    // It: 「やめる」の印があれば、状態が上書きされていても戻さず、cancelled にする
    // サーバーが cancelled を書いた直後に、別プロセスが waiting で上書きすると、やめたのに戻していた
    let t = new_restore_dir("r7");
    write(&t.dir.join("restore-status.json"), r#"{"state":"starting","pid":0}"#);
    write(&t.dir.join("restore-status.json.cancel"), "cancel");
    let st = invoke_restore(&t, &t.source, "", 20, &[]);
    assert_eq!(st["state"], "cancelled", "{st}");
    assert_eq!(target_text(&t), "今の中身");
}

#[test]
fn cancel_mark_while_waiting_ends_without_restoring() {
    // It: 待っている間に「やめる」の印ができたら、止められなくても自分で終わり、戻さない
    let t = new_restore_dir("r8");
    let fake = FakeWait::new(&t.dir);
    let mut ping = fake.start(60);
    let status = t.dir.join("restore-status.json");
    let mut p = spawn(&restore_args(&t, &t.source, &fake.name, 60, &[]));
    wait_until(20, || std::fs::read_to_string(&status).is_ok_and(|x| x.contains("waiting")));
    write(&t.dir.join("restore-status.json.cancel"), "cancel");
    let ended = wait_exit(&mut p, 15);
    kill(&mut ping);
    kill(&mut p);
    assert!(ended);
    assert_eq!(read_json(&status)["state"], "cancelled");
    assert_eq!(target_text(&t), "今の中身");
}

#[test]
fn does_nothing_when_cancelled_before_start() {
    // It: 起動する前に「やめる」が押されていたら（状態が cancelled）、何もしない
    let t = new_restore_dir("r6");
    write(&t.dir.join("restore-status.json"), r#"{"state":"cancelled","pid":0}"#);
    let st = invoke_restore(&t, &t.source, "", 20, &[]);
    assert_eq!(st["state"], "cancelled", "{st}");
    assert_eq!(target_text(&t), "今の中身");
}

// ---------- Describe: バックアップから戻す：Edge（別プロセスで待って戻す） ----------

/// この exe の名前で、コマンドラインにその文字を含むプロセスの数（Get-CimInstance Win32_Process）
fn count_helpers(needle: &str) -> usize {
    let name = exe().file_name().unwrap().to_string_lossy().into_owned();
    let script = format!(
        "@(Get-CimInstance Win32_Process -Filter \"Name='{name}'\" | Where-Object {{ $_.CommandLine -and $_.CommandLine.Contains($env:NEEDLE) }}).Count"
    );
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &script])
        .env("NEEDLE", needle)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

#[test]
fn edge_restore_through_server() {
    let t = temp_dir("rsE");
    let data = t.join("rsE");
    let edge = data
        .join("Microsoft")
        .join("Edge")
        .join("User Data")
        .join("Default")
        .join("Bookmarks");
    new_test_bookmarks(&edge, false);
    new_check_data(&data, &edge, &[&t.join("ゲーム9")]);
    let bk_dir = data.join("bookmark-backups");
    let name = "Bookmarks-Edge-20260101-000000";
    std::fs::create_dir_all(&bk_dir).unwrap();
    std::fs::copy(&edge, bk_dir.join(name)).unwrap();
    let status = data.join("restore-status.json");
    let fake = FakeWait::new(&t); // Edge の代わり
    let mut srv = Server::start(&data, 18810, 30, &["-SkipBrowserCheck"]);

    let set_edge_changed = || {
        let text = std::fs::read_to_string(&edge).unwrap().replace("RJ01000001", "RJ01999999");
        write(&edge, &text);
    };
    let restore_state = |srv: &Server| srv.api("GET", "/api/backups", None)["restore"].clone();
    let wait_state = |srv: &Server, want: &str| {
        wait_until(20, || restore_state(srv)["state"] == want);
        restore_state(srv)
    };
    let helper_args = |source: &Path, target: &Path, bk: &Path, st: &Path| {
        args(&[
            "-Restore",
            "-Source",
            &s(source),
            "-Target",
            &s(target),
            "-BackupDir",
            &s(bk),
            "-StatusPath",
            &s(st),
            "-WaitProcess",
            &fake.name,
            "-TimeoutSeconds",
            "60",
            "-NoUI",
        ])
    };
    let restore_body = json!({ "name": name });

    // It: Edge のブックマークは別プロセスで戻し、状態が done になる
    set_edge_changed();
    let r = srv.api("POST", "/api/backups/restore", Some(&restore_body));
    assert_eq!(r["kind"], "edgeWaiting", "{r}");
    assert_eq!(r["timeoutMinutes"], 10);
    assert_eq!(wait_state(&srv, "done")["state"], "done");
    assert!(std::fs::read_to_string(&edge).unwrap().contains("RJ01000001"));
    // テスト（-NoBrowser）では知らせの窓を出さないので、別プロセスはすぐ終わる
    assert!(wait_until(8, || count_helpers(&s(&status)) == 0));

    // It: 待っている途中なら、2 つ目は断る
    let mut ping = fake.start(60);
    let mut helper: Child = spawn(&helper_args(&bk_dir.join(name), &edge, &bk_dir, &status));
    wait_state(&srv, "waiting");
    let r = srv.send("POST", "/api/backups/restore", Some(&restore_body));
    assert_eq!(r.status, 400);
    assert!(r.body["error"].as_str().unwrap().contains("準備"), "{}", r.body);

    // It: やめると、待っている別プロセスを止めて cancelled になり、ファイルは変えない
    set_edge_changed();
    assert_eq!(srv.api("POST", "/api/backups/restore-cancel", None)["ok"], true);
    assert!(wait_exit(&mut helper, 10));
    kill(&mut ping);
    assert_eq!(restore_state(&srv)["state"], "cancelled");
    assert!(std::fs::read_to_string(&edge).unwrap().contains("RJ01999999"));

    // It: 状態の pid が後から起動した同じ名前のプロセスなら（使い回し）、待っているとみなさず、やめても止めない
    // 別プロセスと同じ名前のプロセス（別の状態ファイルで待つ別プロセス）を、状態の時刻より後に起動しておく
    let mut ping2 = fake.start(60);
    let d2 = t.join("reuse");
    std::fs::create_dir_all(&d2).unwrap();
    let mut other = spawn(&helper_args(
        &bk_dir.join(name),
        &d2.join("Bookmarks"),
        &d2,
        &d2.join("status.json"),
    ));
    let at = (chrono::Local::now() - chrono::Duration::hours(1)).format("%Y-%m-%dT%H:%M:%S");
    write(
        &status,
        &json!({ "state": "waiting", "pid": other.id(), "source": "x", "target": "x", "before": "", "at": at.to_string(), "message": "" })
            .to_string(),
    );
    let state = restore_state(&srv)["state"].clone();
    srv.api("POST", "/api/backups/restore-cancel", None);
    std::thread::sleep(std::time::Duration::from_millis(500));
    let alive = !has_exited(&mut other);
    kill(&mut other);
    kill(&mut ping2);
    assert_eq!(state, "failed");
    assert!(alive);

    // It: 起動した直後（starting）に「やめる」を押しても、やめたことになる
    let now = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    write(
        &status,
        &json!({ "state": "starting", "pid": 0, "source": "x", "target": "x", "before": "", "at": now, "message": "" }).to_string(),
    );
    srv.api("POST", "/api/backups/restore-cancel", None);
    assert_eq!(restore_state(&srv)["state"], "cancelled");

    // It: 別プロセスがいなくなっていたら failed と出し、次の「戻す」は受ける
    write(
        &status,
        r#"{"state":"waiting","pid":999999,"source":"x","target":"x","before":"","at":"2026-01-01T00:00:00","message":""}"#,
    );
    let r = restore_state(&srv);
    assert_eq!(r["state"], "failed");
    assert!(r["message"].as_str().unwrap().contains("止まりました"), "{r}");
    assert_eq!(srv.api("POST", "/api/backups/restore", Some(&restore_body))["kind"], "edgeWaiting");
    assert_eq!(wait_state(&srv, "done")["state"], "done");
    srv.stop();
}
