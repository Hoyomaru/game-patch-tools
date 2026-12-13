// 所持チェック（Web の画面）のサーバー。今の owned-web.ps1 を Rust に置き換えていくもの（段 1：土台、段 2：作品名の整え・似かた・設定、
// 段 3：照らし合わせ・ブックマークを消す、段 4：更新・新しい版の取り込み、段 5：ライブラリ・表紙・遊んだ時間、
// 段 6：フォルダ名をそろえる・重なった作品・まとめて追加・AS で見つかった作品をまとめる・バックアップから戻す、
// 段 7：フォルダ・ファイルを選ぶ窓・ショートカット・知らせの窓、段 8：入れ替え）。
// この PC の中（http://127.0.0.1）だけで待ち受け、起動のたびに作る合言葉がない操作は断る。
// 画面は Edge のアプリ窓で開く。画面からの合図が途絶えたら自分で終わる。
// 起動の引数は owned-web.ps1 と同じ（args.rs）。
// 窓を持たない exe（ターミナルの窓を出さない）。この exe を「所持チェック.exe」の名前で置いて使う。
// 初めてのときは、デスクトップに「所持チェック」のショートカットを置いて知らせる（shell::first_run_notice）。
// 引数が「-Restore」で始まるときは、Edge のブックマークを戻す別プロセスとして動く（restore.rs）

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod args;
mod bookmark_file;
mod bookmark_tools;
mod check;
mod covers;
mod dedupe;
mod dotnet_tables;
mod fsx;
mod headers;
mod html_entities;
mod identify;
mod import;
mod jobs;
mod library;
mod owned;
mod patterns;
mod playtime;
mod rename;
mod restore;
mod server;
mod settings;
mod shell;
mod stores;
#[cfg(test)]
mod testutil;
mod title;
mod tools;
mod updates;
mod values;
mod web;
mod winsys;
mod wishlist;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::Response;
use chrono::Local;
use md5::{Digest, Md5};
use serde_json::json;
use server::{App, Incoming, Outgoing, Paths};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use winsys::InstanceMutex;

/// 待ち受けを始めたか（止まったときの知らせの文言を分ける）
static STARTED: AtomicBool = AtomicBool::new(false);

/// 送られてくる中身の上限（AS の結果は数千行になる）
const BODY_LIMIT: usize = 512 * 1024 * 1024;

fn main() {
    let started_at = Local::now().naive_local();
    let app_root = find_app_root();
    let raw: Vec<String> = std::env::args().skip(1).collect();
    // 「-Restore」で始まれば、Edge のブックマークを戻す別プロセスとして動く（サーバーが自分の exe を起動する）
    if restore::is_restore(&raw) {
        std::process::exit(restore::main(&raw));
    }
    let parsed = args::parse(raw);
    // 引数を読めないときも、記録はいつもの置き場に書く
    let (data_dir, no_browser) = match &parsed {
        Ok(a) => (data_dir_of(a, &app_root), a.no_browser),
        Err(_) => (app_root.clone(), false),
    };
    let outcome = parsed.and_then(|a| {
        std::panic::catch_unwind(|| run(a, app_root, data_dir.clone(), started_at))
            .unwrap_or_else(|p| Err(format!("panic: {}", jobs::panic_text(&p))))
    });
    match outcome {
        Ok(code) => std::process::exit(code),
        Err(msg) => fail(&data_dir, no_browser, &msg),
    }
}

/// 窓なしで起動するので、起動できなかったとき・途中で止まったときは、記録に書いて知らせの窓を出す
fn fail(data_dir: &Path, no_browser: bool, msg: &str) -> ! {
    fsx::write_log(data_dir, msg);
    if !no_browser {
        let what = if STARTED.load(Ordering::SeqCst) {
            "所持チェックが途中で止まりました。"
        } else {
            "所持チェックを起動できませんでした。"
        };
        winsys::error_box(
            &format!("{what}\n\n{msg}\n\n（このフォルダの owned-web-error.log にも書きました）"),
            "所持チェック",
        );
    }
    std::process::exit(1)
}

