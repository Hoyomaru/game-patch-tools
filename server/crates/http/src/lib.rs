// HTTP の受け口（axum）。入ってきた要求を app の dispatch（Incoming → Outgoing）に渡し、答えを HTTP の形にする。
// 受けるのは拡張機能と 2 つ目の起動が使う道順だけ（owned_app::web::open_over_http。テストの -TestApi のときは全部）。
// 待ち受けている間は、app の Watch で終わり方を見張る

mod headers;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::Response;
use owned_app::server::{self, App, Incoming, Outgoing};
use owned_app::watch::{self, Watch};
use owned_app::web;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 送られてくる中身の上限（AS の結果は数千行になる）
const BODY_LIMIT: usize = 512 * 1024 * 1024;

/// 待ち受けて、終わるまで動かす。on_started は待ち受けを始めた直後（画面を開く）、
/// on_quit は終わる合図に気づいたとき（二重起動を防ぐ印を手放す）に、どちらもこのスレッドで呼ぶ
pub fn run(app: Arc<App>, listener: std::net::TcpListener, on_started: impl FnOnce(), mut on_quit: impl FnMut()) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("動かす準備ができません: {e}"))?;
    // block_on の中身はこのスレッドで動くので、on_quit で Mutex を手放すのも、取ったこのスレッドになる
    let result = rt.block_on(serve(app, listener, on_started, &mut on_quit));
    rt.shutdown_timeout(Duration::from_secs(2));
    result
}

async fn serve(app: Arc<App>, listener: std::net::TcpListener, on_started: impl FnOnce(), on_quit: &mut dyn FnMut()) -> Result<(), String> {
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
    on_started();

    let mut w = Watch::default();
    let mut failure = None;
    loop {
        tokio::time::sleep(watch::TICK).await;
        w.tick(&app);
        if server.is_finished() {
            failure = Some("待ち受けが止まりました".to_string());
            break;
        }
        if w.quit_step(&app, on_quit) {
            break;
        }
    }
    let _ = stop_tx.send(());
    let _ = tokio::time::timeout(Duration::from_secs(3), server).await;
    watch::finish(&app);
    failure.map_or(Ok(()), Err)
}

fn header_text(h: &HeaderMap, name: &str) -> String {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

async fn handle(State(app): State<Arc<App>>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    // HTTP で受けるのは、拡張機能と 2 つ目の起動が使う道順だけ（テストの -TestApi のときは全部）
    if !app.args.test_api && !web::open_over_http(parts.method.as_str(), parts.uri.path()) {
        return to_response(Outgoing::error(404, "その操作はありません"));
    }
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
