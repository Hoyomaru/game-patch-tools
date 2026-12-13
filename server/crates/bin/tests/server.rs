// exe としてのサーバーの動き（前は tests/owned-web-server.Tests.ps1 の、プロセスを見る Describe）。
// 起動・二重起動・終了・合図が途絶えたら終わる・port がふさがっている・起動し直し・本物の HTTP の頭（CSP・Host）を見る。
// HTTP の振る舞いだけのもの（設定・照らし合わせなど）は crates/app/tests/server_api.rs にある。
// ふだんの exe は HTTP で 3 本の道順しか受けないので、Server::start は -TestApi を付けて全部受けさせる（start_plain は付けない）。
// Pester の Describe 1 つを #[test] 1 つにし、It は順に「// It: …」の区切りで書く（前の It の結果を次が使う）。
// テストは同じプロセスの中で同時に動くので、port はテストごとに別にする（18820〜18829）。
// 作品名・パスはすべて架空のもの

mod common;
use common::*;
use serde_json::json;

#[test]
fn server_basics() {
    // Describe: サーバー
    let data = temp_dir("srv").join("data");
    let mut srv = Server::start(&data, 18820, 30, &[]);
    let me = "127.0.0.1:18820";

    // It: 合言葉つきの ping は 200
    assert_eq!(srv.api("GET", "/api/ping", None)["ok"], true);

    // It: 合言葉なしの API は 403
    let no_token = |srv: &Server, method: &str, path: &str| {
        let origin = format!("http://{me}");
        let o = Opt {
            token: None,
            origin: Some(&origin),
            host: None,
        };
        srv.send_with(method, path, None, o)
    };
    assert_eq!(no_token(&srv, "GET", "/api/ping").status, 403);

    // It: 古い合言葉の API は 403
    let old = "0".repeat(64);
    let o = Opt {
        token: Some(&old),
        origin: Some("https://www.anime-sharing.com"),
        host: None,
    };
    let r = srv.send_with("POST", "/api/as-results", Some(&json!({ "head": [], "rows": [] })), o);
    assert_eq!(r.status, 403);

    // It: Host が localhost の要求は 403
    let localhost = |srv: &Server| {
        let o = Opt {
            token: None,
            origin: None,
            host: Some("localhost:18820"),
        };
        srv.send_with("GET", "/", None, o)
    };
    assert_eq!(localhost(&srv).status, 403);

    // It: localhost で画面を開くと、JSON でなく開き直す場所を文で返す
    let r = localhost(&srv);
    let text = r.body.as_str().expect("文で返す");
    assert!(text.contains("http://127.0.0.1:18820/ で開いてください"), "{text}");

    // It: API の 403 は理由を JSON で返す（画面が文言を分ける）
    assert_eq!(no_token(&srv, "GET", "/api/ping").body["error"], "合言葉が違います");

    // It: 画面の index.html を返す
    let bare = Opt {
        token: None,
        origin: None,
        host: None,
    };
    assert!(srv.send_with("GET", "/", None, bare).body.as_str().unwrap().contains("<html"));

    // It: 知らない API は 404
    assert_eq!(srv.send("GET", "/api/nope", None).status, 404);

    // It: 知らない job は 404
    assert_eq!(srv.send("GET", "/api/jobs/zzz", None).status, 404);

    // It: 動いている処理がなければ /api/jobs/current は job が null（/api/jobs/{id} に取られない）
    let r = srv.send("GET", "/api/jobs/current", None);
    assert_eq!(r.status, 200);
    assert!(r.body.as_object().unwrap().contains_key("job"));
    assert!(r.body["job"].is_null());

    // It: 2 つ目を起動しても待ち受けず、すぐ終わる
    let mut p2 = spawn(&args(&["-DataDir", &s(&data), "-Port", "18821", "-NoBrowser"]));
    assert!(wait_exit(&mut p2, 20));
    assert_eq!(read_json(&data.join("owned-web.lock"))["pid"], srv.process.id());
    assert_eq!(srv.api("GET", "/api/ping", None)["shown"], 0);

    // It: 窓を開く 2 つ目（-NoBrowser なし）は、動いているほうに窓を前に出すよう頼んで（POST /api/show）、すぐ終わる
    let mut p3 = spawn(&args(&["-DataDir", &s(&data), "-Port", "18821"]));
    assert!(wait_exit(&mut p3, 20));
    assert_eq!(p3.wait().unwrap().code(), Some(0));
    assert_eq!(srv.api("GET", "/api/ping", None)["shown"], 1);

    // It: quit で終わり、lock が消える
    assert_eq!(srv.api("POST", "/api/quit", None)["ok"], true);
    assert!(wait_exit(&mut srv.process, 15));
    assert!(!data.join("owned-web.lock").exists());
}

