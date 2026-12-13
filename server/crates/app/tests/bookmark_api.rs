// ブックマークを消す・書き換える・バックアップから戻す HTTP の振る舞い（前は tests/owned-web-server-bookmarks.Tests.ps1）。
// Pester の Describe（Context）1 つを #[test] 1 つにし、It は順に「// It: …」の区切りで書く（前の It の結果を次が使う）。
// Edge のブックマークを別プロセス（-Restore）で戻すものは、exe そのものを動かすので crates/bin のテストにある。
// 作品名・パスはすべて架空のもの

mod common;
use common::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Edge のブックマークの置き場の形（…\Microsoft\Edge\User Data\Default\Bookmarks）
fn edge_bookmarks(base: &Path) -> PathBuf {
    base.join("Microsoft")
        .join("Edge")
        .join("User Data")
        .join("Default")
        .join("Bookmarks")
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

fn first_result(r: &Value) -> Value {
    r["results"][0].clone()
}

fn delete(srv: &Srv, codes: &[&str]) -> Value {
    srv.api("POST", "/api/check/delete", Some(&json!({ "codes": codes })))
}

/// 作品のフォルダ（ブックマークを消す API の 4 つで使う。Describe の頭）
fn delete_games(t: &Path) -> PathBuf {
    let games = t.join("ゲーム4");
    mkdirs(&[
        &games.join("架空の冒険2 v1.02 [RJ01000001]"),
        &games.join("架空の旅路"),
        &games.join("夜明けの物語"),
    ]);
    games
}

/// フォルダの中の、名前がその頭で、その文字を含むものの数
fn count_names(dir: &Path, prefix: &str, contains: &str) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with(prefix) && n.contains(contains)
        })
        .count()
}

#[test]
fn delete_plain_not_synced() {
    // Describe: ブックマークを消す API / Context: Edge 以外で同期がオフ（ファイルを直接書き換える）
    let t = temp_dir("del1");
    let games = delete_games(&t);
    let data = t.join("del1");
    let bm = t.join("plain").join("Bookmarks");
    new_test_bookmarks(&bm, false);
    new_check_data(&data, &bm, &[&games], false);
    let srv = Srv::start(&data, |a| a.skip_browser_check = true);
    srv.job_wait("/api/check/run", &json!({}));

    // It: 選んだ作品だけ消え、バックアップができ、「たぶん」は合っていると覚える
    let x = first_result(&delete(&srv, &["RJ01000001", "RJ01000007"]));
    assert_eq!(x["kind"], "done", "{x}");
    assert_eq!(x["removed"], 2);
    assert!(Path::new(x["backup"].as_str().unwrap()).exists());
    let text = read(&bm);
    assert!(!text.contains("RJ01000001"));
    assert!(!text.contains("RJ01000007"));
    assert!(text.contains("RJ01000006"));
    let links: Value = serde_json::from_str(read(&data.join("owned-links.json")).trim_start_matches('\u{feff}')).unwrap();
    assert_eq!(links["same"]["RJ01000007"], s(&games.join("夜明けの物語")));
}

#[test]
fn delete_plain_synced() {
    // Describe: ブックマークを消す API / Context: Edge 以外で同期がオン
    let t = temp_dir("del2");
    let games = delete_games(&t);
    let data = t.join("del2");
    let bm = t.join("synced").join("Bookmarks");
    new_test_bookmarks(&bm, true);
    new_check_data(&data, &bm, &[&games], false);
    let srv = Srv::start(&data, |a| a.skip_browser_check = true);
    srv.job_wait("/api/check/run", &json!({}));

    // It: 書き換えずに理由を返す
    let x = first_result(&delete(&srv, &["RJ01000001"]));
    assert_eq!(x["kind"], "skipped", "{x}");
    assert!(x["reason"].as_str().unwrap().contains("同期"));
    assert!(read(&bm).contains("RJ01000001"));
}

