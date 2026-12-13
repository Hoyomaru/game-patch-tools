// 設定・更新・照らし合わせの HTTP の振る舞い（前は tests/owned-web-server.Tests.ps1 の、exe を動かさなくてよい Describe）。
// 起動・終了・起動し直し・本物の HTTP の頭を見るものは、exe を動かす crates/bin/tests/server.rs にある。
// Pester の Describe 1 つを #[test] 1 つにし、It は順に「// It: …」の区切りで書く（前の It の結果を次が使う）。
// 作品名・パスはすべて架空のもの

mod common;
use common::*;
use serde_json::{Value, json};

/// 照らし合わせの結果の、ある作品の行（Get-Row）
fn check_row(c: &Value, code: &str) -> Value {
    find(&c["rows"], "code", code).cloned().unwrap()
}

#[test]
fn settings_api() {
    // Describe: 設定の API
    let data = temp_dir("settings");
    // 前の画面が書いた設定（知らない項目も入っている）
    write(
        &data.join("owned-gui-settings.json"),
        r#"{"Sources":["C:\\架空\\Bookmarks"],"GameDirs":[],"Depth":3,"Threshold":0.6,"BookmarkFolder":"お気に入りバー / DL","ExtensionReady":true,"Extra":1}"#,
    );
    let srv = Srv::start(&data, |_| {});
    let settings = || srv.get("/api/settings");
    let put = |body: Value| srv.send("PUT", "/api/settings", Some(&body));

    // It: 今の設定を読める
    let st = settings();
    assert_eq!(st["sources"][0], "C:\\架空\\Bookmarks");
    assert_eq!(st["depth"], 3);
    assert_eq!(st["bookmarkFolder"], "お気に入りバー / DL");
    assert_eq!(st["extensionReady"], true);

    // It: 設定を保存して読み戻せる（日本語のパス）
    let r = srv.api(
        "PUT",
        "/api/settings",
        Some(&json!({ "gameDirs": ["C:\\架空\\ゲーム", "D:\\架空\\未プレイ"] })),
    );
    assert_eq!(len(&r["gameDirs"]), 2);
    assert_eq!(settings()["gameDirs"][0], "C:\\架空\\ゲーム");

    // It: 知らない項目と ExtensionReady はファイルに残る
    let o: Value = serde_json::from_str(srv.read_data("owned-gui-settings.json").trim_start_matches('\u{feff}')).unwrap();
    assert_eq!(o["Extra"], 1);
    assert_eq!(o["ExtensionReady"], true);
    assert_eq!(o["Depth"], 3);

    // It: 範囲外の判定の厳しさ・見る深さは 400
    assert_eq!(put(json!({ "threshold": 2 })).status, 400);
    assert_eq!(put(json!({ "depth": 0 })).status, 400);
    assert_eq!(settings()["threshold"], 0.6);

    // It: 空の行と重複は外す
    let r = srv.api(
        "PUT",
        "/api/settings",
        Some(&json!({ "gameDirs": ["C:\\架空\\ゲーム", "", "C:\\架空\\ゲーム"] })),
    );
    assert_eq!(len(&r["gameDirs"]), 1);

    // It: フォルダ・ファイルは絶対パスだけ（相対パスは、読む場所が起動したフォルダでずれるので断る）
    assert_eq!(put(json!({ "gameDirs": ["架空\\ゲーム"] })).status, 400);
    assert_eq!(put(json!({ "sources": [".\\Bookmarks"] })).status, 400);
    assert_eq!(settings()["gameDirs"][0], "C:\\架空\\ゲーム");

    // It: 拡張機能の印は真偽だけ（文字の "false" を真にしない）
    assert_eq!(put(json!({ "extensionReady": "false" })).status, 400);
    assert_eq!(settings()["extensionReady"], true);

    // It: ブックマークのフォルダの一覧
    let bm = data.join("Bookmarks");
    write(
        &bm,
        r#"{"roots":{"bookmark_bar":{"name":"ブックマーク バー","type":"folder","children":[{"name":"架空の棚","type":"folder","children":[]}]}}}"#,
    );
    let r = srv.get(&format!("/api/bookmark-folders?source={}", enc(&s(&bm))));
    assert!(
        r["folders"].as_array().unwrap().iter().any(|x| x == "ブックマーク バー / 架空の棚"),
        "{r}"
    );

    // It: ないブックマークのファイルは 400
    let r = srv.send("GET", &format!("/api/bookmark-folders?source={}", enc("C:\\架空\\ない")), None);
    assert_eq!(r.status, 400);
}

