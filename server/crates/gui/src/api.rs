// 画面から App の操作を呼ぶ。型のある操作（server::run で、dispatch と同じく 1 つずつ順に動かす）と、
// まだ置き換えていない画面のための道順（/api/…。HTTP を通さずに同じプロセスの中の dispatch で呼ぶ）がある
// （docs/dev/gpui-migration-design.md：最初は JSON のまま。画面ごとに型のある操作に置き換える）。
// どちらも待つことがある（フォルダを選ぶ窓など）ので、画面のスレッドでは呼ばず、裏のスレッドから呼ぶ

use owned_app::import::{ImportChoice, NewVersion, NewVersionPreview};
use owned_app::jobs::JobView;
use owned_app::library::{Launch, LibraryView};
use owned_app::server::{self, ApiError, App, Incoming};
use owned_app::settings::{BrowserBookmarks, Settings, SettingsPatch};
use owned_app::shell::FileKind;
use owned_app::updates::{NamePreview, Renamed, Undone, UpdatesView};
use owned_app::version_check::{Action, View};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone)]
pub struct Api {
    app: Arc<App>,
}

impl Api {
    pub fn new(app: Arc<App>) -> Api {
        Api { app }
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    /// 道順を呼ぶ。path には ?a=b を付けてよい。失敗（400 以上）は、画面に出す文言を Err で返す
    pub fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let incoming = Incoming {
            method: method.to_string(),
            path: path.to_string(),
            query: server::parse_query(query),
            // 合言葉と待ち受けの場所は本物と同じに付ける（dispatch の確かめをそのまま通す）
            host: format!("127.0.0.1:{}", self.app.port),
            origin: String::new(),
            token: self.app.token.clone(),
            body: body.map(|b| serde_json::to_vec(b).unwrap_or_default()).unwrap_or_default(),
        };
        let out = server::dispatch(&self.app, incoming);
        let v: Value = serde_json::from_slice(&out.body).unwrap_or(Value::Null);
        if out.status >= 400 {
            Err(v["error"]
                .as_str()
                .map_or_else(|| format!("失敗しました（{}）", out.status), str::to_string))
        } else {
            Ok(v)
        }
    }

    pub fn get(&self, path: &str) -> Result<Value, String> {
        self.call("GET", path, None)
    }

    /// 型のある操作を呼ぶ。changes（変える操作）は、終わる途中なら断られる
    fn run<T>(&self, label: &str, changes: bool, f: impl FnOnce(&App) -> Result<T, ApiError>) -> Result<T, String> {
        server::run(&self.app, label, changes, f)
    }

    // ---------- 設定 ----------

    pub fn settings(&self) -> Result<Settings, String> {
        self.run("設定を読む", false, owned_app::settings::current)
    }

    /// 設定を変えて保存する。答えは保存したあとの設定
    pub fn update_settings(&self, p: &SettingsPatch) -> Result<Settings, String> {
        self.run("設定を保存する", true, |app| owned_app::settings::update(app, p))
    }

    /// この PC のブラウザのブックマーク
    pub fn browser_bookmarks(&self) -> Result<Vec<BrowserBookmarks>, String> {
        self.run("ブラウザのブックマークを探す", false, |_| {
            Ok(owned_app::settings::find_browser_bookmarks())
        })
    }

    /// ブラウザのブックマークのファイルの中のフォルダ
    pub fn bookmark_folders(&self, source: &str) -> Result<Vec<String>, String> {
        self.run("ブックマークのフォルダを読む", false, |_| {
            owned_app::settings::bookmark_folders(source)
        })
    }

    // ---------- 新しい版の知らせ ----------

    pub fn version_status(&self) -> Result<View, String> {
        self.run("新しい版の知らせを読む", false, owned_app::version_check::status)
    }

    pub fn version_act(&self, a: &Action) -> Result<View, String> {
        self.run("新しい版の知らせを書く", true, |app| {
            owned_app::version_check::act(app, a)
        })
    }

    // ---------- ライブラリ ----------

    pub fn library(&self) -> Result<LibraryView, String> {
        self.run("ライブラリを読む", false, owned_app::library::view)
    }

    /// 作品（key）の印とメモを書く
    pub fn save_note(&self, key: &str, mark: &str, memo: &str) -> Result<(), String> {
        self.run("印とメモを書く", true, |app| {
            owned_app::library::save_note(app, key, mark, memo)
        })
    }

    /// 作品を起動する。exe は選んだもの（空なら覚えたもの・1 つだけのもの）
    pub fn launch(&self, path: &str, exe: &str) -> Result<Launch, String> {
        self.run("作品を起動する", true, |app| owned_app::library::launch(app, path, exe))
    }

    /// ゲームフォルダの中のものをエクスプローラーで開く
    pub fn open_folder(&self, path: &str) -> Result<(), String> {
        self.run("フォルダを開く", true, |app| owned_app::updates::open_folder(app, path))
    }

    /// 作品を集め直す裏の処理を始める。答えは処理の id
    pub fn start_collect(&self) -> Result<String, String> {
        self.run("作品を集める", true, owned_app::library::start_collect)
    }