#[test]
fn http_only_three_paths() {
    // Describe: サーバー：ふだん（-TestApi なし）の HTTP で受けるのは、拡張機能と 2 つ目の起動が使う道順だけ
    let data = temp_dir("plain");
    let mut srv = Server::start_plain(&data, 18829, 30, &[]);

    // It: ping・show は受ける
    assert_eq!(srv.api("GET", "/api/ping", None)["ok"], true);
    assert_eq!(srv.api("POST", "/api/show", None)["ok"], true);
    assert_eq!(srv.api("GET", "/api/ping", None)["shown"], 1);

    // It: AS Patch Finder の結果（anime-sharing.com のページから、合言葉つき）は受ける
    let o = Opt {
        token: Some(&srv.token),
        origin: Some("https://www.anime-sharing.com"),
        host: None,
    };
    let r = srv.send_with("POST", "/api/as-results", Some(&json!({ "head": [], "rows": [] })), o);
    assert!(r.status != 404 && r.status != 403, "{} {}", r.status, r.body);

    // It: ほかの道順と画面のファイルは 404（合言葉があっても）
    for (m, p) in [
        ("GET", "/api/settings"),
        ("POST", "/api/quit"),
        ("GET", "/api/jobs/current"),
        ("GET", "/api/as-results"),
        ("GET", "/"),
        ("GET", "/index.html"),
    ] {
        let r = srv.send(m, p, None);
        assert_eq!(r.status, 404, "{m} {p}");
        assert_eq!(r.body["error"], "その操作はありません", "{m} {p}");
    }

    // It: 受ける道順も、合言葉は今までどおり要る
    let no_token = Opt {
        token: None,
        origin: None,
        host: None,
    };
    assert_eq!(srv.send_with("GET", "/api/ping", None, no_token).status, 403);
    kill(&mut srv.process);
}

#[test]
fn twin_start_only_one_runs() {
    // Describe: サーバー：同時に 2 つ起動しても 1 つだけ動く
    // It: 同じ置き場で同時に起動すると、1 つは待ち受けずに終わり、lock は残ったほうを指す
    let data = temp_dir("twin");
    let start = |port: &str| spawn(&args(&["-DataDir", &s(&data), "-Port", port, "-NoBrowser", "-IdleSeconds", "30"]));
    // lock を書く前に両方が「動いているものはない」と判断すると、2 つとも待ち受けていた
    let mut a = start("18822");
    let mut b = start("18823");
    wait_until(40, || has_exited(&mut a) || has_exited(&mut b));
    std::thread::sleep(std::time::Duration::from_secs(2));
    let (a_alive, b_alive) = (!has_exited(&mut a), !has_exited(&mut b));
    let alive_pid = if a_alive { a.id() } else { b.id() };
    let lock = read_json(&data.join("owned-web.lock"));
    kill(&mut a);
    kill(&mut b);
    assert_eq!(usize::from(a_alive) + usize::from(b_alive), 1);
    assert_eq!(lock["pid"], alive_pid);
}

