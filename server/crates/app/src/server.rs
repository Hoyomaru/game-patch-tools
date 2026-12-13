// 1 つの要求の扱い（owned-web.ps1 の Invoke-Request）と、土台の道順（ping・quit・裏の処理）。
// HTTP の受け口（axum）は crates/http。ここは HTTP の部品を使わずに、入ってきたもの（Incoming）から答え（Outgoing）を作る

use crate::args::Args;
use crate::fsx;
use crate::jobs::{JobHost, JobState, Payload};
use crate::web;
use chrono::NaiveDateTime;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::{Instant, SystemTime};

/// データの置き場と画面のファイルの場所（owned-web.ps1 の $WebRoot・$LockPath など）
pub struct Paths {
    pub web_root: PathBuf,
    pub data_dir: PathBuf,
    pub lock: PathBuf,
    /// 表紙の画像（DLsite などのお店から取ったもの）と index.json
    pub covers: PathBuf,
    /// 設定（前の画面のときからの名前のまま）
    pub settings: PathBuf,
    /// 「たぶん持っている」を自分で確かめた結果
    pub links: PathBuf,
    /// ブックマークのバックアップ（消したブックマーク＝持っている作品の判定にも使う）
    pub backups: PathBuf,
    /// Edge の拡張機能「Game Patch Tools」（ブックマーク係と AS Patch Finder）
    pub extension: PathBuf,
    /// 更新の状態（AS の結果・持っている作品・版を直した記録）
    pub state: PathBuf,
    /// フォルダ名を変えた記録（戻すのに使う）
    pub rename_logs: PathBuf,
    /// 古い版・重なった作品を消す前に写したセーブ
    pub save_backups: PathBuf,
    /// ライブラリの目録
    pub library: PathBuf,
    /// ライブラリの印・メモ・起動する exe・遊んだ記録
    pub library_notes: PathBuf,
}

impl Paths {
    pub fn new(app_root: PathBuf, data_dir: PathBuf) -> Paths {
        Paths {
            web_root: app_root.join("web"),
            extension: app_root.join("edge-extension"),
            lock: data_dir.join("owned-web.lock"),
            covers: data_dir.join("covers"),
            settings: data_dir.join("owned-gui-settings.json"),
            links: data_dir.join("owned-links.json"),
            backups: data_dir.join("bookmark-backups"),
            state: data_dir.join("as-results.json"),
            rename_logs: data_dir.join("rename-logs"),
            save_backups: data_dir.join("save-backups"),
            library: data_dir.join("owned-library.json"),
            library_notes: data_dir.join("owned-library-notes.json"),
            data_dir,
        }
    }

    /// 所持チェックの中にある拡張機能の版（edge-extension/manifest.json の version）。読めない・形が違えば None
    pub fn extension_version(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.extension.join("manifest.json")).ok()?;
        let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
        let ver = v.get("version")?.as_str()?;
        let ok = !ver.is_empty()
            && ver.len() <= 23
            && ver.split('.').count() <= 4
            && ver.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
        ok.then(|| ver.to_string())
    }

    /// 所持チェックが AS・DLsite を開く URL の後ろに、拡張機能の版を付ける（&gpt-ext=<版>）。
    /// 拡張機能は自分の版と比べ、古ければ「↻ を押してください」と出す（付けた分は、ページが読む前に拡張機能が外す）
    pub fn with_extension_version(&self, url: &str) -> String {
        match self.extension_version() {
            Some(v) => format!("{url}&gpt-ext={v}"),
            None => url.to_string(),
        }
    }
}

/// 遊んだ時間を数えている途中のもの
pub struct PlayState {
    pub sessions: crate::playtime::Sessions,
    /// 前に確かめたとき
    pub checked_at: Instant,
}

/// 終わるかどうかの様子
pub struct Life {
    /// false になったら終わる途中（動いている処理を待っている間も要求には答える）
    pub running: bool,
    pub last_ping: Instant,
    pub ping_seen: bool,
    /// 2 つ目の起動から「窓を前に出して」と頼まれた回数（POST /api/show。GPUI の窓が見張って、増えたら前に出す）
    pub show_requests: u64,
}

/// 道順に渡すもの
pub struct Req {
    /// パスの {name}
    pub params: HashMap<String, String>,
    pub query: HashMap<String, String>,
    pub body: Option<Value>,
}

/// 道順の答え（200 以外も返せる）
pub struct Reply {
    pub status: u16,
    pub body: Value,
}

