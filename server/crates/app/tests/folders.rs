// フォルダ名をそろえる・重なった作品の HTTP の振る舞い（前は tests/owned-web-server-folders.Tests.ps1）。
// Pester の Describe 1 つを #[test] 1 つにし、It は順に「// It: …」の区切りで書く（前の It の結果を次が使う）。
// 作品名・パスはすべて架空のもの

mod common;
use common::*;
use serde_json::{Value, json};
use std::path::Path;

/// 一覧の中の、元の名前がその名前の行（Get-RenRow）
fn ren_row(r: &Value, name: &str) -> Value {
    find(&r["rows"], "oldName", name).cloned().unwrap()
}

/// games の中の、名前がその頭のフォルダの数（Get-ChildItem -Directory | Where-Object Name -like '頭*'）
fn dirs_like(games: &Path, prefix: &str) -> usize {
    std::fs::read_dir(games)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir() && e.file_name().to_string_lossy().starts_with(prefix))
        .count()
}

fn ok_ids(r: &Value) -> Vec<Value> {
    r["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["state"] == "ok")
        .map(|x| x["id"].clone())
        .collect()
}

fn games_with_exe(games: &Path, names: &[&str]) {
    for n in names {
        write(&games.join(n).join("Game.exe"), "x");
    }
}

#[test]
#[cfg_attr(not(windows), ignore = "作品の名前をパスの区切り \\ で切り出す（Windows の答え）")]
fn rename_api() {
    let t = temp_dir("ren");
    let data = t.join("ren");
    let games = t.join("ゲーム6");
    let (a, c) = (games.join("番号のない作品A"), games.join("消える作品C"));
    games_with_exe(&games, &["番号のない作品A", "名前だけの作品B", "消える作品C"]);
    write(&a.join("readme.txt"), "作品番号 RJ01000020 です");
    write(&c.join("readme.txt"), "作品番号 RJ01000022 です");
    write(&games.join("名前だけの作品B").join("SakuhinB.exe"), "x");
    new_updates_data(&data, &[&games]);
    write_fake_dlsite(
        &data,
        &json!({
            "search": { "名前だけの作品B": [{ "code": "RJ01000021", "title": "名前だけの作品B" }] },
            "titles": { "RJ01000020": "架空の作品A", "RJ01000021": "架空の作品B", "RJ01000022": "架空の作品C" }
        }),
    );
    let srv = Srv::start(&data, |x| x.fake_dlsite = true);
    let list = || srv.get("/api/rename");

    // It: 対象を集めると、中に番号がある作品と、番号のない作品に分かれる
    let j = srv.job_wait("/api/rename/collect", &json!({}));
    assert_eq!(j["state"], "done");
    assert_eq!(j["result"]["searchTerms"], 1);
    let r = list();
    assert_eq!(ren_row(&r, "番号のない作品A")["code"], "RJ01000020");
    assert_eq!(ren_row(&r, "名前だけの作品B")["state"], "nocode");

    // It: 番号を入れられる行には、調べるための手がかり（フォルダ名・exe の名前。Game は除く）が付く
    let w = ren_row(&list(), "名前だけの作品B")["words"].clone();
    let kinds: Vec<String> = w
        .as_array()
        .unwrap()
        .iter()
        .map(|x| format!("{}={}", x["kind"].as_str().unwrap(), x["text"].as_str().unwrap()))
        .collect();
    assert_eq!(kinds.join("|"), "フォルダ名=名前だけの作品B|exe=SakuhinB");
    assert_eq!(w[0]["term"], "名前だけの作品B");

    // It: DLsite で検索すると候補が付き、作品名を取ると変えられるになる
    let j = srv.job_wait("/api/rename/search", &json!({}));
    assert_eq!(j["result"]["searched"], 1);
    let b2 = ren_row(&list(), "名前だけの作品B");
    assert!(find(&b2["choices"], "code", "RJ01000021").is_some());
    srv.job_wait("/api/rename/titles", &json!({}));
    let a2 = ren_row(&list(), "番号のない作品A");
    assert_eq!(a2["state"], "ok");
    assert!(a2["newName"].as_str().unwrap().starts_with("RJ01000020 架空の作品A"));

    // It: 番号を入れると、作品名は裏の処理でその番号だけ取り、その作品も変えられるになる。番号でなければ 400
    let b2 = ren_row(&list(), "名前だけの作品B");
    let code_path = format!("/api/rename/{}/code", b2["id"]);
    let r = srv.send("POST", &code_path, Some(&json!({ "text": "なにか", "gen": list()["gen"] })));
    assert_eq!(r.status, 400);
    let r = srv.api("POST", &code_path, Some(&json!({ "text": "RJ01000021", "gen": list()["gen"] })));
    // 番号を入れた要求の中では作品名を取らない（取るまで画面全体が止まるため）
    assert_eq!(r["fetchTitle"], true);
    assert_eq!(r["code"], "RJ01000021");
    assert_eq!(ren_row(&r["list"], "名前だけの作品B")["state"], "notitle");
    let j = srv.job_wait("/api/rename/titles", &json!({ "code": "RJ01000021" }));
    assert_eq!(j["result"]["fetched"], 1);
    assert_eq!(j["result"]["failed"], 0);
    assert_eq!(ren_row(&list(), "名前だけの作品B")["state"], "ok");
    // もう作品名があれば、取りに行かない
    let r2 = srv.api("POST", &code_path, Some(&json!({ "text": "RJ01000021", "gen": list()["gen"] })));
    assert_eq!(r2["fetchTitle"], false);
    assert_eq!(ren_row(&r2["list"], "名前だけの作品B")["state"], "ok");

    // It: 作品名を取る処理に、一覧にない番号を送っても、取りに行かない
    let j = srv.job_wait("/api/rename/titles", &json!({ "code": "RJ09999999" }));
    assert_eq!(j["result"]["fetched"], 0);
    assert_eq!(j["result"]["failed"], 0);

    // It: ids がない・整数でないときは 400 で、どれも変えない（0 行目を変えない）
    let r = list();
    assert_eq!(srv.send("POST", "/api/rename/apply", Some(&json!({ "gen": r["gen"] }))).status, 400);
    assert_eq!(
        srv.send("POST", "/api/rename/apply", Some(&json!({ "ids": ["x"], "gen": r["gen"] })))
            .status,
        400
    );
    assert_eq!(ok_ids(&list()).len(), ok_ids(&r).len());
    assert_eq!(dirs_like(&games, "RJ01000020"), 0);

    // It: 名前を変えると変わり、元のフォルダが消えていた行だけ飛ばし、記録で戻せる
    let r = list();
    std::fs::remove_dir_all(&c).unwrap();
    let res = srv.api("POST", "/api/rename/apply", Some(&json!({ "ids": ok_ids(&r), "gen": r["gen"] })));
    assert_eq!(res["done"], 2);
    assert_eq!(len(&res["failed"]), 1);
    assert!(!a.exists());
    assert_eq!(dirs_like(&games, "RJ01000020"), 1);
    let u = srv.api("POST", "/api/rename/undo", Some(&json!({ "log": res["log"] })));
    assert_eq!(u["done"], 2);
    assert!(a.exists());
    assert_eq!(len(&list()["logs"]), 1);
}

#[test]
#[cfg_attr(not(windows), ignore = "検索する名前をパスの区切り \\ で切り出す（Windows の答え）")]
fn rename_search_gives_up_after_three_failures() {
    let t = temp_dir("ren2");
    let data = t.join("ren2");
    let games = t.join("ゲーム7");
    games_with_exe(&games, &["作品一", "作品二", "作品三", "作品四"]);
    new_updates_data(&data, &[&games]);
    write_fake_dlsite(
        &data,
        &json!({ "search": { "作品一": "fail", "作品二": "fail", "作品三": "fail", "作品四": "fail" }, "titles": {} }),
    );
    let srv = Srv::start(&data, |x| x.fake_dlsite = true);

    // It: 3 回続けて失敗したら止める
    srv.job_wait("/api/rename/collect", &json!({}));
    let j = srv.job_wait("/api/rename/search", &json!({}));
    assert_eq!(j["result"]["gaveUp"], true, "{j}");
    assert_eq!(j["result"]["searched"], 3);
}

#[test]
fn dedupe_api() {
    let t = temp_dir("dd");
    let data = t.join("dd");
    let games = t.join("ゲーム8");
    let (old, new) = (
        games.join("架空の冒険2 v1.02 [RJ01000030]"),
        games.join("架空の冒険2 v1.10 [RJ01000030]"),
    );
    games_with_exe(
        &games,
        &[
            "架空の冒険2 v1.02 [RJ01000030]",
            "架空の冒険2 v1.10 [RJ01000030]",
            "別の作品 [RJ01000031]",
        ],
    );
    new_updates_data(&data, &[&games]);
    let srv = Srv::start(&data, |x| x.no_recycle = true);
    let id_of = |g: &Value, p: &Path| find(&g["items"], "path", &s(p)).unwrap()["id"].clone();

    // It: 同じ番号の 2 つが 1 組になり、新しい版を残す提案になる
    let j = srv.job_wait("/api/dedupe/collect", &json!({}));
    assert_eq!(j["state"], "done");
    let d = srv.get("/api/dedupe");
    assert_eq!(len(&d["groups"]), 1);
    let g = &d["groups"][0];
    assert_eq!(find(&g["items"], "path", &s(&old)).unwrap()["delete"], true);
    assert_eq!(find(&g["items"], "path", &s(&new)).unwrap()["delete"], false);

    // It: code で 1 作品の組だけに絞れる
    assert_eq!(len(&srv.get("/api/dedupe?code=RJ01000031")["groups"]), 0);
    assert_eq!(len(&srv.get("/api/dedupe?code=RJ01000030")["groups"]), 1);

    // It: 組の全部を選ぶと断る
    let d = srv.get("/api/dedupe");
    let all: Vec<Value> = d["groups"][0]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].clone())
        .collect();
    let r = srv.send(
        "POST",
        "/api/dedupe/delete",
        Some(&json!({ "deletes": all, "hard": "yes", "gen": d["gen"] })),
    );
    assert_eq!(r.status, 400);
    assert!(old.exists());

    // It: 古い方を消すと消え、新しい方は残る
    let d = srv.get("/api/dedupe");
    let oid = id_of(&d["groups"][0], &old);
    let j = srv.job_wait("/api/dedupe/delete", &json!({ "deletes": [oid], "hard": "yes", "gen": d["gen"] }));
    assert_eq!(j["state"], "done");
    assert_eq!(j["result"]["done"], 1);
    assert!(!old.exists());
    assert!(new.exists());
    assert_eq!(len(&srv.get("/api/dedupe")["groups"]), 0);
}

