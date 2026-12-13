// ライブラリの HTTP の振る舞い（前は tests/owned-web-server-library.Tests.ps1）。
// Pester の Describe 1 つを #[test] 1 つにし、It は順に「// It: …」の区切りで書く（前の It の結果を次が使う）。
// 作品名・パスはすべて架空のもの

mod common;
use common::*;
use serde_json::json;

#[test]
#[cfg_attr(not(windows), ignore = "作品の名前をパスの区切り \\ で切り出す（Windows の答え）")]
fn library_api() {
    let t = temp_dir("lib");
    let data = t.join("lib");
    let games = t.join("ゲーム-lib");
    let house = games.join("[RJ01000060] 架空の館 v1.0");
    let garden = games.join("番号のない庭");
    let zip = games.join("[RJ01000061] 包みの話.zip");
    let sky = games.join("Steam 1234560 架空の空");
    mkdirs(&[&house.join("www").join("save"), &garden, &sky]);
    write(&sky.join("Game.exe"), "x");
    write(&house.join("Game.exe"), "x");
    write(&house.join("unins000.exe"), "x");
    write(&house.join("www").join("save").join("file1.rpgsave"), "save-1");
    write(&garden.join("Game.exe"), "x");
    write(&garden.join("Config.exe"), "x");
    write(&zip, "zip");
    new_updates_data(&data, &[&games]);
    write_fake_dlsite(
        &data,
        &json!({ "search": {}, "titles": {},
                 "info": { "RJ01000060": { "work_name": "架空の館（DLsite）", "work_image": "//img.dlsite.jp/x/RJ01000060_img_main.jpg" } } }),
    );
    let srv = Srv::start(&data, |a| {
        a.fake_dlsite = true;
        a.fake_launch = true;
    });
    let lib_row = |name: &str| find(&srv.get("/api/library")["items"], "name", name).cloned().unwrap();

    // It: 集める前は空
    let r = srv.get("/api/library");
    assert!(r["scannedAt"].as_str().unwrap_or("").is_empty());
    assert_eq!(len(&r["items"]), 0);
    assert_eq!(len(&r["marks"]), 4);

    // It: 集め直すと、番号のない作品・アーカイブも入り、目録が保存される
    let j = srv.job_wait("/api/library/collect", &json!({}));
    assert_eq!(j["state"], "done");
    assert_eq!(j["result"]["count"], 4);
    let r = srv.get("/api/library");
    assert!(regex::Regex::new(r"^\d{4}-").unwrap().is_match(r["scannedAt"].as_str().unwrap()));
    assert_eq!(len(&r["items"]), 4);
    assert!(data.join("owned-library.json").exists());

    // It: 版・大きさ・セーブ・あるかないか
    let h = lib_row("[RJ01000060] 架空の館 v1.0");
    assert_eq!(h["code"], "RJ01000060");
    assert_eq!(h["version"], "1.0");
    assert!(h["size"].as_i64().unwrap() > 0);
    assert_eq!(h["saves"]["count"], 1);
    assert_eq!(h["exists"], true);
    assert_eq!(lib_row("[RJ01000061] 包みの話")["isArchive"], true);

    // It: AS の結果を付ける
    srv.api(
        "POST",
        "/api/as-results",
        Some(&json!({ "head": head(), "rows": [row("RJ01000060", "1.1", "1.0", "新しい版あり")], "done": true })),
    );
    let h = lib_row("[RJ01000060] 架空の館 v1.0");
    assert_eq!(h["as"]["cmp"], "新しい版あり");
    assert_eq!(h["as"]["latest"], "1.1");

    // It: 印とメモを付けられ、知らない印は断る
    srv.api(
        "PUT",
        "/api/library/note",
        Some(&json!({ "key": "RJ01000060", "mark": "playing", "memo": "2 章" })),
    );
    let h = lib_row("[RJ01000060] 架空の館 v1.0");
    assert_eq!(h["mark"], "playing");
    assert_eq!(h["memo"], "2 章");
    let r = srv.send(
        "PUT",
        "/api/library/note",
        Some(&json!({ "key": "RJ01000060", "mark": "nope", "memo": "" })),
    );
    assert_eq!(r.status, 400);
    assert!(data.join("owned-library-notes.json").exists());

    // It: exe が 1 つなら起動する（アンインストーラーは数えない）
    let r = srv.api("POST", "/api/library/launch", Some(&json!({ "path": s(&house) })));
    assert_eq!(r["launched"], true);
    assert!(srv.read_data("fake-launch.txt").contains(&s(&house.join("Game.exe"))));

    // It: 2 つ以上なら選ばせ、選んだら起動して覚える
    let r = srv.api("POST", "/api/library/launch", Some(&json!({ "path": s(&garden) })));
    assert_eq!(r["launched"], false);
    assert_eq!(r["choose"], json!(["Config.exe", "Game.exe"]));
    let r = srv.api(
        "POST",
        "/api/library/launch",
        Some(&json!({ "path": s(&garden), "exe": "Game.exe" })),
    );
    assert_eq!(r["launched"], true);
    assert_eq!(lib_row("番号のない庭")["exe"], "Game.exe");
    assert_eq!(
        srv.api("POST", "/api/library/launch", Some(&json!({ "path": s(&garden) })))["launched"],
        true
    );

    // It: ゲームフォルダの外・アーカイブ・一覧にない exe は断る
    let outside = t.join("ゲームフォルダの外");
    mkdirs(&[&outside]);
    write(&outside.join("Game.exe"), "x");
    assert_eq!(
        srv.send("POST", "/api/library/launch", Some(&json!({ "path": s(&outside) })))
            .status,
        400
    );
    assert_eq!(
        srv.send("POST", "/api/library/launch", Some(&json!({ "path": s(&zip) }))).status,
        400
    );
    let r = srv.send(
        "POST",
        "/api/library/launch",
        Some(&json!({ "path": s(&house), "exe": "unins000.exe" })),
    );
    assert_eq!(r.status, 400);

    // It: 表紙を取ると、作品名と画像が付き、見つからない作品は覚える
    let j = srv.job_wait("/api/library/covers", &json!({}));
    assert_eq!(j["state"], "done");
    assert_eq!(j["result"]["got"], 2);
    assert_eq!(j["result"]["missing"], 1);
    let h = lib_row("[RJ01000060] 架空の館 v1.0");
    assert_eq!(h["title"], "架空の館（DLsite）");
    let cover = regex::Regex::new(r"^/covers/RJ01000060\.jpg\?v=\S+$").unwrap();
    assert!(cover.is_match(h["cover"].as_str().unwrap()), "{}", h["cover"]);
    assert!(lib_row("[RJ01000061] 包みの話")["cover"].as_str().unwrap_or("").is_empty());

    // It: Steam の番号がフォルダ名にある作品も、お店から表紙を取る
    let sr = lib_row("Steam 1234560 架空の空");
    let cover = regex::Regex::new(r"^/covers/Steam_1234560\.jpg\?v=\S+$").unwrap();
    assert!(cover.is_match(sr["cover"].as_str().unwrap()), "{}", sr["cover"]);
    assert_eq!(sr["title"], "Steam 1234560 架空の空");
    assert!(lib_row("番号のない庭")["cover"].as_str().unwrap_or("").is_empty());

    // It: 表紙の画像は合言葉なしの GET で出し、ほかの名前は 404
    assert_eq!(srv.send_with("GET", "/covers/RJ01000060.jpg", None, Opt::bare()).status, 200);
    assert_eq!(srv.send_with("GET", "/covers/Steam_1234560.jpg", None, Opt::bare()).status, 200);
    assert_eq!(srv.send_with("GET", "/covers/RJ01000061.jpg", None, Opt::bare()).status, 404);
    assert_eq!(srv.send_with("GET", "/covers/index.json", None, Opt::bare()).status, 404);
}