/// 画面のファイル（web/index.html）のある場所。exe の置き場から上へ探す（開発中は server\target\release の上）
fn find_app_root() -> PathBuf {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    exe.ancestors()
        .find(|d| d.join("web").join("index.html").is_file())
        .map(Path::to_path_buf)
        .unwrap_or(exe)
}

fn data_dir_of(a: &args::Args, app_root: &Path) -> PathBuf {
    let d = a.data_dir.clone().unwrap_or_else(|| app_root.to_path_buf());
    std::path::absolute(&d).unwrap_or(d)
}

/// 置き場（DataDir）ごとの Mutex の名前。PowerShell 版と同じ名前にして、どちらが動いていても 2 つ目が待ち受けないようにする
fn instance_mutex_name(dir: &Path) -> String {
    let full = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let text = full.to_string_lossy().trim_end_matches('\\').to_lowercase();
    format!("Local\\owned-web-{}", web::hex(&Md5::digest(text.as_bytes())))
}

/// 動いている（pid が生きている）サーバーの lock の port と合言葉
fn read_live_lock(path: &Path) -> Option<(u16, String)> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let port = u16::try_from(v["port"].as_u64()?).ok().filter(|p| *p != 0)?;
    let token = v["token"].as_str().filter(|t| !t.is_empty())?.to_string();
    let pid = u32::try_from(v["pid"].as_u64()?).ok()?;
    winsys::process_alive(pid).then_some((port, token))
}