#[test]
#[cfg_attr(not(windows), ignore = "作品の名前をパスの区切り \\ で切り出す（Windows の答え）")]
fn dedupe_keeps_saves() {
    let t = temp_dir("dd-save");
    let data = t.join("dd-save");
    let games = t.join("ゲーム-save");
    let (old, new) = (
        games.join("架空の冒険3 v1.00 [RJ01000050]"),
        games.join("架空の冒険3 v1.10 [RJ01000050]"),
    );
    for d in [&old, &new] {
        mkdirs(&[&d.join("www")]);
        write(&d.join("Game.exe"), "x");
    }
    write(&old.join("www").join("save").join("file1.rpgsave"), "old-save");
    new_updates_data(&data, &[&games]);
    let srv = Srv::start(&data, |x| x.no_recycle = true);

    // It: 探すと、セーブのあるものに数が付く（ないものは null）
    srv.job_wait("/api/dedupe/collect", &json!({}));
    let d = srv.get("/api/dedupe");
    let g = &d["groups"][0];
    let o = find(&g["items"], "path", &s(&old)).unwrap();
    assert_eq!(o["saves"]["count"], 1);
    assert_eq!(o["saves"]["bytes"], 8);
    assert_eq!(o["saves"]["tooBig"], false);
    assert!(
        regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T")
            .unwrap()
            .is_match(o["saves"]["latest"].as_str().unwrap())
    );
    assert!(find(&g["items"], "path", &s(&new)).unwrap()["saves"].is_null());

    // It: 退避先の外のフォルダは開かない
    let outside = t.join("退避先の外");
    mkdirs(&[&outside]);
    let r = srv.send("POST", "/api/save-backups/open-folder", Some(&json!({ "dir": s(&outside) })));
    assert_eq!(r.status, 400);

    // It: 消すと、退避してから残すほうへ写し、結果に数と退避先が出る
    let oid = o["id"].clone();
    let j = srv.job_wait(
        "/api/dedupe/delete",
        &json!({ "deletes": [oid], "hard": "yes", "gen": d["gen"], "saves": "copy" }),
    );
    assert_eq!(j["state"], "done", "{j}");
    let res = &j["result"];
    assert_eq!(res["done"], 1);
    assert_eq!(res["savesBackedUp"], 1);
    assert_eq!(res["savesCopied"], 1);
    assert!(
        res["saveBackupDir"].as_str().unwrap().contains(&s(&data.join("save-backups"))),
        "{res}"
    );
    assert_eq!(
        std::fs::read_to_string(new.join("www").join("save").join("file1.rpgsave")).unwrap(),
        "old-save"
    );
    assert_eq!(count_files(&data.join("save-backups"), "file1.rpgsave"), 1);
}

