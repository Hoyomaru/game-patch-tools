// 画面が呼ぶ型のある操作（owned_app::server::run）。dispatch と同じ守り（終わる途中は変える操作を断る・
// 利用者向けの文言・バグは記録に書く・panic）と、HTTP の道順と同じ答えになるか

mod common;
use common::*;
use owned_app::bookmark_tools::{self, BulkAdd, Restored};
use owned_app::check::{self, WriteResult};
use owned_app::import::{self, ImportChoice, NewVersion};
use owned_app::jobs::{JobState, JobView};
use owned_app::library::{self, Launch};
use owned_app::server::{self, ApiError};
use owned_app::settings::{self, SettingsPatch};
use owned_app::tools::{self, DedupeDelete};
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
    assert_eq!(id.result(&j).unwrap().count, 2);
    // 結果の型を JSON にしたものが、HTTP の答え（拡張機能・-TestApi が読む形）と同じ
    assert_eq!(json!(j), srv.get(&format!("/api/jobs/{id}")));
    assert_eq!(j.result["count"], 2);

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
    let h = id.result(&j).unwrap();
    assert_eq!((h.owned_count, h.with_version), (1, 1));
    assert!(h.url.contains("apf-owned=RJ01000090"), "{}", h.url);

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

    // It: 新しい版を取り込む処理を始め、結果を型で読める（古い版は残す）
    let choice = ImportChoice {
        recycle_old: false,
        recycle_archive: false,
        hard: false,
    };
    let id = server::run(app, "取り込む", true, |app| import::start_new_version(app, &nv, choice)).unwrap();
    let j = wait_job(app, &id);
    let r = id.result(&j).unwrap_or_else(|e| panic!("{e} {}", j.error));
    assert_eq!((r.old_mode.as_str(), r.old_removed), ("keep", false));
    assert!(std::path::Path::new(&r.new_path).exists() && old.exists(), "{r:?}");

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