    /// 表紙を取る裏の処理を始める。答えは処理の id
    pub fn start_covers(&self) -> Result<String, String> {
        self.run("表紙を取る", true, owned_app::library::start_covers)
    }

    // ---------- 更新 ----------

    pub fn updates(&self) -> Result<UpdatesView, String> {
        self.run("更新を読む", false, owned_app::updates::view)
    }

    /// 持っている作品を集める裏の処理を始める（終わったら AS Patch Finder に渡す URL ができる）。答えは処理の id
    pub fn start_check(&self) -> Result<String, String> {
        self.run("AS で更新を調べる", true, owned_app::updates::start_check)
    }

    /// AS Patch Finder で保存した結果（TSV の中身）を読み込む。答えは作品の数
    pub fn import_tsv(&self, text: &str) -> Result<usize, String> {
        self.run("AS の結果を読み込む", true, |app| owned_app::updates::import_tsv(app, text))
    }

    /// フォルダ名の版を直したときの名前（変えない）
    pub fn preview_rename(&self, code: &str, version: &str) -> Result<NamePreview, String> {
        self.run("フォルダ名の版を下見する", true, |app| {
            owned_app::updates::preview_rename(app, code, version)
        })
    }

    /// フォルダ名の版を直す
    pub fn rename_version(&self, code: &str, version: &str) -> Result<Renamed, String> {
        self.run("フォルダ名の版を直す", true, |app| {
            owned_app::updates::rename_version(app, code, version)
        })
    }

    /// フォルダ名を変えた記録で元に戻す
    pub fn undo_rename(&self, log: &str) -> Result<Undone, String> {
        self.run("フォルダ名を戻す", true, |app| owned_app::updates::undo_rename(app, log))
    }

    /// 新しい版を取り込んだら何が起きるか（変えない）
    pub fn preview_new_version(&self, nv: &NewVersion) -> Result<NewVersionPreview, String> {
        self.run("新しい版の取り込みを下見する", true, |app| {
            owned_app::import::preview_new_version(app, nv)
        })
    }

    /// 新しい版を取り込む裏の処理を始める。答えは処理の id
    pub fn start_new_version(&self, nv: &NewVersion, choice: ImportChoice) -> Result<String, String> {
        self.run("新しい版を取り込む", true, |app| {
            owned_app::import::start_new_version(app, nv, choice)
        })
    }

    /// セーブの退避先をエクスプローラーで開く
    pub fn open_save_backups(&self, dir: &str) -> Result<(), String> {
        self.run("退避先を開く", true, |app| owned_app::tools::open_save_backups(app, dir))
    }

    // ---------- 裏の処理 ----------

    /// 裏の処理の様子
    pub fn job_status(&self, id: &str) -> Result<JobView, String> {
        self.run("裏の処理の様子を見る", false, |app| {
            owned_app::server::job_status(app, id)
        })?
        .ok_or_else(|| "その処理はありません".to_string())
    }

    /// 裏の処理に「やめる」を頼む（終わっていれば何もしない）
    pub fn job_cancel(&self, id: &str) -> Result<bool, String> {
        self.run("裏の処理をやめる", false, |app| owned_app::server::job_cancel(app, id))
    }

    // ---------- 選ぶ窓 ----------

    /// フォルダを選ぶ窓。答えは選んだフォルダ（やめたら None）
    pub fn pick_folder(&self, title: &str) -> Result<Option<String>, String> {
        self.run("フォルダを選ぶ", true, |app| owned_app::shell::pick_folder(app, title))
    }

    /// ファイルを選ぶ窓。答えは選んだファイル（やめたら None）
    pub fn pick_file(&self, title: &str, kind: FileKind) -> Result<Option<String>, String> {
        self.run("ファイルを選ぶ", true, |app| owned_app::shell::pick_file(app, title, kind))
    }
}

/// AS のページを Edge で開く（AS Patch Finder は Edge の拡張機能）。Edge で開けなければ、ふだんのブラウザで開く
pub fn open_in_edge(url: String) {
    std::thread::spawn(move || {
        if !owned_app::winsys::shell_open("msedge.exe", Some(&url)) {
            owned_app::winsys::shell_open(&url, None);
        }
    });
}

/// ふだんのブラウザで開く（Release のページなど）
pub fn open_url(url: String) {
    std::thread::spawn(move || {
        owned_app::winsys::shell_open(&url, None);
    });
}

/// GitHub に最新の Release を尋ね、結果を書く。答えは新しい知らせの状態。
/// 尋ねる間（最大 15 秒）はほかの操作を止めないよう、尋ねるのは操作の外で行う。裏のスレッドから呼ぶ
pub fn check_version_now(api: &Api) -> Result<View, String> {
    api.version_act(&Action::record(owned_app::version_check::fetch_latest()))
}

/// URL の ?a=b の値にする（%XX にする）
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_like_encode_uri_component() {
        assert_eq!(encode("C:\\a b\\Bookmarks"), "C%3A%5Ca%20b%5CBookmarks");
        assert_eq!(encode("日"), "%E6%97%A5");
        assert_eq!(encode("a-_.~"), "a-_.~");
    }
}
