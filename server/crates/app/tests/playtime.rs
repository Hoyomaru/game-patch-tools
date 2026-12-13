// ライブラリの遊んだ時間と、表紙の画像の 304（前は tests/owned-web-server-playtime.Tests.ps1）。
// Pester の Describe 1 つを #[test] 1 つにし、It は順に「// It: …」の区切りで書く（前の It の結果を次が使う）。
// 遊んだ時間は -FakeLaunch -FakePlaySeconds N：すぐ終わるランチャー（powershell）が N 秒動くもの（ping）を起動する
// （ランチャー型のゲームと同じ形）。数えるのは見張り（watch.rs）なので、Srv::start_watching で exe と同じ見張りを回す。
// 作品名・パスはすべて架空のもの

mod common;
use common::*;
use owned_app::args::Args;
use serde_json::{Value, json};
use std::path::PathBuf;

struct Play {
    data: PathBuf,
    work: PathBuf,
}

/// 遊ぶ作品 1 つ（New-PlayData）
fn new_play_data(name: &str) -> Play {
    let t = temp_dir(&format!("play-{name}"));
    let data = t.join(format!("play-{name}"));
    let games = t.join(format!("ゲーム-play-{name}"));
    let work = games.join("[RJ01000070] 架空の遊び場");
    write(&work.join("Game.exe"), "x");
    new_updates_data(&data, &[&games]);
    Play { data, work }
}

fn start_play(p: &Play, seconds: u64, more: impl FnOnce(&mut Args)) -> Srv {
    let srv = Srv::start_watching(&p.data, |a| {
        a.fake_launch = true;
        a.fake_play_seconds = seconds;
        a.play_poll_seconds = 1;
        more(a);
    });
    srv.job_wait("/api/library/collect", &json!({}));
    srv
}

/// ライブラリの RJ01000070 の行（Get-PlayRow）
fn play_row(srv: &Srv) -> Value {
    find(&srv.get("/api/library")["items"], "code", "RJ01000070").cloned().unwrap()
}

/// 記録に書いた RJ01000070（Read-PlayNote）
fn play_note(data: &std::path::Path) -> Value {
    let text = std::fs::read_to_string(data.join("owned-library-notes.json")).unwrap();
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap();
    v["items"]["RJ01000070"].clone()
}

fn launch(srv: &Srv, path: &std::path::Path) -> Value {
    srv.api("POST", "/api/library/launch", Some(&json!({ "path": s(path) })))
}

#[test]
#[cfg_attr(
    not(windows),
    ignore = "遊んでいる作り物を powershell と ping で起動し、Windows のプロセスの一覧で見張る"
)]
fn play_time_is_counted() {
    let d = new_play_data("a");
    let srv = start_play(&d, 4, |_| {});

    // It: 起動する前は、遊んだ記録なし
    let r = play_row(&srv);
    assert_eq!(r["playSeconds"], 0);
    assert_eq!(r["playCount"], 0);
    assert_eq!(r["playing"], false);

    // It: 起動すると「遊んでいる」になり、ランチャーが終わっても子が動いている間は数え続ける
    assert_eq!(launch(&srv, &d.work)["launched"], true);
    assert_eq!(play_row(&srv)["playing"], true);
    assert!(wait_until(20, || play_row(&srv)["playSeconds"].as_i64().unwrap() >= 2));
    assert_eq!(play_row(&srv)["playing"], true);

    // It: 終わったら記録に書き、「遊んでいる」でなくなる
    assert!(wait_until(30, || play_row(&srv)["playing"] == false));
    let r = play_row(&srv);
    let secs = r["playSeconds"].as_i64().unwrap();
    assert!(secs > 1 && secs < 10, "{secs}");
    assert_eq!(r["playCount"], 1);
    assert!(
        regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T")
            .unwrap()
            .is_match(r["lastPlayed"].as_str().unwrap())
    );
    let n = play_note(&d.data);
    assert_eq!(n["playSeconds"], secs);
    assert_eq!(n["playCount"], 1);

    // It: 印とメモを付けても、遊んだ記録は残る
    srv.api(
        "PUT",
        "/api/library/note",
        Some(&json!({ "key": "RJ01000070", "mark": "cleared", "memo": "" })),
    );
    srv.api(
        "PUT",
        "/api/library/note",
        Some(&json!({ "key": "RJ01000070", "mark": "", "memo": "" })),
    );
    assert_eq!(play_row(&srv)["playCount"], 1);
    assert_eq!(play_note(&d.data)["playCount"], 1);
}

#[test]
#[cfg_attr(
    not(windows),
    ignore = "遊んでいる作り物を powershell と ping で起動し、Windows のプロセスの一覧で見張る"
)]
fn quit_while_playing_records_so_far() {
    let d = new_play_data("b");
    let srv = start_play(&d, 20, |_| {});

    // It: 「終了」を押したら、そこまで記録して終わる
    launch(&srv, &d.work);
    assert!(wait_until(20, || play_row(&srv)["playSeconds"].as_i64().unwrap() >= 3));
    let q = srv.api("POST", "/api/quit", None);
    assert_eq!(q["waiting"], false);
    assert!(srv.wait_exit(15));
    let n = play_note(&d.data);
    assert!(n["playSeconds"].as_i64().unwrap() > 2, "{n}");
    assert_eq!(n["playCount"], 1);
}