#[test]
fn broken_settings_do_not_stop() {
    // Describe: サーバー：設定ファイルが壊れていても止まらない
    // It: 写しを残して初回の形で答え、ping が写しを知らせる。画面から保存し直せる
    let data = temp_dir("broken-settings");
    write(&data.join("owned-gui-settings.json"), "{ 壊れた");
    let srv = Server::start(&data, 18824, 30, &[]);
    let st = srv.send("GET", "/api/settings", None);
    assert_eq!(st.status, 200);
    assert_eq!(st.body["depth"], 2);
    let p = srv.api("GET", "/api/ping", None);
    assert_eq!(p["broken"].as_array().unwrap().len(), 1);
    assert_eq!(p["broken"][0]["file"], "owned-gui-settings.json");
    let copy = regex::Regex::new(r"^owned-gui-settings\.broken-\d{8}-\d{6}-\d{3}\.json$").unwrap();
    assert!(copy.is_match(p["broken"][0]["copy"].as_str().unwrap()), "{p}");
    assert_eq!(srv.api("PUT", "/api/settings", Some(&json!({ "depth": 3 })))["depth"], 3);
    assert_eq!(read_json(&data.join("owned-gui-settings.json"))["Depth"], 3);
}

#[test]
fn idle_ends_server() {
    // Describe: サーバー：合図が途絶えたら終わる
    // It: IdleSeconds のあいだ合図がなければ終わる（最初の合図のあと）
    let mut srv = Server::start(&temp_dir("idle"), 18825, 3, &[]);
    srv.api("GET", "/api/ping", None);
    assert!(wait_exit(&mut srv.process, 15));
}