fn run(a: args::Args, app_root: PathBuf, data_dir: PathBuf, started_at: chrono::NaiveDateTime) -> Result<i32, String> {
    // ---------- 二重起動の防止 ----------
    // 置き場ごとの名前付き Mutex を、動いている間ずっと持つ（終わる途中になったら手放す）。
    // 取れなければ、ほかが動いている（か起動している途中）なので、その lock ができるのを待って画面を開き、終わる
    let paths = Paths::new(app_root, data_dir);
    let mut mutex =
        InstanceMutex::try_acquire(&instance_mutex_name(&paths.data_dir)).map_err(|e| format!("二重起動を防ぐ印を作れません: {e}"))?;
    if !mutex.held() {
        let until = Instant::now() + Duration::from_secs(30);
        while Instant::now() < until {
            if let Some((port, token)) = read_live_lock(&paths.lock) {
                if !a.no_browser {
                    winsys::open_app_window(&format!("http://127.0.0.1:{port}/#token={token}"));
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        return Ok(0);
    }

    // ---------- 待ち受け ----------
    let candidates: Vec<u16> = if a.port != 0 { vec![a.port] } else { (8731..=8740).collect() };
    let (listener, port) = candidates
        .iter()
        .find_map(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).ok().map(|l| (l, *p)))
        .ok_or_else(|| {
            format!(
                "待ち受けられる port がありません（{}）",
                candidates.iter().map(u16::to_string).collect::<Vec<_>>().join(", ")
            )
        })?;
    let token = web::new_token();
    STARTED.store(true, Ordering::SeqCst);
    std::fs::create_dir_all(&paths.data_dir).map_err(|e| format!("置き場を作れません: {e}"))?;
    let lock_text = json!({ "port": port, "token": token, "pid": std::process::id() }).to_string();
    fsx::write_text_safely(&paths.lock, &lock_text).map_err(|e| format!("owned-web.lock を書けません: {e}"))?;

    let no_browser = a.no_browser;
    // 初めてのときだけ、デスクトップにショートカットを置いて知らせる（閉じるのを待たずに画面を開く）
    if !no_browser && let Ok(exe) = std::env::current_exe() {
        let log_dir = paths.data_dir.clone();
        let desktop = shell::desktop_dir();
        if let Some(text) = shell::first_run_notice(&exe, &paths.data_dir, desktop.as_deref(), |e| fsx::write_log(&log_dir, e)) {
            std::thread::spawn(move || shell::notice_box(&text));
        }
    }
    let lock_path = paths.lock.clone();
    let app = Arc::new(App::new(a, paths, port, token, started_at));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("動かす準備ができません: {e}"))?;
    // block_on の中身はこのスレッドで動くので、Mutex を手放すのも、取ったこのスレッドになる
    let result = rt.block_on(serve(app.clone(), listener, &mut mutex, no_browser));
    rt.shutdown_timeout(Duration::from_secs(2));
    mutex.release();
    // 自分の lock なら消す
    if read_lock_pid(&lock_path) == Some(std::process::id()) {
        let _ = std::fs::remove_file(&lock_path);
    }
    result.map(|_| 0)
}

fn read_lock_pid(path: &Path) -> Option<u32> {
    let v: serde_json::Value = serde_json::from_str(std::fs::read_to_string(path).ok()?.trim_start_matches('\u{feff}')).ok()?;
    u32::try_from(v["pid"].as_u64()?).ok()
}

// ---------- 動かす ----------
// 終わる合図（「終了」か、画面からの合図が途絶えた）のあとも、動いている処理があれば区切りまで待つ。
// 待つ間も要求には答える（処理の様子を聞ける・2 つ目の起動が「動いている」と分かる）。
// 待たずに打ち切ると、消している途中で止まり、記録や owned-links.json が書かれないことがある
async fn serve(app: Arc<App>, listener: std::net::TcpListener, mutex: &mut InstanceMutex, no_browser: bool) -> Result<(), String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let router = Router::new().fallback(handle).with_state(app.clone());
    let server = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = stop_rx.await;
            })
            .await
    });
    if !no_browser {
        winsys::open_app_window(&format!("http://127.0.0.1:{}/#token={}", app.port, app.token));
    }

    let idle = app.args.idle_seconds;
    let mut stop_until: Option<Instant> = None;
    let mut last_loop = Instant::now();
    let mut failure = None;
    loop {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let now = Instant::now();
        {
            // スリープ・休止から戻った直後に「合図が途絶えた」とみなして終わらない
            let mut life = app.life();
            if now.duration_since(last_loop) > Duration::from_secs(30) {
                life.last_ping = now;
            }
        }
        last_loop = now;
        // 道順が動いている間は待たずに次の回にする（後始末は道順の中でも行う）
        if let Ok(_g) = app.serial.try_lock() {
            app.complete_finished_jobs();
            // AS の途中の結果は、送られてこなくなっても 30 秒たてば書く
            updates::save_pending_logged(&app, false);
            // 遊んでいるゲームを PlayPollSeconds ごとに確かめる
            let due = {
                let ps = app.play();
                !ps.sessions.is_empty() && ps.checked_at.elapsed() >= Duration::from_secs(app.args.play_poll_seconds)
            };
            if due {
                app.play_tick(false);
            }
        }
        let playing = !app.play().sessions.is_empty();
        {
            let mut life = app.life();
            if life.running {
                // 最初の合図までは長めに待つ（Edge が開くまで時間がかかることがある）。
                // 遊んでいるゲームがあれば、画面を閉じても終わらない（遊び終わってから終わる）
                let limit = if life.ping_seen { idle } else { idle.max(120) };
                if now.duration_since(life.last_ping) > Duration::from_secs(limit) && !playing {
                    life.running = false;
                }
            }
        }
        if server.is_finished() {
            failure = Some("待ち受けが止まりました".to_string());
            break;
        }
        if !app.running() {
            if stop_until.is_none() {
                // 「終了」のときは、遊んでいる途中のものをそこまで記録し、AS の途中の結果を書く
                {
                    let _g = app.serial.lock().unwrap_or_else(|e| e.into_inner());
                    app.play_tick(true);
                    updates::save_pending_logged(&app, true);
                }
                stop_until = Some(now + Duration::from_secs(app.args.quit_wait_seconds));
                app.jobs.request_stop();
                mutex.release();
            }
            if !app.jobs.is_busy() || stop_until.is_some_and(|u| now > u) {
                break;
            }
        }
    }
    let _ = stop_tx.send(());
    let _ = tokio::time::timeout(Duration::from_secs(3), server).await;
    if let Ok(_g) = app.serial.try_lock() {
        app.complete_finished_jobs();
    }
    // 途中で止まったときも、遊んでいる途中のものと AS の途中の結果は書けるだけ書く
    {
        let _g = app.serial.lock().unwrap_or_else(|e| e.into_inner());
        app.play_tick(true);
        updates::save_pending_logged(&app, true);
    }
    failure.map_or(Ok(()), Err)
}