#[test]
#[cfg_attr(not(windows), ignore = "作品の名前をパスの区切り \\ で切り出す（Windows の答え）")]
fn updates_rename_fixes_library_catalog() {
    // Describe: 更新の API：ライブラリの目録も直す
    let t = temp_dir("updates-lib");
    let data = t.join("updates-lib");
    let games = t.join("ゲーム-updates-lib");
    // ライブラリは exe のあるものを作品にする
    write(&games.join("架空の冒険2 v1.02 [RJ01000001]").join("Game.exe"), "x");
    new_updates_data(&data, &[&games]);
    let srv = Srv::start(&data, |_| {});

    // It: 版を直すと、ライブラリの目録の名前と版も変わり、戻すと戻る
    srv.job_wait("/api/updates/check", &json!({}));
    srv.api(
        "POST",
        "/api/as-results",
        Some(&json!({ "head": head(), "rows": [row("RJ01000001", "v1.10", "v1.02", "新しい版あり")], "done": true })),
    );
    srv.job_wait("/api/library/collect", &json!({}));
    let r = srv.api(
        "POST",
        "/api/updates/rename",
        Some(&json!({ "code": "RJ01000001", "version": "v1.10" })),
    );
    let lib = srv.get("/api/library")["items"].clone();
    let u = srv.api("POST", "/api/updates/undo", Some(&json!({ "log": r["log"] })));
    assert_eq!(len(&lib), 1);
    assert_eq!(lib[0]["name"], "架空の冒険2 v1.10 [RJ01000001]");
    assert_eq!(lib[0]["version"], "1.10");
    assert_eq!(u["done"], 1);
    assert_eq!(srv.get("/api/library")["items"][0]["name"], "架空の冒険2 v1.02 [RJ01000001]");
}

#[test]
fn updates_check_fails_when_no_game_dir() {
    // Describe: 更新の API：ゲームフォルダが全部見つからない
    let t = temp_dir("nodrive");
    let data = t.join("nodrive");
    new_updates_data(&data, &[&t.join("ない1"), &t.join("ない2")]);
    let srv = Srv::start(&data, |_| {});

    // It: check は failed で理由
    let j = srv.job_wait("/api/updates/check", &json!({}));
    assert_eq!(j["state"], "failed", "{j}");
    assert!(!j["error"].as_str().unwrap_or("").is_empty());
}

