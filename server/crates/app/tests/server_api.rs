// 設定・更新・照らし合わせの振る舞い（前は tests/owned-web-server.Tests.ps1 の、exe を動かさなくてよい Describe）。
// 画面と同じ型のある操作（settings::…・updates::…・check::…）で呼ぶ。AS の結果は拡張機能と同じく HTTP で送る。
// 起動・終了・起動し直し・本物の HTTP の頭を見るものは、exe を動かす crates/bin/tests/server.rs にある。
// Pester の Describe 1 つを #[test] 1 つにし、It は順に「// It: …」の区切りで書く（前の It の結果を次が使う）。
// 作品名・パスはすべて架空のもの

mod common;
use common::*;
use owned_app::check::{self, CheckRowView, CheckView};
use owned_app::jobs::JobState;
use owned_app::library;
use owned_app::settings::{self, SettingsPatch};
use owned_app::updates;
use serde_json::{Value, json};

/// 照らし合わせの結果の、ある作品の行（Get-Row）
fn check_row<'a>(c: &'a CheckView, code: &str) -> &'a CheckRowView {
    c.rows.iter().find(|r| r.code == code).unwrap()
}

/// AS の結果を送る（拡張機能と同じく HTTP の /api/as-results で）
fn send_as_results(srv: &Srv, code: &str) {
    srv.api(
        "POST",
        "/api/as-results",
        Some(&json!({ "head": head(), "rows": [row(code, "v1.10", "v1.02", "新しい版あり")], "done": true })),
    );
}

fn dirs(list: &[&str]) -> Option<Vec<String>> {
    Some(list.iter().map(|x| x.to_string()).collect())
}

#[test]
fn settings_api() {
    // Describe: 設定
    let data = temp_dir("settings");
    // 前の画面が書いた設定（知らない項目も入っている）
    write(
        &data.join("owned-gui-settings.json"),
        r#"{"Sources":["C:\\架空\\Bookmarks"],"GameDirs":[],"Depth":3,"Threshold":0.6,"BookmarkFolder":"お気に入りバー / DL","ExtensionReady":true,"Extra":1}"#,
    );
    let srv = Srv::start(&data, |_| {});
    let current = || srv.read(settings::current);
    let put = |p: SettingsPatch| srv.write(|app| settings::update(app, &p));
    let refused = |p: SettingsPatch| srv.refused(|app| settings::update(app, &p));

    // It: 今の設定を読める
    let st = current();
    assert_eq!(st.sources, ["C:\\架空\\Bookmarks"]);
    assert_eq!(st.depth, 3);
    assert_eq!(st.bookmark_folder, "お気に入りバー / DL");
    assert!(st.extension_ready);

    // It: 設定を保存して読み戻せる（日本語のパス）
    let r = put(SettingsPatch {
        game_dirs: dirs(&["C:\\架空\\ゲーム", "D:\\架空\\未プレイ"]),
        ..Default::default()
    });
    assert_eq!(r.game_dirs.len(), 2);
    assert_eq!(current().game_dirs[0], "C:\\架空\\ゲーム");

    // It: 知らない項目と ExtensionReady はファイルに残る
    let o: Value = serde_json::from_str(srv.read_data("owned-gui-settings.json").trim_start_matches('\u{feff}')).unwrap();
    assert_eq!(o["Extra"], 1);
    assert_eq!(o["ExtensionReady"], true);
    assert_eq!(o["Depth"], 3);

    // It: 範囲外の判定の厳しさ・見る深さは断る
    refused(SettingsPatch {
        threshold: Some(2.0),
        ..Default::default()
    });
    refused(SettingsPatch {
        depth: Some(0),
        ..Default::default()
    });
    assert_eq!(current().threshold, 0.6);

    // It: 空の行と重複は外す
    let r = put(SettingsPatch {
        game_dirs: dirs(&["C:\\架空\\ゲーム", "", "C:\\架空\\ゲーム"]),
        ..Default::default()
    });
    assert_eq!(r.game_dirs.len(), 1);

    // It: フォルダ・ファイルは絶対パスだけ（相対パスは、読む場所が起動したフォルダでずれるので断る）
    refused(SettingsPatch {
        game_dirs: dirs(&["架空\\ゲーム"]),
        ..Default::default()
    });
    refused(SettingsPatch {
        sources: dirs(&[".\\Bookmarks"]),
        ..Default::default()
    });
    assert_eq!(current().game_dirs[0], "C:\\架空\\ゲーム");

    // It: ブックマークのフォルダの一覧
    let bm = data.join("Bookmarks");
    write(
        &bm,
        r#"{"roots":{"bookmark_bar":{"name":"ブックマーク バー","type":"folder","children":[{"name":"架空の棚","type":"folder","children":[]}]}}}"#,
    );
    let r = srv.read(|_| settings::bookmark_folders(&s(&bm)));
    assert!(r.iter().any(|x| x == "ブックマーク バー / 架空の棚"), "{r:?}");

    // It: ないブックマークのファイルは断る
    srv.refused(|_| settings::bookmark_folders("C:\\架空\\ない"));
}

#[test]
fn updates_rename_fixes_library_catalog() {
    // Describe: 更新：ライブラリの目録も直す
    let t = temp_dir("updates-lib");
    let data = t.join("updates-lib");
    let games = t.join("ゲーム-updates-lib");
    // ライブラリは exe のあるものを作品にする
    write(&games.join("架空の冒険2 v1.02 [RJ01000001]").join("Game.exe"), "x");
    new_updates_data(&data, &[&games]);
    let srv = Srv::start(&data, |_| {});

    // It: 版を直すと、ライブラリの目録の名前と版も変わり、戻すと戻る
    srv.job(updates::start_check);
    send_as_results(&srv, "RJ01000001");
    srv.job(library::start_collect);
    let r = srv.write(|app| updates::rename_version(app, "RJ01000001", "v1.10"));
    let lib = srv.read(library::view).items;
    let u = srv.write(|app| updates::undo_rename(app, &r.log));
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].name, "架空の冒険2 v1.10 [RJ01000001]");
    assert_eq!(lib[0].version, "1.10");
    assert_eq!(u.done, 1);
    assert_eq!(srv.read(library::view).items[0].name, "架空の冒険2 v1.02 [RJ01000001]");
}