#[test]
fn delete_edge_with_extension() {
    // Describe: ブックマークを消す API / Context: Edge（拡張機能で書き換える）
    let t = temp_dir("del3");
    let games = delete_games(&t);
    let data = t.join("del3");
    let bm = edge_bookmarks(&t);
    new_test_bookmarks(&bm, true);
    new_check_data(&data, &bm, &[&games], false);
    let srv = Srv::start(&data, |a| a.skip_browser_check = true);
    srv.job_wait("/api/check/run", &json!({}));

    // It: 拡張機能を入れたと答えていなければ、入れ方を返して何もしない
    let x = first_result(&delete(&srv, &["RJ01000001"]));
    assert_eq!(x["kind"], "needExtension", "{x}");
    assert!(x["extensionDir"].as_str().unwrap().ends_with("edge-extension"), "{x}");

    // It: 入れたと答えると、Edge で開く URL ができ、書き換わらなければ changed が false
    srv.api("PUT", "/api/settings", Some(&json!({ "extensionReady": true })));
    let x = first_result(&delete(&srv, &["RJ01000001"]));
    assert_eq!(x["kind"], "edge", "{x}");
    assert_eq!(x["steps"], 1);
    let id = x["id"].as_str().unwrap();
    let o = srv.api("POST", &format!("/api/bookmark-ops/{id}/open"), Some(&json!({ "step": 0 })));
    assert!(
        o["url"]
            .as_str()
            .unwrap()
            .starts_with("https://www.dlsite.com/maniax/#gpt-bookmarks="),
        "{o}"
    );
    let d = srv.api("POST", &format!("/api/bookmark-ops/{id}/done"), Some(&json!({ "step": 0 })));
    assert_eq!(d["changed"], false);
    assert_eq!(std::fs::read_dir(data.join("bookmark-backups")).unwrap().count(), 1);
}

#[test]
fn delete_exported_file_only() {
    // Describe: ブックマークを消す API / Context: エクスポートしたファイルだけ
    let t = temp_dir("del4");
    let games = delete_games(&t);
    let data = t.join("del4");
    let txt = t.join("export.txt");
    write(&txt, "https://www.dlsite.com/maniax/work/=/product_id/RJ01000001.html 架空の冒険2");
    new_check_data(&data, &txt, &[&games], false);
    let srv = Srv::start(&data, |a| a.skip_browser_check = true);

    // It: 消せないことを理由つきで知らせる
    let c = srv.get("/api/check");
    assert_eq!(c["canDelete"], false);
    assert!(c["deleteNote"].as_str().unwrap().contains("エクスポート"), "{c}");
    let r = srv.send("POST", "/api/check/delete", Some(&json!({ "codes": ["RJ01000001"] })));
    assert_eq!(r.status, 400);
}

#[test]
fn review_stage2_needs_extension_first() {
    // Describe: レビュー（段階 2）で見つかったこと
    let t = temp_dir("rev2");
    let games = t.join("ゲーム5");
    mkdirs(&[&games.join("架空の冒険2 v1.02 [RJ01000001]")]);
    let data = t.join("rev2");
    let plain = t.join("rev2plain").join("Bookmarks");
    let edge = edge_bookmarks(&t.join("rev2edge"));
    new_test_bookmarks(&plain, false);
    new_test_bookmarks(&edge, true);
    new_check_data(&data, &plain, &[&games], false);
    let sp = data.join("owned-gui-settings.json");
    let mut o: Value = serde_json::from_str(&read(&sp)).unwrap();
    o["Sources"] = json!([s(&plain), s(&edge)]);
    write(&sp, &o.to_string());
    let srv = Srv::start(&data, |a| a.skip_browser_check = true);
    srv.job_wait("/api/check/run", &json!({}));

    // It: 拡張機能がまだなら、ほかのファイルも含めて何も変えずに入れ方だけを返す
    let r = delete(&srv, &["RJ01000001", "RJ01000007"]);
    assert_eq!(len(&r["results"]), 1, "{r}");
    assert_eq!(r["results"][0]["kind"], "needExtension");
    assert!(read(&plain).contains("RJ01000001"));
    assert!(!data.join("owned-links.json").exists());
}