#[test]
fn updates_api_across_restart() {
    // Describe: 更新の API（終了するときに書く・起動し直したあとも見るので、exe を動かす）
    let t = temp_dir("updates");
    let data = t.join("updates");
    let games = t.join("ゲーム");
    std::fs::create_dir_all(games.join("架空の冒険2 v1.02 [RJ01000001]")).unwrap();
    let missing = t.join("つながっていないドライブ");
    new_updates_data(&data, &[&games, &missing]);
    let mut srv = Server::start(&data, 18826, 30, &[]);
    let as_results = |srv: &Server, ver: &str, done: bool| {
        srv.api(
            "POST",
            "/api/as-results",
            Some(&json!({ "head": head(), "rows": [row("RJ01000001", ver, "v1.02", "新しい版あり")], "done": done })),
        )
    };
    let updates = |srv: &Server| srv.api("GET", "/api/updates", None);

    // It: 結果がまだないときは hasResults が false で行なし
    let u = updates(&srv);
    assert_eq!(u["hasResults"], false);
    assert_eq!(u["rows"].as_array().map_or(0, Vec::len), 0);
    assert_eq!(srv.api("GET", "/api/nav", None)["updates"], 0);

    // It: check で持っている作品を集め、apf-return つきの URL を返す
    let j = srv.job_wait("/api/updates/check", &json!({}));
    assert_eq!(j["state"], "done", "{j}");
    let url = regex::Regex::new(&format!(
        r"^https://www\.anime-sharing\.com/search/#apf-owned=RJ01000001~v?1\.02&apf-return=18826\.{}(&gpt-ext=\d+(\.\d+)*)?$",
        srv.token
    ))
    .unwrap();
    assert!(url.is_match(j["result"]["url"].as_str().unwrap()), "{j}");
    assert_eq!(j["result"]["ownedCount"], 1);

    // It: 見つからないゲームフォルダがあっても続け、missingDirs に出す
    let u = updates(&srv);
    assert!(u["missingDirs"].as_array().unwrap().iter().any(|x| *x == s(&missing)), "{u}");
    assert_eq!(u["ownedCount"], 1);

    // It: AS の結果を受けると更新の行ができる（Origin が AS でも合言葉があれば受ける）
    let o = Opt {
        token: Some(&srv.token),
        origin: Some("https://www.anime-sharing.com"),
        host: None,
    };
    let body = json!({ "head": head(), "rows": [row("RJ01000001", "v1.10", "v1.02", "新しい版あり")], "done": true });
    assert_eq!(srv.send_with("POST", "/api/as-results", Some(&body), o).status, 200);
    let u = updates(&srv);
    assert_eq!(u["hasResults"], true);
    assert_eq!(u["rows"].as_array().unwrap().len(), 1);
    assert_eq!(u["rows"][0]["suggested"], "v1.10");
    assert_eq!(u["rows"][0]["code"], "RJ01000001");

    // It: メニューの数：新しい版があって、まだ直していない作品の数と、遊んでいる作品の数
    let n = srv.api("GET", "/api/nav", None);
    assert_eq!(n["updates"], 1);
    assert_eq!(n["playing"], 0);

    // It: AS の結果の形が違えば 400
    let r = srv.send("POST", "/api/as-results", Some(&json!({ "head": ["作品コード"], "rows": [] })));
    assert_eq!(r.status, 400);

    // It: 版を直す前に、新しい名前が見られる
    let p = srv.api(
        "POST",
        "/api/updates/preview",
        Some(&json!({ "code": "RJ01000001", "version": "1.10" })),
    );
    assert_eq!(p["oldName"], "架空の冒険2 v1.02 [RJ01000001]");
    assert_eq!(p["newName"], "架空の冒険2 v1.10 [RJ01000001]");

    // It: 読めない版の形は 400 で理由
    let r = srv.send(
        "POST",
        "/api/updates/preview",
        Some(&json!({ "code": "RJ01000001", "version": "最新" })),
    );
    assert_eq!(r.status, 400);
    assert!(r.body["error"].as_str().unwrap().contains("数字と"), "{}", r.body);

    // It: 版を直すと名前が変わり、行は直したになり、戻すと元に戻る
    let r = srv.api(
        "POST",
        "/api/updates/rename",
        Some(&json!({ "code": "RJ01000001", "version": "v1.10" })),
    );
    assert!(games.join("架空の冒険2 v1.10 [RJ01000001]").exists());
    assert_eq!(r["row"]["fixed"], true);
    assert_eq!(srv.api("GET", "/api/nav", None)["updates"], 0); // 直した作品は数えない
    let u = srv.api("POST", "/api/updates/undo", Some(&json!({ "log": r["log"] })));
    assert_eq!(u["done"], 1);
    assert!(games.join("架空の冒険2 v1.02 [RJ01000001]").exists());
    assert_eq!(updates(&srv)["rows"][0]["fixed"], false);

    // It: 同じ名前がもうあれば変えずに理由を返す
    let dup = games.join("架空の冒険2 v1.10 [RJ01000001]");
    std::fs::create_dir(&dup).unwrap();
    let r = srv.send(
        "POST",
        "/api/updates/rename",
        Some(&json!({ "code": "RJ01000001", "version": "v1.10" })),
    );
    assert_eq!(r.status, 400);
    assert_eq!(r.body["error"], "同じ名前のものがもうあります");
    assert!(games.join("架空の冒険2 v1.02 [RJ01000001]").exists());
    std::fs::remove_dir(&dup).unwrap();

    // It: 記録の置き場の外の記録では戻さない
    let outside = t.join("記録の置き場の外.txt");
    write(&outside, "x");
    assert_eq!(
        srv.send("POST", "/api/updates/undo", Some(&json!({ "log": s(&outside) }))).status,
        400
    );

    // It: TSV の中身を読み込める
    let text = tsv(&[row("RJ01000001", "v2.0", "v1.02", "新しい版あり")]);
    assert_eq!(srv.api("POST", "/api/updates/import", Some(&json!({ "text": text })))["count"], 1);
    assert_eq!(updates(&srv)["rows"][0]["latest"], "v2.0");

    // It: ゲームフォルダの外は開かない
    let out_dir = t.join("ゲームフォルダの外");
    std::fs::create_dir_all(&out_dir).unwrap();
    assert_eq!(
        srv.send("POST", "/api/open-folder", Some(&json!({ "path": s(&out_dir) }))).status,
        400
    );

    // It: AS の途中の結果はまとめて書く。画面には新しい結果が見え、終了するときに書く
    let state = data.join("as-results.json");
    let state_text = || std::fs::read_to_string(&state).unwrap();
    // TSV の読み込み（調べ終えたもの）はすぐ書かれている
    assert!(state_text().contains("v2.0"));
    for v in ["v3.0", "v3.1"] {
        as_results(&srv, v, false);
    }
    assert_eq!(updates(&srv)["rows"][0]["latest"], "v3.1");
    assert!(!state_text().contains("v3.1"));
    srv.stop();
    assert!(has_exited(&mut srv.process));
    assert!(state_text().contains("v3.1"));

    // It: 起動し直したあとに届いた結果でも、残した持っている作品で行を作る
    let old_token = srv.token.clone();
    let srv2 = Server::start(&data, 18826, 30, &[]);
    as_results(&srv2, "v1.20", true);
    let u = updates(&srv2);
    assert_eq!(u["rows"].as_array().unwrap().len(), 1);
    assert_eq!(u["rows"][0]["suggested"], "v1.20");
    // 前の起動の合言葉では受けない
    let origin = format!("http://127.0.0.1:{}", srv2.port);
    let o = Opt {
        token: Some(&old_token),
        origin: Some(&origin),
        host: None,
    };
    let r = srv2.send_with("POST", "/api/as-results", Some(&json!({ "head": head(), "rows": [] })), o);
    assert_eq!(r.status, 403);
}