/// フォルダの中（下も全部）の、その名前のファイルの数
fn count_files(dir: &Path, name: &str) -> usize {
    let mut n = 0;
    for e in std::fs::read_dir(dir).unwrap().filter_map(Result::ok) {
        let p = e.path();
        if p.is_dir() {
            n += count_files(&p, name);
        } else if e.file_name().to_string_lossy() == name {
            n += 1;
        }
    }
    n
}

#[test]
fn jobs_finish_without_polling() {
    let t = temp_dir("fin");
    let data = t.join("fin");
    let games = t.join("ゲーム-fin");
    games_with_exe(&games, &["架空の冒険2 v1.02 [RJ01000040]", "架空の冒険2 v1.10 [RJ01000040]"]);
    new_updates_data(&data, &[&games]);
    let srv = Srv::start_watching(&data, |x| x.no_recycle = true);

    // It: 処理を始めたあと様子を聞かなくても、終われば一覧ができている（途中で画面を読み直したとき）
    srv.api("POST", "/api/dedupe/collect", Some(&json!({})));
    assert!(wait_until(30, || len(&srv.get("/api/dedupe")["groups"]) == 1));

    // It: 処理が動いていなければ、終了は待たない（waiting が偽）
    let q = srv.api("POST", "/api/quit", None);
    assert_eq!(q["waiting"], false);
    assert!(srv.wait_exit(15));
}