impl From<Value> for Reply {
    fn from(body: Value) -> Reply {
        Reply { status: 200, body }
    }
}

pub use owned_core::error::ApiError;

pub type ApiResult = Result<Reply, ApiError>;
type Handler = fn(&App, &Req) -> ApiResult;
/// 裏の処理の後始末（処理の種類ごと。終わったあとにサーバーの中で 1 回だけ呼ぶ。結果を受けて新しい結果を返す）。
/// 2 つ目は処理が JobCtx::keep で渡した中身（なければ None）
pub type Finisher = fn(&App, Value, Option<Payload>) -> Result<Value, ApiError>;

enum Seg {
    Lit(&'static str),
    Param(&'static str),
}

struct Route {
    method: &'static str,
    segs: Vec<Seg>,
    handler: Handler,
}

impl Route {
    fn matches(&self, method: &str, path: &str) -> Option<HashMap<String, String>> {
        if self.method != method {
            return None;
        }
        let parts: Vec<&str> = path.split('/').collect();
        if parts.len() != self.segs.len() {
            return None;
        }
        let mut params = HashMap::new();
        for (seg, part) in self.segs.iter().zip(parts) {
            match seg {
                Seg::Lit(l) if *l == part => {}
                Seg::Param(name) if !part.is_empty() => {
                    params.insert(name.to_string(), web::percent_decode(part));
                }
                _ => return None,
            }
        }
        Some(params)
    }
}

pub struct App {
    pub args: Args,
    pub paths: Paths,
    pub port: u16,
    pub token: String,
    /// これより後に横に写した、読めなかった保存ファイルを画面に知らせる
    pub started_at: NaiveDateTime,
    pub jobs: JobHost,
    pub life: Mutex<Life>,
    /// 道順を 1 つずつ動かす（PowerShell 版と同じく、設定や記録を同時に書かない）
    pub serial: Mutex<()>,
    /// 後始末を 2 回しない
    finish_lock: Mutex<()>,
    /// 照らし合わせの結果と手元の候補（起動し直したら照らし合わせ直す）
    pub check: Mutex<crate::check::CheckState>,
    /// AS の途中結果（まとめて書く）
    pub updates: Mutex<crate::updates::UpdatesState>,
    /// 遊んだ時間を数えている途中のもの
    pub play: Mutex<PlayState>,
    /// フォルダ名をそろえる一覧
    pub rename: Mutex<crate::tools::RenameState>,
    /// 重なった作品の一覧
    pub dedupe: Mutex<crate::tools::DedupeState>,
    /// ブックマークを書き換える下見（まとめて追加・まとめる）
    pub plans: Mutex<crate::bookmark_tools::Plans>,
    routes: Vec<Route>,
    finishers: HashMap<&'static str, Finisher>,
}

fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    pub fn new(args: Args, paths: Paths, port: u16, token: String, started_at: NaiveDateTime) -> App {
        let mut app = App {
            args,
            paths,
            port,
            token,
            started_at,
            jobs: JobHost::default(),
            life: Mutex::new(Life {
                running: true,
                last_ping: Instant::now(),
                ping_seen: false,
                show_requests: 0,
            }),
            serial: Mutex::new(()),
            finish_lock: Mutex::new(()),
            check: Mutex::default(),
            updates: Mutex::default(),
            play: Mutex::new(PlayState {
                sessions: crate::playtime::Sessions::new(),
                checked_at: Instant::now(),
            }),
            rename: Mutex::default(),
            dedupe: Mutex::default(),
            plans: Mutex::default(),
            routes: Vec::new(),
            finishers: HashMap::new(),
        };
        register_core(&mut app);
        crate::settings::register(&mut app);
        crate::check::register(&mut app);
        crate::updates::register(&mut app);
        crate::import::register(&mut app);
        crate::library::register(&mut app);
        crate::tools::register(&mut app);
        crate::bookmark_tools::register(&mut app);
        crate::shell::register(&mut app);
        app
    }

    pub fn play(&self) -> MutexGuard<'_, PlayState> {
        guard(&self.play)
    }

    /// 遊んでいる作品のフォルダに触る操作を断る（Assert-NotPlaying）。what は「〜してください」の部分
    pub fn assert_not_playing(&self, paths: &[String], what: &str) -> Result<(), ApiError> {
        crate::playtime::assert_not_playing(&self.play().sessions, paths, what).map_err(ApiError::User)
    }