#[test]
fn review_findings_over_http() {
    // Describe: レビューで見つかったこと（本物の HTTP の頭と、合図の期限を見るので、exe を動かす）
    let t = temp_dir("review");
    let data = t.join("review");
    let games = t.join("ゲーム2");
    std::fs::create_dir_all(games.join("架空の冒険2 v1.02 [RJ01000001]")).unwrap();
    new_updates_data(&data, &[&games]);
    let mut srv = Server::start(&data, 18827, 3, &[]);

    // It: 画面のファイルに CSP（ほかのサイトに埋め込ませない）が付く
    let bare = Opt {
        token: None,
        origin: None,
        host: None,
    };
    let r = srv.send_with("GET", "/", None, bare);
    let csp = r.header("Content-Security-Policy");
    assert!(csp.contains("default-src 'self'"), "{csp}");
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");

    // It: 合図でなくても、要求があるあいだはサーバーが止まらない（フォルダを選ぶ窓を開いている間など）
    srv.api("GET", "/api/ping", None);
    for _ in 0..5 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        srv.api("GET", "/api/settings", None);
    }
    assert!(!has_exited(&mut srv.process));

    // It: check を始めると調べている途中になり、AS から done が届くと調べ終わりになる
    srv.job_wait("/api/updates/check", &json!({}));
    let u = srv.api("GET", "/api/updates", None);
    assert_eq!(u["checking"], true);
    assert_eq!(u["done"], false);
    let send = |done: bool| {
        let body = json!({ "head": head(), "rows": [row("RJ01000001", "v1.10", "v1.02", "新しい版あり")], "done": done });
        srv.api("POST", "/api/as-results", Some(&body))
    };
    send(false);
    assert_eq!(srv.api("GET", "/api/updates", None)["checking"], true);
    send(true);
    let u = srv.api("GET", "/api/updates", None);
    assert_eq!(u["checking"], false);
    assert_eq!(u["done"], true);
    assert!(!u["doneAt"].as_str().unwrap_or("").is_empty());

    // It: 版を直したあと、画面を開き直しても「戻す」のための記録が行に残り、戻すと消える
    let r = srv.api(
        "POST",
        "/api/updates/rename",
        Some(&json!({ "code": "RJ01000001", "version": "v1.10" })),
    );
    assert_eq!(srv.api("GET", "/api/updates", None)["rows"][0]["undoLog"], r["log"]);
    srv.api("POST", "/api/updates/undo", Some(&json!({ "log": r["log"] })));
    assert_eq!(srv.api("GET", "/api/updates", None)["rows"][0]["undoLog"], "");
    srv.stop();
}

#[test]
fn busy_port_writes_log_and_exits_1() {
    // Describe: サーバー：起動できないとき
    // It: port がふさがっていれば、ログに理由を書いて 1 で終わる
    let data = temp_dir("busyport");
    let l = std::net::TcpListener::bind(("127.0.0.1", 18828)).unwrap();
    let mut p = spawn(&args(&["-DataDir", &s(&data), "-Port", "18828", "-NoBrowser"]));
    let ended = wait_exit(&mut p, 30);
    drop(l);
    assert!(ended);
    assert_eq!(p.wait().unwrap().code(), Some(1));
    let log = std::fs::read_to_string(data.join("owned-web-error.log")).unwrap();
    assert!(log.contains("port"), "{log}");
}