#[test]
#[cfg_attr(
    not(windows),
    ignore = "遊んでいる作り物を powershell と ping で起動し、Windows のプロセスの一覧で見張る"
)]
fn idle_does_not_stop_while_playing() {
    let d = new_play_data("c");
    let srv = start_play(&d, 8, |a| a.idle_seconds = 2);

    // It: 合図が途絶えても遊んでいる間は動き、遊び終わったら記録して終わる
    srv.get("/api/ping");
    launch(&srv, &d.work);
    // ここから合図を送らない（画面を閉じたのと同じ）。合図の期限 2 秒を過ぎても終わらない
    assert!(!srv.wait_exit(5));
    assert!(srv.wait_exit(30));
    let n = play_note(&d.data);
    assert!(n["playSeconds"].as_i64().unwrap() > 4, "{n}");
    assert_eq!(n["playCount"], 1);
}

#[test]
#[cfg_attr(
    not(windows),
    ignore = "遊んでいる作り物を powershell と ping で起動し、Windows のプロセスの一覧で見張る"
)]
fn playing_work_refuses_delete_and_rename() {
    let t = temp_dir("play-guard");
    let data = t.join("play-guard");
    let games = t.join("ゲーム-play-guard");
    let old = games.join("架空の冒険2 v1.02 [RJ01000030]");
    let new = games.join("架空の冒険2 v1.10 [RJ01000030]");
    let a = games.join("番号のない作品A");
    for d in [&old, &new, &a] {
        write(&d.join("Game.exe"), "x");
    }
    write(&a.join("readme.txt"), "作品番号 RJ01000020 です");
    new_updates_data(&data, &[&games]);
    write_fake_dlsite(
        &data,
        &json!({ "search": {}, "titles": { "RJ01000020": "架空の作品A", "RJ01000030": "架空の冒険2" } }),
    );
    // 見張りは回さない（遊び終わったことにならないよう）。断るかどうかは、遊んでいる一覧だけで決まる
    let srv = Srv::start(&data, |x| {
        x.fake_launch = true;
        x.fake_play_seconds = 10;
        x.play_poll_seconds = 1;
        x.fake_dlsite = true;
        x.no_recycle = true;
    });
    srv.job_wait("/api/library/collect", &json!({}));
    let err = |r: &Res| r.body["error"].as_str().unwrap_or("").to_string();

    // It: 遊んでいる古い版は、重なった作品として消せない（400 で理由）
    assert_eq!(launch(&srv, &old)["launched"], true);
    srv.job_wait("/api/dedupe/collect", &json!({}));
    let d = srv.get("/api/dedupe");
    let oid = find(&d["groups"][0]["items"], "path", &s(&old)).unwrap()["id"].clone();
    let r = srv.send(
        "POST",
        "/api/dedupe/delete",
        Some(&json!({ "deletes": [oid], "hard": "yes", "gen": d["gen"], "saves": "backup" })),
    );
    assert_eq!(r.status, 400);
    assert!(err(&r).contains("遊んでいる途中"), "{}", r.body);
    assert!(old.exists());

    // It: セーブを写すときは、写し先（残すほう）を遊んでいても断る
    let d = srv.get("/api/dedupe");
    // 遊んでいるのは古い版。新しい版を消して古い版を残し、セーブを古い版へ写す、は断る
    let nid = find(&d["groups"][0]["items"], "path", &s(&new)).unwrap()["id"].clone();
    let r = srv.send(
        "POST",
        "/api/dedupe/delete",
        Some(&json!({ "deletes": [nid], "hard": "yes", "gen": d["gen"], "saves": "copy" })),
    );
    assert_eq!(r.status, 400);
    assert!(new.exists());

    // It: 遊んでいる作品のフォルダ名は変えない（400 で理由）
    assert_eq!(launch(&srv, &a)["launched"], true);
    srv.job_wait("/api/rename/collect", &json!({}));
    srv.job_wait("/api/rename/titles", &json!({}));
    let r = srv.get("/api/rename");
    let row = find(&r["rows"], "oldName", "番号のない作品A").unwrap();
    assert_eq!(row["state"], "ok");
    let res = srv.send("POST", "/api/rename/apply", Some(&json!({ "ids": [row["id"]], "gen": r["gen"] })));
    assert_eq!(res.status, 400);
    assert!(err(&res).contains("遊んでいる途中"), "{}", res.body);
    assert!(a.exists());
}

#[test]
fn cover_not_modified_is_304() {
    let d = new_play_data("cover");
    let cover = d.data.join("covers").join("RJ01000070.jpg");
    std::fs::create_dir_all(cover.parent().unwrap()).unwrap();
    std::fs::write(&cover, [1u8, 2, 3, 4]).unwrap();
    let srv = Srv::start(&d.data, |_| {});
    let get = |since: &str, query: &str| {
        let o = Opt {
            if_modified_since: since,
            ..Opt::bare()
        };
        srv.send_with("GET", &format!("/covers/RJ01000070.jpg{query}"), None, o)
    };

    // It: 初めは中身と Last-Modified を返す
    let r = get("", "");
    assert_eq!(r.status, 200);
    assert_eq!(r.raw.len(), 4);
    assert!(r.header("Last-Modified").ends_with("GMT"), "{}", r.header("Last-Modified"));
    assert_eq!(r.header("Cache-Control"), "no-cache");
    let lm = r.header("Last-Modified").to_string();

    // It: ?v=（取った日時）付きなら、ブラウザがずっと覚えてよい
    let r = get("", "?v=2026-12-01T10%3A00%3A00");
    assert_eq!(r.status, 200);
    assert_eq!(r.raw.len(), 4);
    assert!(r.header("Cache-Control").contains("max-age=31536000"));

    // It: 同じ日時を送ると 304
    assert_eq!(get(&lm, "").status, 304);

    // It: 取り直して変わったら 200
    let f = std::fs::File::options().write(true).open(&cover).unwrap();
    f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(300))
        .unwrap();
    drop(f);
    assert_eq!(get(&lm, "").status, 200);
}