fn header_text(h: &HeaderMap, name: &str) -> String {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

async fn handle(State(app): State<Arc<App>>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let out = match to_bytes(body, BODY_LIMIT).await {
        Err(_) => Outgoing::error(400, "送られた中身を読めません"),
        Ok(bytes) => {
            let incoming = Incoming {
                method: parts.method.as_str().to_string(),
                path: parts.uri.path().to_string(),
                query: parts.uri.query().map(server::parse_query).unwrap_or_default(),
                host: header_text(&parts.headers, "host"),
                origin: header_text(&parts.headers, "origin"),
                token: header_text(&parts.headers, "x-owned-token"),
                if_modified_since: header_text(&parts.headers, "if-modified-since"),
                body: bytes.to_vec(),
            };
            let a = app.clone();
            match tokio::task::spawn_blocking(move || server::dispatch(&a, incoming)).await {
                Ok(o) => o,
                Err(e) => {
                    app.log(&format!("{} {}\n{e}", parts.method, parts.uri.path()));
                    Outgoing::error(500, &e.to_string())
                }
            }
        }
    };
    // 要求を受けたら、画面が開いているとみなす（フォルダを選ぶ窓の間は合図を処理できず、待たせていた合図がまとめて届くため）
    {
        let mut life = app.life();
        if life.ping_seen {
            life.last_ping = Instant::now();
        }
    }
    to_response(out)
}

fn to_response(o: Outgoing) -> Response {
    let mut res = Response::new(Body::from(o.body));
    *res.status_mut() = axum::http::StatusCode::from_u16(o.status).unwrap_or(axum::http::StatusCode::INTERNAL_SERVER_ERROR);
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(o.content_type));
    for (k, v) in headers::SECURITY_HEADERS {
        h.insert(k, HeaderValue::from_static(v));
    }
    if o.no_cache {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    for (k, v) in o.headers {
        if let Ok(v) = HeaderValue::from_str(&v) {
            h.insert(k, v);
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutex_name_matches_powershell() {
        // PowerShell 版: [IO.Path]::GetFullPath($Dir).TrimEnd('\').ToLowerInvariant() の UTF-8 の MD5
        let n = instance_mutex_name(Path::new(r"C:\Data\"));
        assert_eq!(n, format!("Local\\owned-web-{}", web::hex(&Md5::digest(b"c:\\data"))));
    }

    #[test]
    fn live_lock_needs_live_pid() {
        let d = std::env::temp_dir().join(format!("owned-web-test-lock-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("owned-web.lock");
        std::fs::write(&p, json!({ "port": 8731, "token": "t", "pid": std::process::id() }).to_string()).unwrap();
        assert_eq!(read_live_lock(&p), Some((8731, "t".to_string())));
        std::fs::write(&p, json!({ "port": 8731, "token": "t", "pid": 0 }).to_string()).unwrap();
        assert_eq!(read_live_lock(&p), None);
        std::fs::write(&p, "{ 壊れた").unwrap();
        assert_eq!(read_live_lock(&p), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