#[test]
fn check_and_bookmarks_same_as_http() {
    let t = temp_dir("typed-check");
    let data = t.join("data");
    let games = t.join("ゲーム-typed-check");
    mkdirs(&[
        &games.join("架空の冒険2 v1.02 [RJ01000001]"),
        &games.join("架空の旅路"),
        &games.join("夜明けの物語"),
    ]);
    let bm = t.join("plain").join("Bookmarks");
    new_test_bookmarks(&bm, false);
    new_check_data(&data, &bm, &[&games], false);
    write_fake_dlsite(&data, &json!({ "search": {}, "titles": {} }));
    let srv = Srv::start(&data, |a| {
        a.skip_browser_check = true;
        a.fake_dlsite = true;
    });
    let app = &srv.app;

    // It: 照らし合わせる処理を始め、終わると一覧が HTTP と同じ
    let before = server::run(app, "読む", false, check::view).unwrap();
    assert!(!before.ran && before.rows.is_empty());
    let id = server::run(app, "照らし合わせる", true, |app| check::start_run(app, false)).unwrap();
    let j = wait_job(app, &id);
    assert_eq!(j.state, JobState::Done);
    let c = id.result(&j).unwrap();
    let v = server::run(app, "読む", false, check::view).unwrap();
    assert_eq!((c.wish_count, c.cand_count), (v.wish_count, v.cand_count));
    assert!(v.ran && v.can_delete && !v.rows.is_empty());
    assert_eq!(json!(v), srv.get("/api/check"));

    // It: 候補を覚えると、覚えたあとの一覧を返す（HTTP と同じ）。知らない作品は同じ文言で断る
    let maybe = v.rows.iter().find(|r| r.status == "maybe").expect("たぶんの作品").code.clone();
    let v = server::run(app, "覚える", true, |app| check::link(app, &maybe, true)).unwrap();
    assert_eq!(v.rows.iter().find(|r| r.code == maybe).unwrap().status, "owned");
    assert_eq!(json!(v), srv.get("/api/check"));
    assert_eq!(
        server::run(app, "覚える", true, |app| check::link(app, "RJ09999999", true)).unwrap_err(),
        srv.send("POST", "/api/check/link", Some(&json!({ "code": "RJ09999999", "same": true })))
            .body["error"]
    );

    // It: 消すと、直接書き換えた結果を返す（消した数は removed）。何も選ばなければ断る
    let r = server::run(app, "消す", true, |app| {
        check::delete(app, &["rj01000001".into(), "RJ01000001".into()])
    })
    .unwrap();
    match &r[..] {
        [
            WriteResult::Done {
                removed: Some(1),
                count: None,
                backup,
                ..
            },
        ] => assert!(!backup.is_empty()),
        other => panic!("{other:?}"),
    }
    assert_eq!(json!(r[0])["kind"], "done");
    assert_eq!(
        server::run(app, "消す", true, |app| check::delete(app, &[" ".into()])).unwrap_err(),
        "消す作品にチェックを入れてください。"
    );

    // It: AS の結果を読み込み、見つかった作品をまとめる下見と実行が HTTP の形と同じ
    let line = |v: &serde_json::Value| tsv_line(v);
    let tsv = format!("{}\r\n{}", line(&head()), line(&row("RJ01000009", "v1.0", "", "")));
    assert_eq!(
        server::run(app, "読み込む", true, |app| updates::import_check_tsv(app, &tsv)),
        Ok(1)
    );
    let p = server::run(app, "下見", true, |app| {
        bookmark_tools::as_move_preview(app, "ASで見つかった", "")
    })
    .unwrap();
    assert_eq!((p.moved, p.created, p.skipped_mark), (1, true, 0));
    let pj = json!(p);
    assert!(pj["planId"].is_string() && pj["skippedMark"] == 0);
    let r = server::run(app, "まとめる", true, |app| bookmark_tools::as_move_apply(app, &p.plan_id)).unwrap();
    assert!(
        matches!(
            &r[..],
            [WriteResult::Done {
                count: Some(1),
                removed: None,
                ..
            }]
        ),
        "{r:?}"
    );
    assert_eq!(
        server::run(app, "まとめる", true, |app| bookmark_tools::as_move_apply(app, &p.plan_id)).unwrap_err(),
        "その下見はもうありません。もう一度、下見からやり直してください。",
        "済んだ下見は捨てる"
    );

    // It: まとめて追加の下見（裏の処理）と実行
    let b = BulkAdd {
        text: "https://www.dlsite.com/maniax/work/=/product_id/RJ01000040.html".into(),
        ..Default::default()
    };
    let id = server::run(app, "下見", true, |app| bookmark_tools::start_bulk_preview(app, &b)).unwrap();
    let j = wait_job(app, &id);
    let p = id.result(&j).unwrap_or_else(|e| panic!("{e} {}", j.error));
    assert_eq!(p.added, 1);
    let plan = p.plan_id;
    let r = server::run(app, "足す", true, |app| bookmark_tools::bulk_apply(app, &plan)).unwrap();
    assert!(matches!(&r[..], [WriteResult::Done { count: Some(1), .. }]), "{r:?}");

    // It: バックアップの一覧が HTTP と同じ。いちばん古いもので戻すと、戻す前の分を返す
    let list = server::run(app, "読む", false, bookmark_tools::backups).unwrap();
    assert!(list.items.len() >= 3, "{list:?}");
    assert_eq!(json!(list), srv.get("/api/backups"));
    let oldest = list.items.last().unwrap().name.clone();
    let id = server::run(app, "戻す", true, |app| bookmark_tools::restore(app, &oldest, "")).unwrap();
    let j = wait_job(app, &id);
    match id.result(&j).unwrap_or_else(|e| panic!("{e} {}", j.error)) {
        Restored::Done { before, .. } => assert!(before.contains("before-restore-")),
        other => panic!("{other:?}"),
    }
    assert!(std::fs::read_to_string(&bm).unwrap().contains("RJ01000001"));
    assert_eq!(
        server::run(app, "戻す", true, |app| bookmark_tools::restore(app, "ない.json", "")).unwrap_err(),
        "そのバックアップは見つかりません。"
    );
}