    /// 遊んでいるゲームを確かめ、終わったもの・1 分たまったものを記録に書く（owned-web.ps1 の Invoke-PlayTick）。
    /// final_（終了のとき）は、そこまで数えて記録に書き、数えるのをやめる。道順と同じく serial を持ってから呼ぶ
    pub fn play_tick(&self, final_: bool) {
        let mut ps = self.play();
        ps.checked_at = Instant::now();
        if ps.sessions.is_empty() {
            return;
        }
        let procs = match crate::winsys::process_snapshot() {
            Ok(p) => p,
            Err(e) => {
                self.log(&format!("遊んでいるゲームを確かめられませんでした\n{e}"));
                // その回は数えない（次に確かめ直す）
                if !final_ {
                    return;
                }
                Vec::new()
            }
        };
        if let Err(e) = crate::playtime::step(&mut ps.sessions, &self.paths.library_notes, &procs, chrono::Local::now(), final_) {
            self.log(&format!("遊んだ時間を記録に書けませんでした（次の区切りで書き直します）\n{e}"));
        }
    }

    pub fn rename(&self) -> MutexGuard<'_, crate::tools::RenameState> {
        guard(&self.rename)
    }

    pub fn dedupe(&self) -> MutexGuard<'_, crate::tools::DedupeState> {
        guard(&self.dedupe)
    }

    pub fn plans(&self) -> MutexGuard<'_, crate::bookmark_tools::Plans> {
        guard(&self.plans)
    }

    pub fn check(&self) -> MutexGuard<'_, crate::check::CheckState> {
        guard(&self.check)
    }

    pub fn updates(&self) -> MutexGuard<'_, crate::updates::UpdatesState> {
        guard(&self.updates)
    }

    /// 道順を足す。パスの {name} は Req.params で受け取れる。先に足したものが先に合う
    pub fn route(&mut self, method: &'static str, path: &'static str, handler: Handler) {
        let segs = path
            .split('/')
            .map(|s| match s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                Some(name) => Seg::Param(name),
                None => Seg::Lit(s),
            })
            .collect();
        self.routes.push(Route { method, segs, handler });
    }

    pub fn finisher(&mut self, kind: &'static str, f: Finisher) {
        self.finishers.insert(kind, f);
    }

    pub fn life(&self) -> MutexGuard<'_, Life> {
        guard(&self.life)
    }

    pub fn running(&self) -> bool {
        self.life().running
    }

    pub fn log(&self, text: &str) {
        fsx::write_log(&self.paths.data_dir, text);
    }

    /// 終わった処理の後始末（状態ファイルへの保存・一覧の更新など）。サーバーの中で 1 回だけ行う
    pub fn complete_finished_jobs(&self) {
        let _g = guard(&self.finish_lock);
        for j in self.jobs.unfinished(|k| self.finishers.contains_key(k)) {
            let (result, payload) = {
                let mut d = j.data();
                d.finished = true;
                (std::mem::take(&mut d.result), d.payload.take())
            };
            let f = self.finishers[j.kind.as_str()];
            let out = f(self, result, payload);
            let mut d = j.data();
            match out {
                Ok(v) => d.result = v,
                Err(e) => {
                    d.state = JobState::Failed;
                    d.result = Value::Null;
                    match e {
                        ApiError::User(m) => d.error = m,
                        ApiError::Bug(m) => {
                            d.error_detail = m.clone();
                            d.error = m;
                        }
                    }
                }
            }
        }
        // バグで失敗した処理は、1 回だけ記録に書く
        for j in self.jobs.failed_unlogged() {
            let detail = {
                let mut d = j.data();
                d.logged = true;
                d.error_detail.clone()
            };
            self.log(&format!("裏の処理 {} が失敗しました\n{}", j.kind, detail));
        }
    }
}

// ---------- 1 つの要求 ----------

/// 入ってきた要求（HTTP の部品から取り出したもの）
pub struct Incoming {
    pub method: String,
    /// URL のパス（%XX はそのまま）
    pub path: String,
    pub query: HashMap<String, String>,
    pub host: String,
    pub origin: String,
    pub token: String,
    pub if_modified_since: String,
    pub body: Vec<u8>,
}

