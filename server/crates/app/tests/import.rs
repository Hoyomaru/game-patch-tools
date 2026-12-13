// 「更新」の新しい版を取り込む HTTP の振る舞い（前は tests/owned-web-server-import.Tests.ps1）。
// Pester の Describe 1 つを #[test] 1 つにし、It は順に「// It: …」の区切りで書く（前の It の結果を次が使う）。
// 作品名・パスはすべて架空のもの

mod common;
use common::*;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};

/// ファイルを置く（名前の区切りは /）
fn new_tree(dir: &Path, files: &[(&str, &str)]) {
    for (k, v) in files {
        write(&dir.join(k), v);
    }
}

/// zip を作る（New-ImportZip。名前は UTF-8）
fn new_zip(path: &Path, files: &[(&str, &str)]) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let opt = zip::write::SimpleFileOptions::default();
    for (k, v) in files {
        z.start_file(*k, opt).unwrap();
        z.write_all(v.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    path.to_path_buf()
}

struct Case {
    srv: Srv,
    base: PathBuf,
    games: PathBuf,
    old: PathBuf,
    new: PathBuf,
}

/// 持っている作品 1 つ（セーブあり）・AS の結果（新しい版あり）まで用意する（Start-ImportServer）。library でライブラリ（印とメモ）も
fn start_import(name: &str, library: bool, args: impl FnOnce(&mut owned_app::args::Args)) -> Case {
    let base = temp_dir(name);
    let data = base.join("data");
    let games = base.join("Games");
    let old = games.join("RJ01000080 かくうのげーむ v1.00");
    new_tree(&old, &[("Game.exe", "old"), ("www/save/file1.rpgsave", "old-save")]);
    new_updates_data(&data, &[&games]);
    let srv = Srv::start(&data, |a| {
        a.no_recycle = true;
        args(a);
    });
    if library {
        srv.job_wait("/api/library/collect", &json!({}));
        srv.api(
            "PUT",
            "/api/library/note",
            Some(&json!({ "key": "RJ01000080", "mark": "playing", "memo": "二章まで" })),
        );
    }
    srv.job_wait("/api/updates/check", &json!({}));
    srv.api(
        "POST",
        "/api/as-results",
        Some(&json!({ "head": head(), "rows": [row("RJ01000080", "v1.10", "v1.00", "新しい版あり")], "done": true })),
    );
    let new = games.join("RJ01000080 かくうのげーむ v1.10");
    Case {
        srv,
        base,
        games,
        old,
        new,
    }
}

fn preview(srv: &Srv, source: &Path, version: &str) -> Res {
    srv.send(
        "POST",
        "/api/updates/new-version/preview",
        Some(&json!({ "code": "RJ01000080", "source": s(source), "version": version })),
    )
}

fn import_body(source: &str, version: &str, old: &str, archive: &str) -> Value {
    json!({ "code": "RJ01000080", "source": source, "version": version, "old": old, "archive": archive })
}

fn err(r: &Res) -> &str {
    r.body["error"].as_str().unwrap_or("")
}

#[test]
#[cfg_attr(not(windows), ignore = "ごみ箱へ送るのは Windows だけ（ほかの OS では消してよいかを聞き返す）")]
fn import_archive_and_recycle_old() {
    let c = start_import("import-a", false, |_| {});
    let srv = &c.srv;
    let zip = new_zip(
        &c.base.join("dl").join("RJ01000080 v1.10.zip"),
        &[("かくうのげーむ/Game.exe", "new"), ("かくうのげーむ/www/img.png", "p")],
    );

    // It: 下見で、新しい名前・古い版のセーブ・ごみ箱が使えるかがわかる
    let p = preview(srv, &zip, "v1.10");
    assert_eq!(p.status, 200, "{}", p.body);
    let p = p.body;
    assert_eq!(p["oldName"], "RJ01000080 かくうのげーむ v1.00");
    assert_eq!(p["newName"], "RJ01000080 かくうのげーむ v1.10");
    assert_eq!(p["sourceIsArchive"], true);
    assert_eq!(p["sourceName"], "RJ01000080 v1.10.zip");
    assert_eq!(p["oldSaves"]["count"], 1);
    assert_eq!(p["oldCanRecycle"], true);

    // It: 下見：読めない版・知らない作品・ないファイルは 400 で理由
    let r = preview(srv, &zip, "あ");
    assert_eq!(r.status, 400);
    assert!(err(&r).contains("読めない"), "{}", r.body);
    let r = srv.send(
        "POST",
        "/api/updates/new-version/preview",
        Some(&json!({ "code": "RJ09999999", "source": s(&zip), "version": "1.1" })),
    );
    assert_eq!(r.status, 400);
    let r = preview(srv, &c.base.join("nai.zip"), "1.1");
    assert!(err(&r).contains("見つかりません"), "{}", r.body);

    // It: 取り込むと、新しい版を置いてセーブを写し、古い版を消す
    let j = srv.job_wait("/api/updates/new-version", &import_body(&s(&zip), "v1.10", "recycle", "keep"));
    assert_eq!(j["state"], "done", "{j}");
    let res = &j["result"];
    assert_eq!(res["newName"], "RJ01000080 かくうのげーむ v1.10");
    assert_eq!(res["oldRemoved"], true);
    assert_eq!(res["savesCopied"], 1);
    assert_eq!(res["savesBackedUp"], 1);
    assert!(!res["saveBackupDir"].as_str().unwrap_or("").is_empty());
    assert_eq!(std::fs::read_to_string(c.new.join("Game.exe")).unwrap(), "new");
    assert_eq!(std::fs::read_to_string(c.new.join("www/save/file1.rpgsave")).unwrap(), "old-save");
    assert!(!c.old.exists());
    assert!(zip.exists());

    // It: 「更新」の行は新しい版の場所で「直した」になる
    let u = srv.get("/api/updates");
    let r = find(&u["rows"], "code", "RJ01000080").unwrap();
    assert_eq!(r["path"], s(&c.new));
    assert_eq!(r["fixed"], true);

    // It: 取り込んだあとは新しい版が「今の版」になり、同じ版ではもう取り込めない
    let r = preview(srv, &zip, "v1.10");
    assert_eq!(r.status, 400);
    assert!(err(&r).contains("古い版と同じ名前"), "{}", r.body);
    let r = preview(srv, &zip, "v1.20");
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["oldName"], "RJ01000080 かくうのげーむ v1.10");
}