#[test]
fn review_stage3_findings() {
    let t = temp_dir("rv3");
    let data = t.join("rv3");
    let games = t.join("ゲーム10");
    let old = games.join("架空の冒険2 v1.02 [RJ01000030]");
    let a = games.join("番号のない作品A");
    games_with_exe(
        &games,
        &[
            "架空の冒険2 v1.02 [RJ01000030]",
            "架空の冒険2 v1.10 [RJ01000030]",
            "番号のない作品A",
        ],
    );
    write(&a.join("readme.txt"), "作品番号 RJ01000020 です");
    let bm1 = t.join("rv3a").join("Bookmarks");
    let bm2 = t.join("rv3b").join("Bookmarks");
    new_test_bookmarks(&bm1, false);
    new_test_bookmarks(&bm2, false);
    new_check_data(&data, &bm1, &[&games], false);
    let sp = data.join("owned-gui-settings.json");
    let mut o: Value = serde_json::from_str(&std::fs::read_to_string(&sp).unwrap()).unwrap();
    o["Sources"] = json!([s(&bm1), s(&bm2)]);
    write(&sp, &o.to_string());
    write_fake_dlsite(&data, &json!({ "search": {}, "titles": { "RJ01000020": "架空の作品A" } }));
    let srv = Srv::start(&data, |x| {
        x.skip_browser_check = true;
        x.fake_dlsite = true;
        x.no_recycle = true;
    });

    // It: 重なった作品：古い一覧（世代が違う）のまま消そうとすると断る
    srv.job_wait("/api/dedupe/collect", &json!({}));
    let d = srv.get("/api/dedupe");
    let oid = find(&d["groups"][0]["items"], "path", &s(&old)).unwrap()["id"].clone();
    let r = srv.send(
        "POST",
        "/api/dedupe/delete",
        Some(&json!({ "deletes": [oid], "hard": "yes", "gen": "old" })),
    );
    assert_eq!(r.status, 400);
    srv.job_wait("/api/dedupe/collect", &json!({}));
    let r = srv.send(
        "POST",
        "/api/dedupe/delete",
        Some(&json!({ "deletes": [oid], "hard": "yes", "gen": d["gen"] })),
    );
    assert_eq!(r.status, 400);
    assert!(old.exists());

    // It: フォルダ名：古い一覧のまま名前を変えようとすると断る
    srv.job_wait("/api/rename/collect", &json!({}));
    let r = srv.get("/api/rename");
    srv.job_wait("/api/rename/collect", &json!({}));
    assert_eq!(
        srv.send("POST", "/api/rename/apply", Some(&json!({ "ids": [0], "gen": r["gen"] })))
            .status,
        400
    );
    let res = srv.send(
        "POST",
        "/api/rename/0/code",
        Some(&json!({ "text": "RJ01000020", "gen": r["gen"] })),
    );
    assert_eq!(res.status, 400);
    assert!(a.exists());

    // It: まとめて追加：ブックマークが 2 つあっても、選んだ書き込み先で下見できる
    let j = srv.job_wait(
        "/api/bulk-add/preview",
        &json!({ "text": "https://www.dlsite.com/maniax/work/=/product_id/RJ01000041.html", "fetchTitles": false, "skipOwned": false, "target": s(&bm2) }),
    );
    assert_eq!(j["state"], "done", "{j}");
    let x = srv.api("POST", "/api/bulk-add/apply", Some(&json!({ "planId": j["result"]["planId"] })));
    assert_eq!(x["results"][0]["file"], s(&bm2));
    assert!(std::fs::read_to_string(&bm2).unwrap().contains("RJ01000041"));
    assert!(!std::fs::read_to_string(&bm1).unwrap().contains("RJ01000041"));
}