/// 返すもの
pub struct Outgoing {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    pub no_cache: bool,
    pub headers: Vec<(&'static str, String)>,
}

impl Outgoing {
    fn json(status: u16, body: &Value) -> Outgoing {
        Outgoing {
            status,
            content_type: "application/json; charset=utf-8",
            body: serde_json::to_vec(body).unwrap_or_else(|_| b"null".to_vec()),
            no_cache: true,
            headers: Vec::new(),
        }
    }
    pub fn error(status: u16, message: &str) -> Outgoing {
        Outgoing::json(status, &json!({ "error": message }))
    }
    fn text(status: u16, text: &str, no_cache: bool) -> Outgoing {
        Outgoing {
            status,
            content_type: "text/plain; charset=utf-8",
            body: text.as_bytes().to_vec(),
            no_cache,
            headers: Vec::new(),
        }
    }
}

/// クエリ文字列（a=1&b=%E6）を読む。+ は空白
pub fn parse_query(q: &str) -> HashMap<String, String> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .filter_map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            let k = web::percent_decode(&k.replace('+', " "));
            (!k.is_empty()).then(|| (k, web::percent_decode(&v.replace('+', " "))))
        })
        .collect()
}

pub fn dispatch(app: &App, r: Incoming) -> Outgoing {
    if let Err(no) = web::check_request(&r.host, &r.origin, &r.token, &r.path, &r.method, app.port, &app.token) {
        // 画面を localhost などで開いたときは、JSON ではなく、開き直す場所を文で出す
        if !r.path.starts_with("/api/") && no.status == 403 {
            let msg = format!(
                "この画面は http://127.0.0.1:{}/ で開いてください（{}）。デスクトップの「所持チェック」から開くと、正しい場所で開きます。",
                app.port, no.reason
            );
            return Outgoing::text(403, &msg, true);
        }
        return Outgoing::error(no.status, no.reason);
    }
    let _serial = guard(&app.serial);
    // 先に、終わった処理の後始末を済ませる（後始末の前の古い一覧で答えないように）
    app.complete_finished_jobs();
    // 終わる途中（動いている処理を待っている間）は、様子を聞く・やめる・合図のほかは受けない
    if !app.running() && r.method != "GET" && !is_quit_or_cancel(&r.path) {
        return Outgoing::error(409, "所持チェックを終了しています。起動し直してください。");
    }
    if !r.path.starts_with("/api/") {
        return static_file(app, &r);
    }
    for route in &app.routes {
        let Some(params) = route.matches(&r.method, &r.path) else {
            continue;
        };
        let mut body = None;
        let text = String::from_utf8_lossy(&r.body);
        if !text.trim().is_empty() {
            match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
                Ok(v) => body = Some(v),
                Err(_) => return Outgoing::error(400, "送られた中身を読めません"),
            }
        }
        let req = Req {
            params,
            query: r.query,
            body,
        };
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (route.handler)(app, &req)))
            .unwrap_or_else(|p| Err(ApiError::Bug(format!("panic: {}", crate::jobs::panic_text(&p)))));
        return match out {
            Ok(reply) => Outgoing::json(reply.status, &reply.body),
            // 利用者向けの文言は 400。それ以外はバグなので、中身を記録に書いて 500
            Err(ApiError::User(m)) => Outgoing::error(400, &m),
            Err(ApiError::Bug(m)) => {
                app.log(&format!("{} {}\n{}", r.method, r.path, m));
                Outgoing::error(500, &format!("{m}（くわしくは owned-web-error.log に書きました）"))
            }
        };
    }
    Outgoing::error(404, "その操作はありません")
}

fn is_quit_or_cancel(path: &str) -> bool {
    if path == "/api/quit" {
        return true;
    }
    path.strip_prefix("/api/jobs/")
        .and_then(|rest| rest.strip_suffix("/cancel"))
        .is_some_and(|id| !id.is_empty() && !id.contains('/'))
}

