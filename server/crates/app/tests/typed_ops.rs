// 画面が呼ぶ型のある操作（owned_app::server::run）。dispatch と同じ守り（終わる途中は変える操作を断る・
// 利用者向けの文言・バグは記録に書く・panic）と、HTTP の道順と同じ答えになるか

mod common;
use common::*;
use owned_app::import::{self, NewVersion};
use owned_app::jobs::{JobState, JobView};
use owned_app::library::{self, Launch};
use owned_app::server::{self, ApiError};
use owned_app::settings::{self, SettingsPatch};
use owned_app::tools;
use owned_app::updates;
use owned_app::version_check::{self, Action};
use serde_json::json;

#[test]
fn guards_like_dispatch() {
    let t = temp_dir("typed-guards");
    let srv = Srv::start(&t.join("data"), |_| {});
    let app = &srv.app;

    // It: 答えをそのまま返す
    assert_eq!(server::run(app, "読む", false, |_| Ok(42)), Ok(42));

    // It: 利用者向けの文言は、そのまま返す
    let r: Result<(), String> = server::run(app, "読む", false, |_| Err(ApiError::User("だめです".into())));
    assert_eq!(r, Err("だめです".into()));

    // It: バグは記録に書き、記録の場所を添えて返す
    let r: Result<(), String> = server::run(app, "壊れた操作", false, |_| Err(ApiError::Bug("中身".into())));
    assert_eq!(r, Err("中身（くわしくは owned-web-error.log に書きました）".into()));
    assert!(srv.read_data("owned-web-error.log").contains("壊れた操作\n中身"));

    // It: panic もバグとして返す（画面のスレッドまで落ちない）
    let r: Result<(), String> = server::run(app, "落ちる操作", false, |_| panic!("おかしい"));
    assert!(r.unwrap_err().starts_with("panic: おかしい"));

    // It: 終わる途中は、変える操作を断り、読むだけの操作は受ける
    app.life().running = false;
    assert_eq!(
        server::run(app, "書く", true, |_| Ok(())),
        Err("Ludifolio を終了しています。起動し直してください。".into())
    );
    assert_eq!(server::run(app, "読む", false, |_| Ok(1)), Ok(1));
}

#[test]
fn settings_same_as_http() {
    let t = temp_dir("typed-settings");
    let games = t.join("games");
    mkdirs(&[&games]);
    let srv = Srv::start(&t.join("data"), |_| {});
    let app = &srv.app;

    // It: 変えて保存した答えが、HTTP で読んだ設定と同じ
    let p = SettingsPatch {
        game_dirs: Some(vec![s(&games), s(&games).to_uppercase(), " ".into()]),
        depth: Some(3),
        threshold: Some(0.555),
        ..Default::default()
    };
    let got = server::run(app, "設定を保存する", true, |app| settings::update(app, &p)).unwrap();
    assert_eq!(got.game_dirs, [s(&games)], "空と、大文字小文字だけ違うものは外す");
    assert_eq!((got.depth, got.threshold), (3, 0.56));
    assert_eq!(json!(got), srv.get("/api/settings"));

    // It: 範囲の外・相対パスは、HTTP と同じ文言で断る（保存しない）
    let bad = |p: SettingsPatch| server::run(app, "設定を保存する", true, |app| settings::update(app, &p)).unwrap_err();
    assert_eq!(
        bad(SettingsPatch {
            depth: Some(7),
            ..Default::default()
        }),
        srv.send("PUT", "/api/settings", Some(&json!({ "depth": 7 }))).body["error"]
    );
    assert_eq!(
        bad(SettingsPatch {
            threshold: Some(f64::NAN),
            ..Default::default()
        }),
        "判定の厳しさは 0.3〜0.95 で入れてください"
    );
    assert!(
        bad(SettingsPatch {
            sources: Some(vec!["相対\\Bookmarks".into()]),
            ..Default::default()
        })
        .contains("絶対パス")
    );
    assert_eq!(server::run(app, "設定を読む", false, settings::current).unwrap(), got);

    // It: ブックマークのフォルダ：ファイルがなければ断る
    let missing = s(&t.join("ない"));
    assert_eq!(
        server::run(app, "フォルダを読む", false, |_| settings::bookmark_folders(&missing)),
        Err("そのブックマークのファイルが見つかりません".into())
    );
}