#[test]
#[cfg_attr(not(windows), ignore = "作品の名前をパスの区切り \\ で切り出す（Windows の答え）")]
fn rename_failed_midway_keeps_rows() {
    let t = temp_dir("ren-fail");
    let data = t.join("ren-fail");
    let games = t.join("ゲーム-ren-fail");
    let a = games.join("番号のない作品A");
    games_with_exe(&games, &["番号のない作品A", "番号のない作品B"]);
    write(&a.join("readme.txt"), "作品番号 RJ01000020 です");
    write(&games.join("番号のない作品B").join("readme.txt"), "作品番号 RJ01000021 です");
    new_updates_data(&data, &[&games]);
    write_fake_dlsite(
        &data,
        &json!({ "search": {}, "titles": { "RJ01000020": "架空の作品A", "RJ01000021": "架空の作品B" } }),
    );
    let srv = Srv::start(&data, |x| x.fake_dlsite = true);
    srv.job_wait("/api/rename/collect", &json!({}));
    srv.job_wait("/api/rename/titles", &json!({}));
    let count = |r: &Value, state: &str| count_where(&r["rows"], |x| x["state"] == state);

    // It: 記録を書けずに失敗しても、選ばなかった行は「変えられる」のまま残る
    // 記録のフォルダの場所にファイルを置いて、書けなくする
    write(&data.join("rename-logs"), "x");
    let r = srv.get("/api/rename");
    let ra = ren_row(&r, "番号のない作品A");
    assert_ne!(
        srv.send("POST", "/api/rename/apply", Some(&json!({ "ids": [ra["id"]], "gen": r["gen"] })))
            .status,
        200
    );
    assert!(a.exists());
    let after = srv.get("/api/rename");
    assert_eq!(count(&after, "ok"), 2);
    assert_eq!(count(&after, "skip"), 0);

    // It: 直せば、もう一度変えられる
    std::fs::remove_file(data.join("rename-logs")).unwrap();
    let r = srv.get("/api/rename");
    let res = srv.api("POST", "/api/rename/apply", Some(&json!({ "ids": ok_ids(&r), "gen": r["gen"] })));
    assert_eq!(res["done"], 2);
}