#[test]
fn updates_check_fails_when_no_game_dir() {
    // Describe: 更新：ゲームフォルダが全部見つからない
    let t = temp_dir("nodrive");
    let data = t.join("nodrive");
    new_updates_data(&data, &[&t.join("ない1"), &t.join("ない2")]);
    let srv = Srv::start(&data, |_| {});

    // It: check は failed で理由
    let (_, j) = srv.job_view(updates::start_check);
    assert_eq!(j.state, JobState::Failed, "{j:?}");
    assert!(!j.error.is_empty());
}

#[test]
fn check_api() {
    // Describe: 照らし合わせ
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
    let view = || srv.read(check::view);
    let run = |reuse: bool| srv.job(|app| check::start_run(app, reuse));
    let links = || srv.read_data("owned-links.json");

    // It: まだ照らし合わせていなければ ran が false
    assert!(!view().ran);

    // It: 照らし合わせると、持っている・たぶん・持っていないに分かれる
    assert_eq!(run(false).wish_count, 4);
    let c = view();
    assert!(c.ran);
    assert_eq!(check_row(&c, "RJ01000001").status, "owned");
    assert_eq!(check_row(&c, "RJ01000006").status, "owned");
    assert_eq!(check_row(&c, "RJ01000007").status, "maybe");
    assert_eq!(check_row(&c, "RJ01000009").status, "notowned");
    assert!(check_row(&c, "RJ01000001").default_delete);
    assert!(!check_row(&c, "RJ01000007").default_delete);
    assert_eq!(check_row(&c, "RJ01000007").match_path, s(&games.join("夜明けの物語")));
    assert!(c.can_delete);

    // It: 処理が終わった直後に聞いても、後始末の済んだ結果だけが done で返る（間を空けずに何度も聞く）
    // 処理は別のスレッドで動くので、「終わったか」を見たあとに終わると、後始末の前の結果が done で返ることがあった
    for _ in 0..8 {
        let id = srv.write(|app| check::start_run(app, true));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let status = || srv.read(|app| owned_app::server::job_status(app, &id)).unwrap();
        let mut j = status();
        while j.state == JobState::Running && std::time::Instant::now() < until {
            j = status();
        }
        assert_eq!(j.state, JobState::Done, "{j:?}");
        // 後始末の結果には candCount がある（後始末の前の結果は Cands・Results）
        assert!(j.result.get("candCount").is_some(), "{j:?}");
        assert!(id.result(&j).is_ok(), "{j:?}");
        assert!(view().ran);
    }

    // It: 前回の候補でも同じ結果
    run(true);
    assert_eq!(check_row(&view(), "RJ01000007").status, "maybe");

    // It: 「この候補で合っている」と覚えると、持っている（確かめた）になる
    let c = srv.write(|app| check::link(app, "RJ01000007", true));
    assert_eq!(check_row(&c, "RJ01000007").status, "owned");
    assert!(check_row(&c, "RJ01000007").confirmed);
    let l: Value = serde_json::from_str(links().trim_start_matches('\u{feff}')).unwrap();
    assert_eq!(l["same"]["RJ01000007"], s(&games.join("夜明けの物語")));
    // その作品の行だけ比べ直した結果は、全部を比べ直したのと同じ（行の順も同じ）
    run(true);
    assert_eq!(c.rows, view().rows);

    // It: 「別の作品」と覚えると、その候補を使わない
    let c = srv.write(|app| check::link(app, "RJ01000007", false));
    assert_eq!(check_row(&c, "RJ01000007").status, "notowned");

    // It: 覚えたときはその作品の行だけ比べ直すが、全部を比べ直したのと同じ結果になる（行の順も同じ）
    let part = view();
    run(true);
    assert_eq!(part.rows, view().rows);

    // It: 気になるリストに作品がなければ、理由つきで失敗
    let folder = |f: &str| {
        let p = SettingsPatch {
            bookmark_folder: Some(f.to_string()),
            ..Default::default()
        };
        srv.write(|app| settings::update(app, &p));
    };
    folder("その他のブックマーク");
    let (_, j) = srv.job_view(|app| check::start_run(app, false));
    assert_eq!(j.state, JobState::Failed, "{j:?}");
    assert!(j.error.contains("その他のブックマーク"), "{j:?}");
    folder("ブックマーク バー / 架空の棚");
}

#[test]
fn check_follows_updates_screen() {
    // Describe: 照らし合わせ：更新の画面と合わせる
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
    srv.job(|app| check::start_run(app, false));

    // It: 更新の画面で版を直したら、前回の候補を捨てて新しい名前で照らし合わせる
    srv.job(updates::start_check);
    send_as_results(&srv, "RJ01000001");
    srv.write(|app| updates::rename_version(app, "RJ01000001", "v1.10"));
    srv.job(|app| check::start_run(app, true));
    let c = srv.read(check::view);
    assert_eq!(
        check_row(&c, "RJ01000001").match_path,
        s(&games.join("架空の冒険2 v1.10 [RJ01000001]"))
    );

    // It: AS の結果があれば、その作品の欄に出る
    assert_eq!(check_row(&c, "RJ01000001").as_cell.as_ref().unwrap().version, "v1.10");
}