#[test]
fn rename_same_as_http() {
    let t = temp_dir("typed-rename");
    let data = t.join("data");
    let games = t.join("ゲーム-typed-rename");
    let a = games.join("番号のない作品A");
    write(&a.join("Game.exe"), "x");
    write(&a.join("readme.txt"), "作品番号 RJ01000020 です");
    write(&games.join("名前だけの作品B").join("Game.exe"), "x");
    new_updates_data(&data, &[&games]);
    write_fake_dlsite(
        &data,
        &json!({
            "search": { "名前だけの作品B": [{ "code": "RJ01000021", "title": "名前だけの作品B" }] },
            "titles": { "RJ01000020": "架空の作品A", "RJ01000021": "架空の作品B" }
        }),
    );
    let srv = Srv::start(&data, |x| x.fake_dlsite = true);
    let app = &srv.app;
    let row_of = |v: &tools::RenameView, name: &str| v.rows.iter().find(|r| r.old_name == name).cloned().unwrap();

    // It: 集める・検索する・作品名を取る処理を始め、一覧が HTTP と同じ
    let id = server::run(app, "集める", true, tools::start_rename_collect).unwrap();
    assert_eq!(id.result(&wait_job(app, &id)).unwrap().search_terms, 1);
    let (id, terms) = server::run(app, "検索する", true, tools::start_rename_search).unwrap();
    assert_eq!(terms, 1);
    let r = id.result(&wait_job(app, &id)).unwrap();
    assert_eq!((r.searched, r.gave_up), (1, false));
    let id = server::run(app, "作品名を取る", true, |app| tools::start_rename_titles(app, "")).unwrap();
    assert_eq!(id.result(&wait_job(app, &id)).unwrap().failed, 0);
    let v = tools::rename_view(app);
    assert_eq!(row_of(&v, "番号のない作品A").state, "ok");
    assert_eq!(row_of(&v, "番号のない作品A").state_text, Some("変えられる"));
    assert_eq!(json!(v), srv.get("/api/rename"));

    // It: 番号を入れると、作品名をまだ取っていないことを返し、その番号だけ取ると変えられるになる。古い世代・ない行は断る
    let b = row_of(&v, "名前だけの作品B");
    let r = server::run(app, "番号", true, |app| {
        tools::set_rename_code(app, b.id, &v.generation, "RJ01000021")
    })
    .unwrap();
    assert_eq!(
        (r.code.as_str(), r.fetch_title, r.need_title, r.store.as_str()),
        ("RJ01000021", true, false, "")
    );
    assert_eq!(row_of(&r.list, "名前だけの作品B").state, "notitle");
    let id = server::run(app, "作品名を取る", true, |app| tools::start_rename_titles(app, &r.code)).unwrap();
    assert_eq!(id.result(&wait_job(app, &id)).unwrap().fetched, 1);
    assert_eq!(row_of(&tools::rename_view(app), "名前だけの作品B").state, "ok");
    assert!(
        server::run(app, "番号", true, |app| tools::set_rename_code(app, b.id, "古い", "RJ01000021"))
            .unwrap_err()
            .starts_with("一覧が古くなっています")
    );
    assert_eq!(
        server::run(app, "番号", true, |app| tools::set_rename_code(
            app,
            99,
            &v.generation,
            "RJ01000021"
        ))
        .unwrap_err(),
        "その行はもうありません。「対象を集める」からやり直してください。"
    );
    let path = format!("/api/rename/{}/code", 99);
    assert_eq!(
        srv.send("POST", &path, Some(&json!({ "text": "RJ01000021", "gen": v.generation })))
            .body["error"],
        "その行はもうありません。「対象を集める」からやり直してください。"
    );

    // It: 名前を変えると記録を返し、記録で戻せる（HTTP と同じ形）
    let v = tools::rename_view(app);
    let ids: Vec<i32> = v.rows.iter().filter(|r| r.state == "ok").map(|r| r.id as i32).collect();
    let r = server::run(app, "変える", true, |app| tools::apply_rename(app, &v.generation, &ids)).unwrap();
    assert_eq!((r.done, r.failed.len()), (2, 0));
    assert!(!a.exists());
    assert_eq!(json!(r)["failed"], json!([]));
    let u = server::run(app, "戻す", true, |app| tools::undo_rename(app, &r.log)).unwrap();
    assert_eq!(u.done, 2);
    assert!(a.exists());
    assert_eq!(tools::rename_view(app).logs.len(), 1);
}

