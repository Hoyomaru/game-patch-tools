// Ludifolio 自身の新しい版の知らせの道順（GET・POST /api/version-check → data\update-check.json）。
// GitHub には尋ねない（尋ねるのは画面。ここでは結果を record で渡す）

mod common;
use common::*;
use owned_app::version_check::CURRENT;
use serde_json::{Value, json};

fn post(srv: &Srv, body: Value) -> Value {
    srv.api("POST", "/api/version-check", Some(&body))
}

fn state(srv: &Srv) -> Value {
    serde_json::from_str(&srv.read_data("update-check.json")).unwrap()
}

#[test]
fn ask_allow_record_dismiss() {
    let t = temp_dir("version-check");
    let srv = Srv::start(&t.join("data"), |_| {});

    // It: 初めては尋ねる。前の版の記録がないので「更新しました」は出さず、今の版を覚える
    let v = srv.get("/api/version-check");
    assert_eq!(v["current"], CURRENT);
    assert_eq!(v["ask"], true);
    assert_eq!(v["due"], false);
    assert!(v["updated"].is_null());
    assert_eq!(state(&srv)["lastRun"], CURRENT);

    // It: 確かめてよいと答えると、確かめに行く時になる
    let v = post(&srv, json!({ "action": "allow" }));
    assert_eq!(v["ask"], false);
    assert_eq!(v["due"], true);

    // It: 画面が尋ねた結果（新しい版）を書くと、帯に出す新しい版になり、7 日は確かめに行かない
    let v = post(
        &srv,
        json!({ "action": "record", "version": "v99.0.0", "url": "https://github.com/Hoyomaru/ludifolio/releases/tag/v99.0.0" }),
    );
    assert_eq!(v["newer"], "99.0.0");
    assert_eq!(v["newerUrl"], "https://github.com/Hoyomaru/ludifolio/releases/tag/v99.0.0");
    assert_eq!(v["due"], false);
    assert!(v["lastCheck"].is_i64());

    // It: github.com でないページは使わない
    let v = post(
        &srv,
        json!({ "action": "record", "version": "99.0.0", "url": "https://evil.invalid/" }),
    );
    assert_eq!(v["newerUrl"], "https://github.com/Hoyomaru/ludifolio/releases/tag/v99.0.0");

    // It: 閉じると、その版はもう帯に出さない（最新は残る）
    let v = post(&srv, json!({ "action": "dismiss" }));
    assert!(v["newer"].is_null());
    assert_eq!(v["latest"], "99.0.0");

    // It: 尋ねられなかったときは、わけを残し、前の最新は消さない
    let v = post(&srv, json!({ "action": "record", "error": "GitHub に尋ねられませんでした" }));
    assert_eq!(v["lastError"], "GitHub に尋ねられませんでした");
    assert_eq!(v["latest"], "99.0.0");

    // It: 確かめないと答えると、確かめに行かない
    let v = post(&srv, json!({ "action": "deny" }));
    assert_eq!(v["allow"], false);
    assert_eq!(v["due"], false);

    // It: 知らない操作・結果のない record は断る
    assert_eq!(
        srv.send("POST", "/api/version-check", Some(&json!({ "action": "nope" }))).status,
        400
    );
    assert_eq!(
        srv.send("POST", "/api/version-check", Some(&json!({ "action": "record" }))).status,
        400
    );
}

#[test]
fn updated_once_after_version_up() {
    let t = temp_dir("version-check-up");
    let data = t.join("data");
    // 前に動いたのが古い版
    write(&data.join("update-check.json"), r#"{ "allow": false, "lastRun": "0.0.1" }"#);
    let srv = Srv::start(&data, |_| {});

    // It: 版が上がっていたら「更新しました」を出す
    assert_eq!(srv.get("/api/version-check")["updated"], CURRENT);
    // It: 見たら、もう出さない
    assert!(post(&srv, json!({ "action": "seen" }))["updated"].is_null());
    assert!(srv.get("/api/version-check")["updated"].is_null());
}

#[test]
fn broken_state_file_is_kept_aside() {
    let t = temp_dir("version-check-broken");
    let data = t.join("data");
    write(&data.join("update-check.json"), "{ 壊れた");
    let srv = Srv::start(&data, |_| {});

    // It: 壊れていたら横に写して、空から（尋ねる所から）続ける
    assert_eq!(srv.get("/api/version-check")["ask"], true);
    let copies = std::fs::read_dir(&data)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("update-check.broken-"))
        .count();
    assert_eq!(copies, 1);
}