#[test]
#[cfg_attr(not(windows), ignore = "ごみ箱へ送るのは Windows だけ（ほかの OS では消してよいかを聞き返す）")]
fn import_moves_library_row() {
    let c = start_import("import-d", true, |_| {});
    let srv = &c.srv;
    let zip = new_zip(
        &c.base.join("dl").join("RJ01000080 v1.10.zip"),
        &[("かくうのげーむ/Game.exe", "new")],
    );

    // It: ライブラリの行は新しい版へ移り、印とメモが付いてきて、セーブを数え直す
    let j = srv.job_wait("/api/updates/new-version", &import_body(&s(&zip), "v1.10", "recycle", "keep"));
    assert_eq!(j["state"], "done", "{j}");
    let lib = srv.get("/api/library");
    assert_eq!(count_where(&lib["items"], |x| x["code"] == "RJ01000080"), 1);
    let it = find(&lib["items"], "code", "RJ01000080").unwrap();
    assert_eq!(it["path"], s(&c.new));
    assert_eq!(it["exists"], true);
    assert_eq!(it["version"], "1.10");
    assert_eq!(it["mark"], "playing");
    assert_eq!(it["memo"], "二章まで");
    assert_eq!(it["saves"]["count"], 1);
}

#[test]
#[cfg_attr(not(windows), ignore = "ごみ箱へ送るのは Windows だけ（ほかの OS では消してよいかを聞き返す）")]
fn import_folder_and_keep_old() {
    let c = start_import("import-b", false, |_| {});
    let srv = &c.srv;
    let folder = c.base.join("dl").join("展開した");
    new_tree(&folder, &[("Game.exe", "new")]);

    // It: 古い版を残して取り込むと、セーブを写すだけで古い版はそのまま
    let j = srv.job_wait("/api/updates/new-version", &import_body(&s(&folder), "1.10", "keep", "keep"));
    assert_eq!(j["state"], "done", "{j}");
    assert_eq!(j["result"]["oldRemoved"], false);
    assert_eq!(j["result"]["oldMode"], "keep");
    assert_eq!(j["result"]["savesCopied"], 1);
    assert!(c.old.exists());
    assert!(!folder.exists());
    assert_eq!(std::fs::read_to_string(c.new.join("www/save/file1.rpgsave")).unwrap(), "old-save");

    // It: ゲームのないアーカイブは failed で理由、古い版はそのまま
    let zip = new_zip(&c.base.join("dl").join("patch.zip"), &[("patch/readme.txt", "x")]);
    // 古い版（残したもの）をもう一度、別の版で取り込もうとする
    srv.job_wait("/api/updates/check", &json!({}));
    let j = srv.job_wait("/api/updates/new-version", &import_body(&s(&zip), "1.20", "recycle", "keep"));
    assert_eq!(j["state"], "failed", "{j}");
    assert!(j["error"].as_str().unwrap().contains("ゲームが見つかりません"), "{j}");
    let left = std::fs::read_dir(&c.games)
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".gpt-import-"))
        .count();
    assert_eq!(left, 0);

    // It: 取り込むものを選ばなければ 400
    let r = srv.send("POST", "/api/updates/new-version", Some(&import_body("", "1.2", "recycle", "keep")));
    assert_eq!(r.status, 400);

    // It: 古い版・アーカイブの扱いの値が違えば 400
    let zip = new_zip(&c.base.join("dl").join("x.zip"), &[("a/Game.exe", "x")]);
    let r = srv.send(
        "POST",
        "/api/updates/new-version",
        Some(&import_body(&s(&zip), "1.3", "delete", "keep")),
    );
    assert_eq!(r.status, 400);
    let r = srv.send(
        "POST",
        "/api/updates/new-version",
        Some(&import_body(&s(&zip), "1.3", "keep", "nuke")),
    );
    assert_eq!(r.status, 400);
}

#[test]
#[cfg_attr(not(windows), ignore = "遊んでいる作り物を powershell と ping で起動する（Windows だけ）")]
fn import_refused_while_playing_old() {
    let c = start_import("import-c", true, |a| {
        a.fake_launch = true;
        a.fake_play_seconds = 5;
        a.play_poll_seconds = 1;
    });
    let srv = &c.srv;
    let zip = new_zip(&c.base.join("dl").join("new.zip"), &[("a/Game.exe", "new")]);

    // It: 遊んでいる間は、下見も取り込みも 400 で理由
    let r = srv.api("POST", "/api/library/launch", Some(&json!({ "path": s(&c.old) })));
    assert_eq!(r["launched"], true);
    let r = preview(srv, &zip, "1.10");
    assert_eq!(r.status, 400);
    assert!(err(&r).contains("遊んでいる途中"), "{}", r.body);
    let r = srv.send(
        "POST",
        "/api/updates/new-version",
        Some(&import_body(&s(&zip), "1.10", "recycle", "keep")),
    );
    assert_eq!(r.status, 400);
    assert!(!c.new.exists());
}