#[test]
fn dedupe_same_as_http() {
    let t = temp_dir("typed-dedupe");
    let data = t.join("data");
    let games = t.join("ゲーム-typed-dedupe");
    let (old, new) = (
        games.join("架空の冒険2 v1.02 [RJ01000030]"),
        games.join("架空の冒険2 v1.10 [RJ01000030]"),
    );
    write(&old.join("Game.exe"), "x");
    write(&new.join("Game.exe"), "x");
    write(&games.join("別の作品 [RJ01000031]").join("Game.exe"), "x");
    new_updates_data(&data, &[&games]);
    let srv = Srv::start(&data, |x| x.no_recycle = true);
    let app = &srv.app;

    // It: 探す処理を始め、一覧が HTTP と同じ（code で絞っても同じ）
    let id = server::run(app, "探す", true, tools::start_dedupe_collect).unwrap();
    assert_eq!(id.result(&wait_job(app, &id)).unwrap().groups, 1);
    let v = tools::dedupe_view(app, "");
    assert_eq!(v.groups.len(), 1);
    assert_eq!(json!(v), srv.get("/api/dedupe"));
    assert_eq!(
        json!(tools::dedupe_view(app, " rj01000030 ")),
        srv.get("/api/dedupe?code=RJ01000030")
    );
    assert!(tools::dedupe_view(app, "RJ01000031").groups.is_empty());

    // It: 組の全部は断り、古い方を消すと消える
    let g = &v.groups[0];
    let all = DedupeDelete {
        generation: v.generation.clone(),
        deletes: g.items.iter().map(|i| i.id.clone()).collect(),
        hard: true,
        saves_backup_only: false,
    };
    assert!(
        server::run(app, "消す", true, |app| tools::start_dedupe_delete(app, &all))
            .unwrap_err()
            .contains("1 つは残します")
    );
    let oid = g.items.iter().find(|i| i.path == s(&old)).unwrap().id.clone();
    let one = DedupeDelete { deletes: vec![oid], ..all };
    let id = server::run(app, "消す", true, |app| tools::start_dedupe_delete(app, &one)).unwrap();
    let j = wait_job(app, &id);
    let d = id.result(&j).unwrap_or_else(|e| panic!("{e} {}", j.error));
    assert_eq!((d.done, d.failed.len()), (1, 0));
    assert!(!old.exists() && new.exists());
    assert!(tools::dedupe_view(app, "").groups.is_empty());
    assert!(
        server::run(app, "消す", true, |app| tools::start_dedupe_delete(app, &one))
            .unwrap_err()
            .starts_with("一覧が古くなっています"),
        "消したあとは世代が変わる"
    );
}

#[test]
fn ping_typed() {
    let t = temp_dir("typed-ping");
    let srv = Srv::start(&t.join("data"), |_| {});
    let app = &srv.app;
    // It: 生きている間は答え、終わる途中は None（HTTP は 503）
    let p = server::ping(app).expect("生きている");
    assert_eq!(json!(p)["shown"], srv.get("/api/ping")["shown"]);
    app.life().running = false;
    assert_eq!(server::ping(app), None);
    assert_eq!(srv.send("GET", "/api/ping", None).status, 503);
}