/// 裏の処理が終わるまで、型のある操作で様子を見る
fn wait_job(app: &owned_app::server::App, id: &str) -> JobView {
    for _ in 0..600 {
        let v = server::job_status(app, id).unwrap().expect("処理がある");
        if v.state != JobState::Running {
            return v;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("裏の処理が終わりません");
}

#[test]
fn library_same_as_http() {
    let t = temp_dir("typed-library");
    let data = t.join("data");
    let games = t.join("ゲーム-typed");
    let house = games.join("[RJ01000070] 架空の塔 v1.0");
    let garden = games.join("番号のない畑");
    mkdirs(&[&house, &garden]);
    write(&house.join("Game.exe"), "x");
    write(&garden.join("Game.exe"), "x");
    write(&garden.join("Config.exe"), "x");
    new_updates_data(&data, &[&games]);
    let srv = Srv::start(&data, |a| a.fake_launch = true);
    let app = &srv.app;

    // It: 集め直す処理を始め、終わった様子が HTTP と同じ
    let id = server::run(app, "作品を集める", true, library::start_collect).unwrap();
    let j = wait_job(app, &id);
    assert_eq!(j.state, JobState::Done);
    assert_eq!(j.result["count"], 2);
    assert_eq!(json!(j), srv.get(&format!("/api/jobs/{id}")));

    // It: 一覧が HTTP と同じ
    let v = server::run(app, "ライブラリを読む", false, library::view).unwrap();
    assert_eq!(v.items.len(), 2);
    assert_eq!(v.marks.len(), 4);
    assert_eq!(json!(v), srv.get("/api/library"));

    // It: 印とメモを書き、知らない印・知らない作品は断る
    server::run(app, "印とメモ", true, |app| {
        library::save_note(app, "RJ01000070", "later", "途中")
    })
    .unwrap();
    let h = library::view(app)
        .unwrap()
        .items
        .into_iter()
        .find(|i| i.code == "RJ01000070")
        .unwrap();
    assert_eq!((h.mark.as_str(), h.memo.as_str()), ("later", "途中"));
    assert!(server::run(app, "印とメモ", true, |app| library::save_note(app, "RJ01000070", "nope", "")).is_err());
    assert_eq!(
        server::run(app, "印とメモ", true, |app| library::save_note(app, "RJ09999999", "", "")),
        Err("その作品はライブラリにありません。集め直してください。".into())
    );

    // It: exe が 2 つなら選ばせ、選んだら起動する
    let launch = |exe: &str| server::run(app, "起動する", true, |app| library::launch(app, &s(&garden), exe));
    assert_eq!(launch(""), Ok(Launch::Choose(vec!["Config.exe".into(), "Game.exe".into()])));
    assert_eq!(launch("Game.exe"), Ok(Launch::Started { exe: "Game.exe".into() }));
    assert!(srv.read_data("fake-launch.txt").contains(&s(&garden.join("Game.exe"))));

    // It: ゲームフォルダの外は、開くのを HTTP と同じ文言で断る
    let outside = s(&t.join("外"));
    assert_eq!(
        server::run(app, "フォルダを開く", true, |app| updates::open_folder(app, &outside)).unwrap_err(),
        srv.send("POST", "/api/open-folder", Some(&json!({ "path": outside }))).body["error"]
    );

    // It: ない処理は None・false（HTTP は 404）
    assert_eq!(server::job_status(app, "zzz").unwrap(), None);
    assert!(!server::job_cancel(app, "zzz").unwrap());
    assert!(server::job_cancel(app, &id).unwrap(), "終わった処理には頼んでも何もしない");
}

/// 値の並び（JSON の配列）を TSV の 1 行にする
fn tsv_line(v: &serde_json::Value) -> String {
    let cells: Vec<&str> = v.as_array().unwrap().iter().map(|c| c.as_str().unwrap()).collect();
    cells.join("\t")
}

#[test]
fn updates_same_as_http() {
    let t = temp_dir("typed-updates");
    let data = t.join("data");
    let games = t.join("ゲーム-typed-updates");
    let old = games.join("架空の冒険4 v1.02 [RJ01000090]");
    write(&old.join("Game.exe"), "x");
    let source = t.join("dl").join("架空の冒険4 新しい版");
    write(&source.join("Game.exe"), "new");
    new_updates_data(&data, &[&games]);
    let srv = Srv::start(&data, |_| {});
    let app = &srv.app;

    // It: 持っている作品を集める処理を始め、終わると AS に渡す URL ができる
    let id = server::run(app, "調べる", true, updates::start_check).unwrap();
    let j = wait_job(app, &id);
    assert_eq!(j.state, JobState::Done, "{}", j.error);
    assert_eq!(j.result["ownedCount"], 1);

    // It: TSV を読み込むと、作品の数を返し、一覧が HTTP と同じ
    let tsv = format!(
        "{}\n{}\n",
        tsv_line(&head()),
        tsv_line(&row("RJ01000090", "v1.10", "v1.02", "新しい版あり"))
    );
    assert_eq!(server::run(app, "読み込む", true, |app| updates::import_tsv(app, &tsv)), Ok(1));
    let v = server::run(app, "更新を読む", false, updates::view).unwrap();
    assert_eq!((v.owned_count, v.rows.len(), v.has_results), (1, 1, true));
    assert_eq!(v.rows[0].suggested, "v1.10");
    assert_eq!(json!(v), srv.get("/api/updates"));

    // It: 版の下見が HTTP と同じ。読めない版は同じ文言で断る
    let p = server::run(app, "下見", true, |app| updates::preview_rename(app, "RJ01000090", "v1.10")).unwrap();
    assert_eq!(p.new_name, "架空の冒険4 v1.10 [RJ01000090]");
    let body = json!({ "code": "RJ01000090", "version": "v1.10" });
    assert_eq!(json!(p), srv.api("POST", "/api/updates/preview", Some(&body)));
    assert_eq!(
        server::run(app, "下見", true, |app| updates::preview_rename(app, "RJ01000090", "")).unwrap_err(),
        srv.send(
            "POST",
            "/api/updates/preview",
            Some(&json!({ "code": "RJ01000090", "version": "" }))
        )
        .body["error"]
    );

    // It: 新しい版の取り込みの下見が HTTP と同じ
    let nv = NewVersion {
        code: "RJ01000090".into(),
        source: s(&source),
        version: "v1.10".into(),
    };
    let p = server::run(app, "下見", true, |app| import::preview_new_version(app, &nv)).unwrap();
    assert!(!p.source_is_archive && p.old_saves.is_none());
    let body = json!({ "code": "RJ01000090", "source": s(&source), "version": "v1.10" });
    assert_eq!(json!(p), srv.api("POST", "/api/updates/new-version/preview", Some(&body)));

    // It: 版を直すと、直した行と戻す記録を返し、戻すと 1 つ戻る
    let r = server::run(app, "直す", true, |app| updates::rename_version(app, "RJ01000090", "v1.10")).unwrap();
    assert_eq!(r.new_name, "架空の冒険4 v1.10 [RJ01000090]");
    assert!(r.row.as_ref().is_some_and(|row| row.fixed && row.undo_log == r.log));
    let u = server::run(app, "戻す", true, |app| updates::undo_rename(app, &r.log)).unwrap();
    assert_eq!((u.done, u.skipped.len()), (1, 0));
    assert!(old.exists());
    assert_eq!(
        server::run(app, "戻す", true, |app| updates::undo_rename(app, "ない記録")).unwrap_err(),
        "その記録は戻せません。"
    );

    // It: 退避先の外は開かない
    assert_eq!(
        server::run(app, "開く", true, |app| tools::open_save_backups(app, &s(&t))).unwrap_err(),
        "セーブの退避先の中だけ開けます。"
    );
}

#[test]
fn version_check_same_as_http() {
    let t = temp_dir("typed-version");
    let srv = Srv::start(&t.join("data"), |_| {});
    let app = &srv.app;

    let v = version_check::status(app).unwrap();
    assert!(v.ask);
    let v = version_check::act(app, &Action::Allow).unwrap();
    assert!(!v.ask && v.due);
    // It: GitHub に尋ねた結果（fetch_latest の答え）を書く
    let v = version_check::act(app, &Action::record(Ok(("v99.0.0".into(), "https://example.com/".into())))).unwrap();
    assert_eq!(v.newer.as_deref(), Some("99.0.0"));
    assert_eq!(
        v.newer_url.as_deref(),
        Some(version_check::release_page("99.0.0").as_str()),
        "GitHub の外の URL は使わない"
    );
    assert_eq!(json!(v), srv.get("/api/version-check"));
    let v = version_check::act(app, &Action::record(Err("つながりません".into()))).unwrap();
    assert_eq!(v.last_error.as_deref(), Some("つながりません"));
    // It: 結果のない record は断る
    let none = Action::Record {
        version: Some("版ではない".into()),
        url: None,
        error: None,
    };
    assert_eq!(
        server::run(app, "知らせを書く", true, |app| version_check::act(app, &none)),
        Err("確かめた結果がありません".into())
    );
}