fn static_file(app: &App, r: &Incoming) -> Outgoing {
    // 表紙の画像（covers\RJ番号.jpg など）。名前の形が合うものだけ
    if let Some(cover) = web::resolve_cover_file(&app.paths.covers, &r.path) {
        let modified = std::fs::metadata(&cover)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        // ブラウザに覚えさせ、変わっていなければ 304 で返す（取り直したら日時が変わる）
        // ?v=（取った日時）付きの URL は、取り直すと変わるので、ブラウザがずっと覚えてよい
        let cache = if r.query.get("v").is_some_and(|v| !v.is_empty()) {
            "private, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        let headers = vec![
            ("Last-Modified", httpdate::fmt_http_date(modified)),
            ("Cache-Control", cache.to_string()),
        ];
        let ctype = web::content_type(&cover);
        if web::not_modified(&r.if_modified_since, modified) {
            return Outgoing {
                status: 304,
                content_type: ctype,
                body: Vec::new(),
                no_cache: false,
                headers,
            };
        }
        return match std::fs::read(&cover) {
            Ok(bytes) => Outgoing {
                status: 200,
                content_type: ctype,
                body: bytes,
                no_cache: false,
                headers,
            },
            Err(_) => Outgoing::text(404, "見つかりません", false),
        };
    }
    let Some(file) = web::resolve_web_file(&app.paths.web_root, &r.path) else {
        return Outgoing::text(404, "見つかりません", false);
    };
    match std::fs::read(&file) {
        Ok(bytes) => Outgoing {
            status: 200,
            content_type: web::content_type(&file),
            body: bytes,
            no_cache: true,
            headers: Vec::new(),
        },
        Err(_) => Outgoing::text(404, "見つかりません", false),
    }
}

// ---------- 土台の道順 ----------

fn not_found_job() -> ApiResult {
    Ok(Reply {
        status: 404,
        body: json!({ "error": "その処理はありません" }),
    })
}