#[test]
#[cfg_attr(not(windows), ignore = "作品の名前をパスの区切り \\ で切り出す（Windows の答え）")]
fn library_catalog_follows_rename_and_delete() {
    let t = temp_dir("lib-sync");
    let data = t.join("lib-sync");
    let games = t.join("ゲーム-lib-sync");
    let a = games.join("番号のない作品A");
    let old = games.join("架空の冒険4 v1.00 [RJ01000080]");
    let new = games.join("架空の冒険4 v1.10 [RJ01000080]");
    for d in [&a, &old, &new] {
        mkdirs(&[&d.join("www")]);
        write(&d.join("Game.exe"), "x");
    }
    write(&a.join("readme.txt"), "作品番号 RJ01000020 です");
    write(&old.join("www").join("save").join("file1.rpgsave"), "old-save");
    new_updates_data(&data, &[&games]);
    write_fake_dlsite(
        &data,
        &json!({ "search": {}, "titles": { "RJ01000020": "架空の作品A", "RJ01000080": "架空の冒険4" } }),
    );
    let srv = Srv::start(&data, |x| {
        x.fake_dlsite = true;
        x.no_recycle = true;
    });
    let lib = || srv.get("/api/library")["items"].clone();
    srv.job_wait("/api/library/collect", &json!({}));
    let a_key = format!("path:{}", s(&a).to_lowercase());
    srv.api(
        "PUT",
        "/api/library/note",
        Some(&json!({ "key": a_key, "mark": "playing", "memo": "序盤" })),
    );
    srv.api(
        "PUT",
        "/api/library/note",
        Some(&json!({ "key": "RJ01000080", "mark": "later", "memo": "" })),
    );
    let rename_a = || {
        srv.job_wait("/api/rename/collect", &json!({}));
        srv.job_wait("/api/rename/titles", &json!({}));
        let r = srv.get("/api/rename");
        let ids: Vec<_> = r["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|x| x["oldName"] == "番号のない作品A" && x["state"] == "ok")
            .map(|x| x["id"].clone())
            .collect();
        assert_eq!(ids.len(), 1);
        srv.api("POST", "/api/rename/apply", Some(&json!({ "ids": ids, "gen": r["gen"] })))
    };

    // It: 名前を変えると、調べ直さなくてもライブラリが新しい名前・番号になり、印とメモが付いてくる
    let res = rename_a();
    assert_eq!(res["done"], 1);
    let sync_log = res["log"].clone();
    let l = lib();
    assert_eq!(len(&l), 3);
    assert!(find(&l, "name", "番号のない作品A").is_none());
    let r = find(&l, "code", "RJ01000020").unwrap();
    assert!(r["name"].as_str().unwrap().starts_with("RJ01000020 架空の作品A"), "{}", r["name"]);
    assert_eq!(r["exists"], true);
    assert_eq!(r["mark"], "playing");
    assert_eq!(r["memo"], "序盤");

    // It: 戻すと、ライブラリも元の名前に戻り、印とメモも戻る
    let u = srv.api("POST", "/api/rename/undo", Some(&json!({ "log": sync_log })));
    assert_eq!(u["done"], 1);
    let l = lib();
    let r = find(&l, "name", "番号のない作品A").unwrap();
    assert_eq!(r["path"], s(&a));
    assert!(r["code"].as_str().unwrap_or("").is_empty());
    assert_eq!(r["mark"], "playing");
    assert_eq!(r["memo"], "序盤");

    // It: 重なった作品を消すと、ライブラリから外れ、セーブを写した残すほうは数え直される
    srv.job_wait("/api/dedupe/collect", &json!({}));
    let d = srv.get("/api/dedupe");
    let oid = find(&d["groups"][0]["items"], "path", &s(&old)).unwrap()["id"].clone();
    let j = srv.job_wait(
        "/api/dedupe/delete",
        &json!({ "deletes": [oid], "hard": "yes", "gen": d["gen"], "saves": "copy" }),
    );
    assert_eq!(j["result"]["done"], 1);
    assert_eq!(j["result"]["savesCopied"], 1);
    let l = lib();
    assert_eq!(len(&l), 2);
    assert!(find(&l, "path", &s(&old)).is_none());
    let kept = find(&l, "path", &s(&new)).unwrap();
    assert_eq!(kept["saves"]["count"], 1);
    assert_eq!(kept["mark"], "later");

    // It: 目録を書き換えられなくても、名前の変更は失敗にせず、ログに書く
    let cat = data.join("owned-library.json");
    set_readonly(&cat, true);
    let res = rename_a();
    set_readonly(&cat, false);
    assert_eq!(res["done"], 1);
    assert!(srv.read_data("owned-web-error.log").contains("ライブラリの目録を直せませんでした"));
}

fn set_readonly(p: &std::path::Path, on: bool) {
    let mut perm = std::fs::metadata(p).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(on);
    std::fs::set_permissions(p, perm).unwrap();
}