#[test]
fn check_api() {
    // Describe: 照らし合わせの API
    let t = temp_dir("check");
    let data = t.join("check");
    let games = t.join("ゲーム3");
    mkdirs(&[
        &games.join("架空の冒険2 v1.02 [RJ01000001]"),
        &games.join("架空の旅路"),
        &games.join("夜明けの物語"),
    ]);
    let bm = t.join("export").join("Bookmarks");
    new_test_bookmarks(&bm, false);
    new_check_data(&data, &bm, &[&games], false);
    let srv = Srv::start(&data, |_| {});
    let check = || srv.get("/api/check");
    let links = || srv.read_data("owned-links.json");

    // It: まだ照らし合わせていなければ ran が false
    assert_eq!(check()["ran"], false);

    // It: 照らし合わせると、持っている・たぶん・持っていないに分かれる
    let j = srv.job_wait("/api/check/run", &json!({}));
    assert_eq!(j["state"], "done", "{j}");
    assert_eq!(j["result"]["wishCount"], 4);
    let c = check();
    assert_eq!(c["ran"], true);
    assert_eq!(check_row(&c, "RJ01000001")["status"], "owned");
    assert_eq!(check_row(&c, "RJ01000006")["status"], "owned");
    assert_eq!(check_row(&c, "RJ01000007")["status"], "maybe");
    assert_eq!(check_row(&c, "RJ01000009")["status"], "notowned");
    assert_eq!(check_row(&c, "RJ01000001")["defaultDelete"], true);
    assert_eq!(check_row(&c, "RJ01000007")["defaultDelete"], false);
    assert_eq!(check_row(&c, "RJ01000007")["matchPath"], s(&games.join("夜明けの物語")));
    assert_eq!(c["canDelete"], true);

    // It: 処理が終わった直後に聞いても、後始末の済んだ結果だけが done で返る（間を空けずに何度も聞く）
    // 処理は別のスレッドで動くので、「終わったか」を見たあとに終わると、後始末の前の結果が done で返ることがあった
    for _ in 0..8 {
        let id = srv.api("POST", "/api/check/run", Some(&json!({ "reuse": true })))["id"]
            .as_str()
            .unwrap()
            .to_string();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut j = srv.get(&format!("/api/jobs/{id}"));
        while j["state"] == "running" && std::time::Instant::now() < until {
            j = srv.get(&format!("/api/jobs/{id}"));
        }
        assert_eq!(j["state"], "done", "{j}");
        // 後始末の結果には candCount がある（後始末の前の結果は Cands・Results）
        assert!(j["result"].as_object().unwrap().contains_key("candCount"), "{j}");
        assert_eq!(check()["ran"], true);
    }

    // It: 前回の候補でも同じ結果
    srv.job_wait("/api/check/run", &json!({ "reuse": true }));
    assert_eq!(check_row(&check(), "RJ01000007")["status"], "maybe");

    // It: 「この候補で合っている」と覚えると、持っている（確かめた）になる
    let c = srv.api("POST", "/api/check/link", Some(&json!({ "code": "RJ01000007", "same": true })));
    assert_eq!(check_row(&c, "RJ01000007")["status"], "owned");
    assert_eq!(check_row(&c, "RJ01000007")["confirmed"], true);
    let l: Value = serde_json::from_str(links().trim_start_matches('\u{feff}')).unwrap();
    assert_eq!(l["same"]["RJ01000007"], s(&games.join("夜明けの物語")));
    // その作品の行だけ比べ直した結果は、全部を比べ直したのと同じ（行の順も同じ）
    srv.job_wait("/api/check/run", &json!({ "reuse": true }));
    assert_eq!(c["rows"], check()["rows"]);

    // It: 「合っている」の same が真偽でなければ 400 で、何も覚えない（文字の "false" を真にしない）
    let before = links();
    let r = srv.send("POST", "/api/check/link", Some(&json!({ "code": "RJ01000007", "same": "false" })));
    assert_eq!(r.status, 400);
    assert!(r.body["error"].as_str().unwrap().contains("same"), "{}", r.body);
    assert_eq!(links(), before);

    // It: 「別の作品」と覚えると、その候補を使わない
    let c = srv.api("POST", "/api/check/link", Some(&json!({ "code": "RJ01000007", "same": false })));
    assert_eq!(check_row(&c, "RJ01000007")["status"], "notowned");

    // It: 覚えたときはその作品の行だけ比べ直すが、全部を比べ直したのと同じ結果になる（行の順も同じ）
    let part = check();
    srv.job_wait("/api/check/run", &json!({ "reuse": true }));
    assert_eq!(part["rows"], check()["rows"]);

    // It: 気になるリストに作品がなければ、理由つきで失敗
    srv.api("PUT", "/api/settings", Some(&json!({ "bookmarkFolder": "その他のブックマーク" })));
    let j = srv.job_wait("/api/check/run", &json!({}));
    assert_eq!(j["state"], "failed", "{j}");
    assert!(j["error"].as_str().unwrap().contains("その他のブックマーク"), "{j}");
    srv.api(
        "PUT",
        "/api/settings",
        Some(&json!({ "bookmarkFolder": "ブックマーク バー / 架空の棚" })),
    );
}

#[test]
fn check_follows_updates_screen() {
    // Describe: 照らし合わせの API：更新の画面と合わせる
    let t = temp_dir("check-upd");
    let data = t.join("check-upd");
    let games = t.join("ゲーム3u");
    mkdirs(&[
        &games.join("架空の冒険2 v1.02 [RJ01000001]"),
        &games.join("架空の旅路"),
        &games.join("夜明けの物語"),
    ]);
    let bm = t.join("export-upd").join("Bookmarks");
    new_test_bookmarks(&bm, false);
    new_check_data(&data, &bm, &[&games], false);
    let srv = Srv::start(&data, |_| {});
    srv.job_wait("/api/check/run", &json!({}));

    // It: 更新の画面で版を直したら、前回の候補を捨てて新しい名前で照らし合わせる
    srv.job_wait("/api/updates/check", &json!({}));
    srv.api(
        "POST",
        "/api/as-results",
        Some(&json!({ "head": head(), "rows": [row("RJ01000001", "v1.10", "v1.02", "新しい版あり")], "done": true })),
    );
    srv.api(
        "POST",
        "/api/updates/rename",
        Some(&json!({ "code": "RJ01000001", "version": "v1.10" })),
    );
    srv.job_wait("/api/check/run", &json!({ "reuse": true }));
    let r = check_row(&srv.get("/api/check"), "RJ01000001");
    assert_eq!(r["matchPath"], s(&games.join("架空の冒険2 v1.10 [RJ01000001]")));

    // It: AS の結果があれば、その作品の欄に出る
    assert_eq!(check_row(&srv.get("/api/check"), "RJ01000001")["as"]["version"], "v1.10");
}