fn register_core(app: &mut App) {
    app.route("GET", "/api/ping", |app, _| {
        let mut life = app.life();
        // 終わる途中なら 503。2 つ目の起動は、終わりかけのこちらを開かずに、新しく起動する
        if !life.running {
            return Ok(Reply {
                status: 503,
                body: json!({ "error": "所持チェックを終了しています。" }),
            });
        }
        life.last_ping = Instant::now();
        life.ping_seen = true;
        // 窓を前に出すよう頼まれた回数（exe のテストが 2 つ目の起動を確かめる）
        let shown = life.show_requests;
        drop(life);
        // 起動してから、読めなかった保存ファイルを横に写したもの（画面が帯で知らせる）
        let broken = fsx::broken_copies(&app.paths.data_dir, app.started_at);
        Ok(json!({ "ok": true, "broken": broken, "shown": shown }).into())
    });
    // 2 つ目の起動が、開いている窓を前に出すよう頼む（窓は GPUI。-NoBrowser で窓がなければ数えるだけ）
    app.route("POST", "/api/show", |app, _| {
        app.life().show_requests += 1;
        Ok(json!({ "ok": true }).into())
    });
    // 動いている処理があれば、区切りまで進むのを待ってから終わる（waiting が真）
    app.route("POST", "/api/quit", |app, _| {
        app.life().running = false;
        Ok(json!({ "ok": true, "waiting": app.jobs.is_busy() }).into())
    });
    // 今動いている処理（なければ job が null）。/api/jobs/{id} より先に足す（current を id として読まないように）
    app.route("GET", "/api/jobs/current", |app, _| {
        let job = app.jobs.current().map(|j| {
            let mut d = j.dto();
            d["result"] = Value::Null;
            d
        });
        Ok(json!({ "job": job }).into())
    });
    app.route("GET", "/api/jobs/{id}", |app, req| {
        let Some(j) = app.jobs.get(&req.params["id"]) else {
            return not_found_job();
        };
        // 処理は別のスレッドで動くので、state はいつでも running から done に変わりうる。
        // 先に state を 1 回だけ読み、そのとき終わっていたものだけ、後始末を済ませてから結果ごと返す。
        // そのあとに終わったものは running のまま返す（後始末の前の結果を、終わったものとして画面に渡さない）
        let was_running = j.data().state == JobState::Running;
        app.complete_finished_jobs();
        let mut dto = j.dto();
        if was_running {
            dto["state"] = json!("running");
            dto["result"] = Value::Null;
        }
        Ok(dto.into())
    });
    app.route("POST", "/api/jobs/{id}/cancel", |app, req| {
        let id = &req.params["id"];
        if app.jobs.get(id).is_none() {
            return not_found_job();
        }
        app.jobs.cancel(id);
        Ok(json!({ "ok": true }).into())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let root = std::env::temp_dir().join(format!("owned-web-test-server-{}", std::process::id()));
        let _ = std::fs::create_dir_all(root.join("web"));
        let _ = std::fs::write(root.join("web").join("index.html"), "<html>");
        App::new(
            Args::default(),
            Paths::new(root.clone(), root.join("data")),
            18731,
            "tok".into(),
            chrono::Local::now().naive_local(),
        )
    }

    fn req(app: &App, method: &str, path: &str, body: &str) -> Outgoing {
        dispatch(
            app,
            Incoming {
                method: method.into(),
                path: path.into(),
                query: HashMap::new(),
                host: "127.0.0.1:18731".into(),
                origin: String::new(),
                token: app.token.clone(),
                if_modified_since: String::new(),
                body: body.as_bytes().to_vec(),
            },
        )
    }

    fn body(o: &Outgoing) -> Value {
        serde_json::from_slice(&o.body).unwrap()
    }

    #[test]
    fn extension_version_from_manifest() {
        let root = std::env::temp_dir().join(format!("owned-web-test-extver-{}", std::process::id()));
        let p = Paths::new(root.clone(), root.join("data"));
        let _ = std::fs::remove_dir_all(&root);
        // 拡張機能のフォルダがなければ付けない
        assert_eq!(p.extension_version(), None);
        assert_eq!(p.with_extension_version("https://x/#a=1"), "https://x/#a=1");
        std::fs::create_dir_all(&p.extension).unwrap();
        let write = |s: &str| std::fs::write(p.extension.join("manifest.json"), s).unwrap();
        write("\u{feff}{\"version\": \"2.1.0\"}");
        assert_eq!(p.with_extension_version("https://x/#a=1"), "https://x/#a=1&gpt-ext=2.1.0");
        for bad in [
            "{\"version\": \"2.1.0&x=1\"}",
            "{\"version\": \"1.2.3.4.5\"}",
            "{\"version\": 2}",
            "{}",
            "こわれた",
        ] {
            write(bad);
            assert_eq!(p.extension_version(), None, "{bad}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn routes_and_errors() {
        let a = app();
        let o = req(&a, "GET", "/api/ping", "");
        assert_eq!(o.status, 200);
        assert_eq!(body(&o)["ok"], true);
        assert_eq!(req(&a, "GET", "/api/nope", "").status, 404);
        assert_eq!(body(&req(&a, "GET", "/api/jobs/zzz", ""))["error"], "その処理はありません");
        assert_eq!(body(&req(&a, "GET", "/api/jobs/current", "")), json!({ "job": null }));
        assert_eq!(req(&a, "POST", "/api/jobs/zzz/cancel", "").status, 404);
        assert_eq!(body(&req(&a, "POST", "/api/quit", "{ 壊れた"))["error"], "送られた中身を読めません");
        // 窓を前に出す頼みは数える（GPUI の窓が見張る）
        assert_eq!(body(&req(&a, "POST", "/api/show", "")), json!({ "ok": true }));
        req(&a, "POST", "/api/show", "");
        assert_eq!(a.life().show_requests, 2);
        let o = req(&a, "GET", "/", "");
        assert_eq!((o.status, o.content_type), (200, "text/html; charset=utf-8"));
    }

    #[test]
    fn after_quit_only_reads_and_cancel() {
        let a = app();
        assert_eq!(body(&req(&a, "POST", "/api/quit", "")), json!({ "ok": true, "waiting": false }));
        assert_eq!(req(&a, "GET", "/api/ping", "").status, 503);
        assert_eq!(req(&a, "POST", "/api/other", "").status, 409);
        assert_eq!(req(&a, "POST", "/api/jobs/abc/cancel", "").status, 404);
        assert_eq!(req(&a, "GET", "/api/jobs/current", "").status, 200);
    }

    #[test]
    fn job_status_waits_for_finisher() {
        let mut a = app();
        a.finisher("demo", |_, v, _| Ok(json!({ "finished": v })));
        let id = a.jobs.start("demo", Box::new(|_| Ok(json!(1)))).unwrap();
        while a.jobs.is_busy() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let o = body(&req(&a, "GET", &format!("/api/jobs/{id}"), ""));
        assert_eq!(o["state"], "done");
        assert_eq!(o["result"], json!({ "finished": 1 }));
    }

    #[test]
    fn query_and_quit_paths() {
        let q = parse_query("v=123&a=%E6%9E%B6+x&&b");
        assert_eq!(q["v"], "123");
        assert_eq!(q["a"], "架 x");
        assert_eq!(q["b"], "");
        assert!(is_quit_or_cancel("/api/quit"));
        assert!(is_quit_or_cancel("/api/jobs/abc/cancel"));
        assert!(!is_quit_or_cancel("/api/jobs//cancel"));
        assert!(!is_quit_or_cancel("/api/jobs/a/b/cancel"));
    }
}