#[test]
fn bookmark_write_apis() {
    // Describe: ブックマークを書き換える 3 つの API
    let t = temp_dir("bmw");
    let data = t.join("bmw");
    let games = t.join("ゲーム9");
    mkdirs(&[&games.join("架空の冒険2 v1.02 [RJ01000001]")]);
    let bm = t.join("bmwplain").join("Bookmarks");
    new_test_bookmarks(&bm, false);
    new_check_data(&data, &bm, &[&games], false);
    write_fake_dlsite(&data, &json!({ "search": {}, "titles": {} }));
    let srv = Srv::start(&data, |a| {
        a.skip_browser_check = true;
        a.fake_dlsite = true;
    });

    // It: まとめて追加の下見：フォルダにある・持っている・作品名なしを数え、残りだけ足す
    let text = [
        "https://www.dlsite.com/maniax/work/=/product_id/RJ01000001.html",
        "https://www.dlsite.com/maniax/work/=/product_id/RJ01000006.html",
        "https://www.dlsite.com/maniax/work/=/product_id/RJ01000040.html",
    ]
    .join("\n");
    let j = srv.job_wait(
        "/api/bulk-add/preview",
        &json!({ "text": text, "fetchTitles": false, "skipOwned": true }),
    );
    assert_eq!(j["state"], "done", "{j}");
    let res = &j["result"];
    assert_eq!(res["added"], 1, "{res}");
    assert_eq!(res["skippedInFolder"], 1);
    assert_eq!(res["owned"], 1);
    assert_eq!(res["noTitle"], 1);
    let x = first_result(&srv.api("POST", "/api/bulk-add/apply", Some(&json!({ "planId": res["planId"] }))));
    assert_eq!(x["kind"], "done", "{x}");
    assert_eq!(x["count"], 1);
    assert!(read(&bm).contains("RJ01000040"));

    // It: AS で見つかった作品をまとめる：読み込んだ AS の結果で見つかった作品を、サブフォルダへ移す
    srv.job_wait("/api/check/run", &json!({}));
    let line = |v: &Value| {
        v.as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap())
            .collect::<Vec<_>>()
            .join("\t")
    };
    let tsv = format!("{}\r\n{}", line(&head()), line(&row("RJ01000009", "v1.0", "", "")));
    assert_eq!(srv.api("POST", "/api/check/as-import", Some(&json!({ "text": tsv })))["count"], 1);
    let p = srv.api("POST", "/api/as-move/preview", Some(&json!({ "name": "ASで見つかった" })));
    assert_eq!(p["moved"], 1, "{p}");
    assert_eq!(p["created"], true);
    let x = first_result(&srv.api("POST", "/api/as-move/apply", Some(&json!({ "planId": p["planId"] }))));
    assert_eq!(x["kind"], "done", "{x}");
    let o: Value = serde_json::from_str(&read(&bm)).unwrap();
    let shelf = find(&o["roots"]["bookmark_bar"]["children"], "name", "架空の棚").unwrap();
    let sub = find(&shelf["children"], "name", "ASで見つかった").unwrap();
    let n = count_where(&sub["children"], |c| c["url"].as_str().unwrap_or("").contains("RJ01000009"));
    assert_eq!(n, 1);

    // It: バックアップの一覧から戻すと、戻す前の分も取ってから上書きする
    let list = srv.get("/api/backups")["items"].clone();
    assert!(len(&list) >= 2, "{list}");
    let oldest = list.as_array().unwrap().last().unwrap().clone();
    let r = srv.api("POST", "/api/backups/restore", Some(&json!({ "name": oldest["name"] })));
    assert_eq!(r["kind"], "done", "{r}");
    assert_eq!(count_names(&data.join("bookmark-backups"), "Bookmarks-", "before-restore-"), 1);
    assert!(!read(&bm).contains("RJ01000040"));

    // It: バックアップの外の名前は断る
    let r = srv.send("POST", "/api/backups/restore", Some(&json!({ "name": "..\\..\\Bookmarks" })));
    assert_eq!(r.status, 400);
}

#[test]
fn restore_refused_when_synced() {
    // Describe: バックアップから戻す：同期がオン
    let t = temp_dir("bmw2");
    let data = t.join("bmw2");
    let bm = t.join("bmw2synced").join("Bookmarks");
    new_test_bookmarks(&bm, true);
    new_check_data(&data, &bm, &[&t.join("ゲーム9")], false);
    let backups = data.join("bookmark-backups");
    mkdirs(&[&backups]);
    std::fs::copy(&bm, backups.join("Bookmarks-Other-20260101-000000")).unwrap();
    let srv = Srv::start(&data, |a| a.skip_browser_check = true);

    // It: 戻さずに理由を返す
    let r = srv.send(
        "POST",
        "/api/backups/restore",
        Some(&json!({ "name": "Bookmarks-Other-20260101-000000" })),
    );
    assert_eq!(r.status, 400);
    assert!(r.body["error"].as_str().unwrap().contains("同期"), "{}", r.body);
}

#[test]
fn backups_same_second_newest_first() {
    // Describe: バックアップの一覧：同じ秒に取った分
    let t = temp_dir("bmw3");
    let data = t.join("bmw3");
    let bm = t.join("bmw3plain").join("Bookmarks");
    new_test_bookmarks(&bm, false);
    new_check_data(&data, &bm, &[&t.join("ゲーム9")], false);
    let backups = data.join("bookmark-backups");
    mkdirs(&[&backups]);
    // 読む順に左右されないよう、後に取った分から作る
    for n in [
        "Bookmarks-Other-20260101-000000-10",
        "Bookmarks-Other-20260101-000000-2",
        "Bookmarks-Other-20260101-000000",
    ] {
        std::fs::copy(&bm, backups.join(n)).unwrap();
    }
    let srv = Srv::start(&data, |a| a.skip_browser_check = true);

    // It: 名前の後ろの番号が大きい（後に取った）分から並べる
    let names: Vec<String> = srv.get("/api/backups")["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        names,
        [
            "Bookmarks-Other-20260101-000000-10",
            "Bookmarks-Other-20260101-000000-2",
            "Bookmarks-Other-20260101-000000"
        ]
    );
}
