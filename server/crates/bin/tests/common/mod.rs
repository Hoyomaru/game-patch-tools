// exe そのもの（owned-web）を起動して確かめるテストの部品（前は tests/server-exe.helpers.ps1・owned-web-server.helpers.ps1・
// fake-process.helpers.ps1）。起動・二重起動・-Restore の別プロセス・終わり方など、プロセスとしての動きを見るときに使う。
// HTTP の振る舞いだけなら、exe を起動しない crates/app/tests のほうで確かめる。
// 作品名・パスはすべて架空のもの。tests/*.rs は、このファイルを mod common; で読み込む
#![allow(dead_code)]

use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub use owned_core::testutil::long_temp_dir as temp_dir;

/// cargo が組み立てた exe
pub fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_owned-web"))
}

/// exe を起動する（Start-ServerProcess）。窓は出さない
pub fn spawn(args: &[String]) -> Child {
    let mut c = Command::new(exe());
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    hide(&mut c);
    c.spawn().unwrap()
}

#[cfg(windows)]
fn hide(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
fn hide(_: &mut Command) {}

pub fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

pub fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// 待つ（Wait-Until）。cond が真になれば true
pub fn wait_until(seconds: u64, mut cond: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < until {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// プロセスが終わるまで待つ（WaitForExit）。終われば true
pub fn wait_exit(p: &mut Child, seconds: u64) -> bool {
    wait_until(seconds, || p.try_wait().unwrap().is_some())
}

pub fn has_exited(p: &mut Child) -> bool {
    p.try_wait().unwrap().is_some()
}

/// BOM なしの UTF-8 で書く（親のフォルダも作る）
pub fn write(path: &Path, text: &str) {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

/// BOM を外して JSON として読む
pub fn read_json(path: &Path) -> Value {
    let t = std::fs::read_to_string(path).unwrap();
    serde_json::from_str(t.trim_start_matches('\u{feff}')).unwrap()
}

/// 答え（JSON なら読んだもの、そうでなければ文字）
pub struct Res {
    pub status: u16,
    pub body: Value,
    /// 答えの頭（名前は小文字）
    pub headers: Vec<(String, String)>,
}

impl Res {
    pub fn header(&self, name: &str) -> &str {
        let name = name.to_ascii_lowercase();
        self.headers.iter().find(|(k, _)| *k == name).map_or("", |(_, v)| v.as_str())
    }
}

/// 要求の細かい形（Send-Http の -NoToken・-Token・-Origin・-HostHeader）。None は付けない
pub struct Opt<'a> {
    pub token: Option<&'a str>,
    pub origin: Option<&'a str>,
    pub host: Option<&'a str>,
}

pub struct Server {
    pub process: Child,
    pub port: u16,
    pub token: String,
    pub data: PathBuf,
}

impl Server {
    /// exe を起動し、lock ができるまで待つ（Start-TestServer）。-TestApi を付けて、HTTP で全部の道順を受けさせる
    pub fn start(data: &Path, port: u16, idle_seconds: u64, extra: &[&str]) -> Server {
        let mut e = vec!["-TestApi"];
        e.extend_from_slice(extra);
        Server::start_plain(data, port, idle_seconds, &e)
    }

    /// -TestApi なしで起動する（ふだんと同じく、HTTP は拡張機能と 2 つ目の起動の道順だけ）
    // 起動したプロセスは Server に渡し、Drop（stop）で終わらせて待つ
    #[allow(clippy::zombie_processes)]
    pub fn start_plain(data: &Path, port: u16, idle_seconds: u64, extra: &[&str]) -> Server {
        std::fs::create_dir_all(data).unwrap();
        let mut a = args(&[
            "-DataDir",
            &s(data),
            "-Port",
            &port.to_string(),
            "-NoBrowser",
            "-IdleSeconds",
            &idle_seconds.to_string(),
        ]);
        a.extend(args(extra));
        let mut p = spawn(&a);
        let lock = data.join("owned-web.lock");
        let until = Instant::now() + Duration::from_secs(30);
        while Instant::now() < until {
            if let Ok(t) = std::fs::read_to_string(&lock)
                && let Ok(l) = serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}'))
            {
                return Server {
                    process: p,
                    port: l["port"].as_u64().unwrap() as u16,
                    token: l["token"].as_str().unwrap().to_string(),
                    data: data.to_path_buf(),
                };
            }
            if let Some(st) = p.try_wait().unwrap() {
                panic!("サーバーがすぐ終わりました（{st}）");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = p.kill();
        panic!("サーバーが 30 秒で起動しませんでした");
    }

    /// 合言葉と自分の Origin を付けた要求（Send-Http）
    pub fn send(&self, method: &str, path: &str, body: Option<&Value>) -> Res {
        let origin = format!("http://127.0.0.1:{}", self.port);
        let o = Opt {
            token: Some(&self.token),
            origin: Some(&origin),
            host: None,
        };
        self.send_with(method, path, body, o)
    }

    /// 合言葉・Origin・Host を変えた要求
    pub fn send_with(&self, method: &str, path: &str, body: Option<&Value>, o: Opt) -> Res {
        let mut headers = Vec::new();
        if let Some(x) = o.origin {
            headers.push(("Origin", x.to_string()));
        }
        if let Some(x) = o.token {
            headers.push(("X-Owned-Token", x.to_string()));
        }
        if let Some(x) = o.host {
            headers.push(("Host", x.to_string()));
        }
        if body.is_some() {
            headers.push(("Content-Type", "application/json; charset=utf-8".into()));
        }
        http(self.port, method, path, body.map(|b| b.to_string()).as_deref(), &headers)
    }

    /// 200 でなければ止める（Invoke-Api）
    pub fn api(&self, method: &str, path: &str, body: Option<&Value>) -> Value {
        let r = self.send(method, path, body);
        assert_eq!(r.status, 200, "{method} {path} → {} {}", r.status, r.body);
        r.body
    }

    /// 裏の処理を始めて、終わるまで待つ（Invoke-JobWait）
    pub fn job_wait(&self, path: &str, body: &Value) -> Value {
        let id = self.api("POST", path, Some(body))["id"].as_str().unwrap().to_string();
        let until = Instant::now() + Duration::from_secs(60);
        while Instant::now() < until {
            let j = self.api("GET", &format!("/api/jobs/{id}"), None);
            if j["state"] != "running" {
                return j;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("job が 60 秒で終わりませんでした");
    }

    /// 「終了」を送って終わるのを待ち、終わらなければ止める（Stop-TestServer）
    pub fn stop(&mut self) {
        if !has_exited(&mut self.process) {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.send("POST", "/api/quit", None)));
        }
        if !wait_exit(&mut self.process, 15) {
            let _ = self.process.kill();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// HTTP/1.1 の要求を 1 つ送り、答えを読む（Connection: close。中身は Content-Length まで）
pub fn http(port: u16, method: &str, path: &str, body: Option<&str>, headers: &[(&str, String)]) -> Res {
    let mut st = TcpStream::connect(("127.0.0.1", port)).unwrap();
    st.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body = body.unwrap_or("");
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    // Host は渡されたものがあればそれ（localhost で開いたときなど）
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Host")) {
        req.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    st.write_all(req.as_bytes()).unwrap();
    st.write_all(body.as_bytes()).unwrap();
    let mut raw = Vec::new();
    st.read_to_end(&mut raw).unwrap();
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("答えの頭と中身の区切りがありません");
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let content = &raw[split + 4..];
    let status: u16 = head.split(' ').nth(1).unwrap().parse().unwrap();
    let is_json = head
        .lines()
        .any(|l| l.to_ascii_lowercase().starts_with("content-type: application/json"));
    let body = if is_json && !content.is_empty() {
        serde_json::from_slice(content).unwrap()
    } else {
        Value::String(String::from_utf8_lossy(content).into_owned())
    };
    let headers = head
        .lines()
        .skip(1)
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    Res { status, body, headers }
}

/// 架空の Bookmarks（フォルダ「ブックマーク バー / 架空の棚」に DLsite の作品 4 つ。New-TestBookmarks）
pub fn new_test_bookmarks(path: &Path, synced: bool) {
    let u = |code: &str, name: &str| json!({ "type": "url", "name": format!("{name} | DLsite"), "url": format!("https://www.dlsite.com/maniax/work/=/product_id/{code}.html") });
    let mut o = json!({
        "roots": {
            "bookmark_bar": { "name": "ブックマーク バー", "type": "folder", "children": [
                { "name": "架空の棚", "type": "folder", "children": [
                    u("RJ01000001", "架空の冒険2"), u("RJ01000006", "架空の旅路"),
                    u("RJ01000007", "夜明けの物語 外伝の章"), u("RJ01000009", "どこにもない作品")
                ] }
            ] },
            "other": { "name": "その他のブックマーク", "type": "folder", "children": [] }
        },
        "version": 1
    });
    if synced {
        o["sync_metadata"] = json!("abc");
    }
    write(path, &serde_json::to_string_pretty(&o).unwrap());
}

/// 更新・ライブラリ用の設定（New-UpdatesData）
pub fn new_updates_data(dir: &Path, game_dirs: &[&Path]) {
    let dirs: Vec<String> = game_dirs.iter().map(|p| s(p)).collect();
    write(
        &dir.join("owned-gui-settings.json"),
        &json!({ "Sources": [], "GameDirs": dirs, "Depth": 2, "Threshold": 0.6, "BookmarkFolder": "", "ExtensionReady": false })
            .to_string(),
    );
}

/// AS の結果の見出し（$script:Head）
pub fn head() -> Value {
    json!(
        "作品コード\t種類\t見つけ方\t最新\tバージョン\tパッチ/翻訳\t新着/更新\tURL\tタイトル\t印\tリスト\t手元の版\t手元と比べて"
            .split('\t')
            .collect::<Vec<_>>()
    )
}

/// AS の結果の 1 行（Row）
pub fn row(code: &str, ver: &str, local: &str, cmp: &str) -> Value {
    let line =
        format!("{code}\tスレッド\tコード\t★\t{ver}\t\t\thttps://example.invalid/{code}\tタイトル {code}\t\t持っている\t{local}\t{cmp}");
    json!(line.split('\t').collect::<Vec<_>>())
}

/// 見出しと行を TSV にする（AS の結果のファイルと同じ形）
pub fn tsv(rows: &[Value]) -> String {
    let line = |v: &Value| {
        v.as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap())
            .collect::<Vec<_>>()
            .join("\t")
    };
    std::iter::once(line(&head()))
        .chain(rows.iter().map(line))
        .collect::<Vec<_>>()
        .join("\r\n")
}

/// 照らし合わせ用の設定（New-CheckData）
pub fn new_check_data(dir: &Path, bookmarks: &Path, game_dirs: &[&Path]) {
    let dirs: Vec<String> = game_dirs.iter().map(|p| s(p)).collect();
    write(
        &dir.join("owned-gui-settings.json"),
        &json!({ "Sources": [s(bookmarks)], "GameDirs": dirs, "Depth": 2, "Threshold": 0.6,
                 "BookmarkFolder": "ブックマーク バー / 架空の棚", "ExtensionReady": false })
        .to_string(),
    );
}

/// Edge の代わりに「名前で待つ・終わらせる」プロセス（New-FakeWaitExe）。PING.EXE を毎回ちがう名前で写して使う。
/// ping そのものを名前で待つ・終わらせると、同時に動くほかのテストの ping まで待ったり終わらせたりしてしまう
#[cfg(windows)]
pub struct FakeWait {
    /// -WaitProcess に渡す名前（.exe なし）
    pub name: String,
    pub path: PathBuf,
}

#[cfg(windows)]
impl FakeWait {
    pub fn new(dir: &Path) -> FakeWait {
        let n: u32 = rand_u32();
        let name = format!("fakeedge{n:08x}");
        let path = dir.join(format!("{name}.exe"));
        let ping = PathBuf::from(std::env::var("SystemRoot").unwrap())
            .join("System32")
            .join("PING.EXE");
        std::fs::copy(ping, &path).unwrap();
        FakeWait { name, path }
    }

    /// 写した ping を起動する（seconds 秒ほど動く。Start-FakeWait）
    pub fn start(&self, seconds: u32) -> Child {
        let mut c = Command::new(&self.path);
        c.args(["-n", &seconds.to_string(), "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide(&mut c);
        c.spawn().unwrap()
    }
}

fn rand_u32() -> u32 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(Instant::now().elapsed().as_nanos());
    h.finish() as u32
}

/// 終わらせる（もう終わっていてもよい）
pub fn kill(p: &mut Child) {
    let _ = p.kill();
    let _ = p.wait();
}
