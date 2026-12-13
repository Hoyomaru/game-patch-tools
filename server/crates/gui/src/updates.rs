// 「更新」の画面（web/pages/updates.js と同じ中身）：持っている作品のうち、AS に手元より新しい版があるもの。
// AS で調べる・結果が届くのを待つ・TSV を読み込む・フォルダ名の版を直す／戻す・新しい版を取り込む。
// web 版との違い：
// - AS のページは Edge で開く（この画面はブラウザではないので。AS Patch Finder は Edge の拡張機能）
// - TSV は選ぶ窓で選ぶ
// - 知らせ（web のトーストと帯）は、画面の上に並べて出す
// - 一覧は全部描く（「残りも表示」はない。新しい版がある作品は多くても数百）

use crate::api::Api;
use crate::job::{self, CANCELLED, Job, JobPage};
use crate::library::Navigate;
use crate::library_model::{dlsite_url, safe_url, text, ver_text, when_text};
use crate::ui;
use crate::updates_model::{self as m, Data, Old, Row, View};
use chrono::Local;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};
use std::time::Duration;

/// AS で調べている途中に、結果が届いたかを見に行く間（web と同じ）
const POLL: Duration = Duration::from_secs(5);
/// 版を打ち込んでから下見するまでの間（web と同じ）
const PREVIEW_WAIT: Duration = Duration::from_millis(300);

/// 開いた行の下に出す欄
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// 場所・版・リンク
    Detail,
    /// フォルダ名の版を書き換える
    Edit,
    /// 新しい版を取り込む
    Import,
}

/// 新しい版を取り込む欄で選んだもの
struct Imp {
    /// アーカイブか、展開したフォルダ（空：まだ選んでいない）
    source: String,
    old: Old,
    /// うまくいったら、落としたアーカイブをごみ箱へ送る
    archive_recycle: bool,
    /// 古い版を消すと元に戻せないことを確かめた
    hard: bool,
}

impl Imp {
    fn new() -> Imp {
        Imp {
            source: String::new(),
            old: Old::Recycle,
            archive_recycle: false,
            hard: false,
        }
    }
}

enum Shown {
    /// 下見できない理由（版が空など）
    Hint(String),
    Error(String),
    /// サーバーの下見の答え
    Ok(Value),
}

/// 下見の結果。key（下見した版・選んだもの）が今と違えば、決めるボタンは押せない
struct Preview {
    key: String,
    shown: Shown,
}

/// 新しい版を取り込んだあとの知らせ
struct Imported {
    lines: Vec<String>,
    warn: bool,
    new_path: String,
    backup_dir: String,
}

pub struct UpdatesPage {
    api: Api,
    data: Option<Data>,
    load_error: Option<String>,
    /// 絞り込んで並べた行（data.rows の番号）
    rows: Vec<usize>,
    search: Entity<InputState>,
    /// 版の欄（書き換える欄と取り込む欄で使う）
    version: Entity<InputState>,
    /// 開いている行の code と、その下に出す欄
    open: Option<String>,
    mode: Mode,
    imp: Imp,
    /// 下見の番号（打ち込むたびに増やし、古い下見の答えを捨てる）
    seq: u64,
    preview: Option<Preview>,
    /// 名前を変える・取り込むで失敗したときの文（開いた欄の中に出す）
    row_error: Option<String>,
    renaming: bool,
    job: Option<Job>,
    /// トーストに当たる知らせ（文, うまくいったか）
    status: Option<(String, bool)>,
    /// AS の結果を待っている・届いた・調べ終わった、の帯
    waiting: Option<String>,
    /// AS のページ（Edge で開けなかったとき、もう一度開くため）
    as_url: Option<String>,
    imported: Option<Imported>,
    polling: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Navigate> for UpdatesPage {}

impl JobPage for UpdatesPage {
    fn api(&self) -> &Api {
        &self.api
    }
    fn job(&mut self) -> &mut Option<Job> {
        &mut self.job
    }
}

/// 下見の答えから：古い版をごみ箱へ送れないのに、送る（消す）を選んでいる
fn need_hard(p: &Value, old: Old) -> bool {
    old == Old::Recycle && !p["oldCanRecycle"].as_bool().unwrap_or(false)
}

/// AS のページを Edge で開く（AS Patch Finder は Edge の拡張機能）。Edge で開けなければ、ふだんのブラウザで開く
fn open_in_edge(url: String) {
    std::thread::spawn(move || {
        if !owned_app::winsys::shell_open("msedge.exe", Some(&url)) {
            owned_app::winsys::shell_open(&url, None);
        }
    });
}

impl UpdatesPage {
    pub fn new(api: Api, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("作品名・RJ 番号・フォルダ名で絞り込む"));
        let version = cx.new(|cx| InputState::new(window, cx).placeholder("v1.10 / 2023-11-13 など"));
        let subs = vec![
            cx.subscribe_in(&search, window, |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.refresh_rows(cx);
                }
            }),
            cx.subscribe_in(&version, window, |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => this.schedule_preview(true, window, cx),
                InputEvent::PressEnter { .. } if this.mode == Mode::Edit => this.rename(window, cx),
                _ => {}
            }),
        ];
        let mut page = UpdatesPage {
            api,
            data: None,
            load_error: None,
            rows: Vec::new(),
            search,
            version,
            open: None,
            mode: Mode::Detail,
            imp: Imp::new(),
            seq: 0,
            preview: None,
            row_error: None,
            renaming: false,
            job: None,
            status: None,
            waiting: None,
            as_url: None,
            imported: None,
            polling: false,
            _subs: subs,
        };
        page.load(window, cx);
        page
    }

    // ---------- 読む ----------

    /// 読み直す（画面を開いたとき・変えたあと）
    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_error = None;
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_executor().spawn(async move { api.get("/api/updates") }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(v) => {
                        this.set_data(Data::from_value(&v), cx);
                        // AS で調べている途中なら（別の画面から戻ってきたときも）、届くのを待ち続ける
                        this.poll(window, cx);
                    }
                    Err(e) => this.load_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_data(&mut self, d: Data, cx: &mut Context<Self>) {
        // 開いていた行がなくなったら閉じる
        if let Some(code) = &self.open
            && !d.rows.iter().any(|r| r.code == *code)
        {
            self.close_row();
        }
        self.data = Some(d);
        self.refresh_rows(cx);
    }

    fn refresh_rows(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        let text = self.search.read(cx).value().to_string();
        self.rows = m::shown_rows(&d.rows, &text);
        cx.notify();
    }

    fn row(&self, code: &str) -> Option<&Row> {
        self.data.as_ref()?.rows.iter().find(|r| r.code == code)
    }

    /// 調べている途中は、結果が届くのを待つ。サーバーが「調べ終わった」と言うまで続ける（サーバーは 24 時間で途中扱いをやめる）。
    /// 版を入れている・取り込みを選んでいる途中は、描き直さずに次に回す
    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.polling || !self.data.as_ref().is_some_and(|d| d.checking) {
            return;
        }
        self.polling = true;
        let mut last = self.data.as_ref().and_then(|d| d.received_at);
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let Ok(busy) = this.update(cx, |this, _| this.mode != Mode::Detail) else {
                    break;
                };
                if busy {
                    continue;
                }
                let a = api.clone();
                let Ok(v) = cx.background_executor().spawn(async move { a.get("/api/updates") }).await else {
                    continue;
                };
                let d = Data::from_value(&v);
                let changed = d.received_at.is_some() && d.received_at != last;
                if changed {
                    last = d.received_at;
                }
                let stop = this.update(cx, |this, cx| {
                    let now = Local::now().naive_local();
                    let checking = d.checking;
                    if !checking {
                        this.polling = false;
                        this.waiting = d.done.then(|| {
                            format!(
                                "調べ終わりました（{}）。新しい版がある作品は {} です。",
                                when_text(d.done_at, now),
                                d.todo()
                            )
                        });
                    } else if changed {
                        this.waiting = Some(format!(
                            "AS から結果が届きました（{}）。検索が続いている間は、届くたびに新しくなります。",
                            when_text(d.received_at, now)
                        ));
                    }
                    if changed || !checking {
                        this.set_data(d, cx);
                    }
                    !checking
                });
                if !matches!(stop, Ok(false)) {
                    break;
                }
            }
        })
        .detach();
    }

    // ---------- AS で調べる・TSV ----------

    fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.status = None;
        job::start(
            self,
            "/api/updates/check",
            json!({}),
            "ゲームフォルダを調べています…",
            window,
            cx,
            |this, r, window, cx| {
                match r {
                    Ok(v) => {
                        let head = format!(
                            "持っている {} 作品（フォルダ名に版があるもの {} 作品）を AS Patch Finder に渡しました。",
                            v["ownedCount"].as_i64().unwrap_or(0),
                            v["withVersion"].as_i64().unwrap_or(0)
                        );
                        this.as_url = safe_url(&text(&v["url"]));
                        if let Some(url) = this.as_url.clone()
                            && !this.api.app().args.no_browser
                        {
                            open_in_edge(url);
                        }
                        this.waiting = Some(format!(
                            "{head}\nEdge で開いた AS のページで「開始」を押してください。検索が進むと、結果がここに届きます。"
                        ));
                    }
                    Err(e) => this.status = Some((e, false)),
                }
                this.load(window, cx);
            },
        );
    }

    /// AS から直接届かなかったときに、AS Patch Finder で保存した結果（TSV）を読み込む
    fn read_tsv(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let picked = api.call(
                        "POST",
                        "/api/pick-file",
                        Some(&json!({ "title": "AS Patch Finder で保存した結果（TSV）を選ぶ" })),
                    )?;
                    let Some(path) = picked["path"].as_str().filter(|p| !p.is_empty()) else {
                        return Ok(None);
                    };
                    let bytes = std::fs::read(path).map_err(|e| format!("読めません: {e}"))?;
                    let text = String::from_utf8_lossy(&bytes);
                    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
                    let res = api.call("POST", "/api/updates/import", Some(&json!({ "text": text })))?;
                    let name = std::path::Path::new(path)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    Ok::<_, String>(Some((name, res["count"].as_i64().unwrap_or(0))))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(Some((name, n))) => {
                        this.status = Some((format!("{name} を読み込みました（{n} 作品）。"), true));
                        this.load(window, cx);
                    }
                    Ok(None) => {}
                    Err(e) => this.status = Some((e, false)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---------- 行を開く ----------

    fn close_row(&mut self) {
        self.open = None;
        self.mode = Mode::Detail;
        self.preview = None;
        self.row_error = None;
        self.seq += 1;
    }

    fn toggle(&mut self, code: String, cx: &mut Context<Self>) {
        let was = self.open.as_deref() == Some(code.as_str());
        self.close_row();
        if !was {
            self.open = Some(code);
        }
        cx.notify();
    }

    fn open_mode(&mut self, code: String, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let suggested = self.row(&code).map(|r| r.suggested.clone()).unwrap_or_default();
        self.close_row();
        self.open = Some(code);
        self.mode = mode;
        self.imp = Imp::new();
        self.version.update(cx, |st, cx| {
            st.set_value(suggested, window, cx);
            st.focus(window, cx);
        });
        self.schedule_preview(false, window, cx);
    }

    // ---------- 下見 ----------

    /// 今の選び方の key（下見した選び方と比べる）
    fn preview_key(&self, cx: &App) -> String {
        let version = self.version.read(cx).value().to_string();
        match self.mode {
            Mode::Import => format!("{}\n{version}", self.imp.source),
            _ => version,
        }
    }

    /// 下見し直す（wait：打ち込んでいる途中なら、少し待ってから）。下見が済むまで、決めるボタンは押せない
    fn schedule_preview(&mut self, wait: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.seq += 1;
        let seq = self.seq;
        self.preview = None;
        self.row_error = None;
        cx.notify();
        let Some(code) = self.open.clone() else { return };
        let version = self.version.read(cx).value().to_string();
        let key = self.preview_key(cx);
        let (path, body) = match self.mode {
            Mode::Detail => return,
            Mode::Edit => ("/api/updates/preview", json!({ "code": code, "version": version })),
            Mode::Import if self.imp.source.is_empty() => return,
            Mode::Import => (
                "/api/updates/new-version/preview",
                json!({ "code": code, "source": self.imp.source, "version": version }),
            ),
        };
        if version.trim().is_empty() {
            self.preview = Some(Preview {
                key,
                shown: Shown::Hint("新しい版を入れてください。".into()),
            });
            return;
        }
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            if wait {
                cx.background_executor().timer(PREVIEW_WAIT).await;
                if this.update(cx, |this, _| this.seq != seq).unwrap_or(true) {
                    return;
                }
            }
            let r = cx
                .background_executor()
                .spawn(async move { api.call("POST", path, Some(&body)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.seq != seq {
                    return;
                }
                if let Ok(p) = &r
                    && !need_hard(p, this.imp.old)
                {
                    this.imp.hard = false;
                }
                this.preview = Some(Preview {
                    key,
                    shown: match r {
                        Ok(v) => Shown::Ok(v),
                        Err(e) => Shown::Error(e),
                    },
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// 下見が今の選び方で済んでいて、決めてよいか
    fn ready(&self, cx: &App) -> Option<&Value> {
        let p = self.preview.as_ref().filter(|p| p.key == self.preview_key(cx))?;
        let Shown::Ok(v) = &p.shown else { return None };
        (self.mode != Mode::Import || !need_hard(v, self.imp.old) || self.imp.hard).then_some(v)
    }

    // ---------- 版を直す・戻す ----------

    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming || self.mode != Mode::Edit {
            return;
        }
        // 下見した版と今の欄が違えば、名前は変えずに下見し直す
        if self.ready(cx).is_none() {
            self.schedule_preview(false, window, cx);
            return;
        }
        let Some(code) = self.open.clone() else { return };
        let version = self.version.read(cx).value().to_string();
        self.renaming = true;
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let body = json!({ "code": code, "version": version });
            let r = cx
                .background_executor()
                .spawn(async move { api.call("POST", "/api/updates/rename", Some(&body)) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.renaming = false;
                match r {
                    Ok(v) => {
                        this.mode = Mode::Detail;
                        this.preview = None;
                        this.status = Some((format!("名前を変えました：{}", text(&v["newName"])), true));
                        this.load(window, cx);
                    }
                    Err(e) => this.row_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn undo(&mut self, log: String, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { api.call("POST", "/api/updates/undo", Some(&json!({ "log": log }))) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.status = Some(match r {
                    Ok(v) if v["done"].as_bool() == Some(true) => ("名前を元に戻しました。".into(), true),
                    Ok(v) => {
                        let why: Vec<String> = v["skipped"]
                            .as_array()
                            .map(|a| a.iter().map(|x| text(&x["reason"])).collect())
                            .unwrap_or_default();
                        let why = if why.is_empty() {
                            "理由が分かりません".into()
                        } else {
                            why.join("、")
                        };
                        (format!("戻せませんでした：{why}"), false)
                    }
                    Err(e) => (e, false),
                });
                this.load(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    // ---------- 新しい版を取り込む ----------

    fn pick_source(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    if folder {
                        api.call(
                            "POST",
                            "/api/pick-folder",
                            Some(&json!({ "title": "新しい版を展開したフォルダを選ぶ" })),
                        )
                    } else {
                        api.call(
                            "POST",
                            "/api/pick-file",
                            Some(&json!({ "title": "新しい版のアーカイブを選ぶ", "kind": "archive" })),
                        )
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(v) => {
                        if let Some(p) = v["path"].as_str().filter(|p| !p.is_empty()) {
                            this.imp.source = p.to_string();
                            this.schedule_preview(false, window, cx);
                        }
                    }
                    Err(e) => this.row_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_old(&mut self, old: Old, cx: &mut Context<Self>) {
        self.imp.old = old;
        if let Some(Preview { shown: Shown::Ok(p), .. }) = &self.preview
            && !need_hard(p, old)
        {
            self.imp.hard = false;
        }
        cx.notify();
    }

    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ready(cx).is_none() {
            self.schedule_preview(false, window, cx);
            return;
        }
        let Some(code) = self.open.clone() else { return };
        let body = json!({
            "code": code, "source": self.imp.source, "version": self.version.read(cx).value().to_string(),
            "old": self.imp.old.value(), "archive": if self.imp.archive_recycle { "recycle" } else { "keep" },
            "hard": if self.imp.hard { "yes" } else { "no" },
        });
        self.row_error = None;
        self.status = None;
        job::start(
            self,
            "/api/updates/new-version",
            body,
            "新しい版を取り込んでいます…",
            window,
            cx,
            |this, r, window, cx| match r {
                Ok(res) => {
                    let notes = res["notes"].as_array().is_some_and(|a| !a.is_empty());
                    this.imported = Some(Imported {
                        lines: m::import_result_lines(&res),
                        warn: notes,
                        new_path: text(&res["newPath"]),
                        backup_dir: text(&res["saveBackupDir"]),
                    });
                    this.mode = Mode::Detail;
                    this.preview = None;
                    this.load(window, cx);
                }
                Err(e) if e == CANCELLED => this.status = Some(("やめました。古い版はそのままです。".into(), true)),
                Err(e) => this.row_error = Some(e),
            },
        );
    }

    // ---------- フォルダを開く ----------

    fn post_quiet(&mut self, path: &'static str, body: Value, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { api.call("POST", path, Some(&body)) })
                .await;
            if let Err(e) = r {
                let _ = this.update(cx, |this, cx| {
                    this.status = Some((e, false));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_folder(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.post_quiet("/api/open-folder", json!({ "path": path }), window, cx);
    }

    // ---------- 描く ----------

    fn head(&self, d: &Data, view: View, cx: &mut Context<Self>) -> Div {
        let title = if matches!(view, View::List | View::Nothing) {
            format!("新しい版がある作品 {}", d.todo())
        } else {
            "更新".into()
        };
        let now = Local::now().naive_local();
        let mut meta = Vec::new();
        if d.received_at.is_some() {
            meta.push(format!("AS で調べた {}", when_text(d.received_at, now)));
        }
        if d.owned_count > 0 {
            meta.push(format!("持っている作品 {}", d.owned_count));
        }
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(ui::page_head(title, meta.join("　・　")))
            .child(div().flex_1())
            .when(view == View::List, |h| h.child(div().w(px(260.)).child(Input::new(&self.search))))
            .child(self.check_button("check", cx))
    }

    fn check_button(&self, id: &'static str, cx: &mut Context<Self>) -> Button {
        Button::new(id)
            .label("AS で更新を調べる")
            .primary()
            .disabled(self.job.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.check(window, cx)))
    }

    fn tsv_button(&self, id: &'static str, label: &'static str, cx: &mut Context<Self>) -> Button {
        Button::new(id)
            .label(label)
            .xsmall()
            .ghost()
            .on_click(cx.listener(|this, _, window, cx| this.read_tsv(window, cx)))
    }

    /// AS の結果を待っている帯・飛ばしたフォルダ・取り込んだあとの知らせ
    fn notices(&self, d: &Data, cx: &mut Context<Self>) -> Vec<Div> {
        let mut out = Vec::new();
        if let Some(w) = &self.waiting {
            out.push(
                ui::notice(w.clone(), false).when_some(self.as_url.clone().filter(|_| d.checking), |n, url| {
                    n.child(
                        div().mt_1().child(
                            Button::new("open-as")
                                .label("AS のページをもう一度開く")
                                .xsmall()
                                .on_click(cx.listener(move |_, _, _, _| open_in_edge(url.clone()))),
                        ),
                    )
                }),
            );
        }
        let skipped = m::skipped_dirs_text(&d.missing_dirs, &d.unreadable_dirs);
        if !skipped.is_empty() {
            out.push(ui::notice(skipped, true));
        }
        if let Some(im) = &self.imported {
            let new_path = im.new_path.clone();
            let dir = im.backup_dir.clone();
            out.push(
                ui::notice(im.lines.join("\n"), im.warn).child(
                    ui::buttons()
                        .mt_1()
                        .when(!new_path.is_empty(), |b| {
                            b.child(
                                Button::new("open-new")
                                    .label("新しい版を開く")
                                    .xsmall()
                                    .on_click(cx.listener(move |this, _, window, cx| this.open_folder(new_path.clone(), window, cx))),
                            )
                        })
                        .when(!dir.is_empty(), |b| {
                            b.child(Button::new("open-backup").label("退避先を開く").xsmall().on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.post_quiet("/api/save-backups/open-folder", json!({ "dir": dir }), window, cx)
                                },
                            )))
                        })
                        .child(
                            Button::new("imported-close")
                                .label("閉じる")
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.imported = None;
                                    cx.notify();
                                })),
                        ),
                ),
            );
        }
        out
    }

    fn empty_box() -> Div {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(ui::line())
    }

    fn start_state(&self, cx: &mut Context<Self>) -> Div {
        Self::empty_box()
            .child(ui::help(
                "「AS で更新を調べる」を押すと、ゲームフォルダから持っている作品を集めて AS Patch Finder に渡し、AS で新しい版を探します。結果は自動でここに届きます。",
            ))
            .child(div().child(self.check_button("check-empty", cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(ui::faint("AS Patch Finder で保存した結果のファイルがあれば"))
                    .child(self.tsv_button("tsv-empty", "TSV を読み込む", cx))
                    .child(ui::faint("こともできます。")),
            )
    }

    fn need_owned_state(&self, cx: &mut Context<Self>) -> Div {
        Self::empty_box()
            .child(ui::help(
                "AS の結果はありますが、手元の持っている作品をまだ集めていません。「AS で更新を調べる」を押すと、ゲームフォルダを調べて新しい版がある作品を出します。",
            ))
            .child(div().child(self.check_button("check-owned", cx)))
    }

    fn tsv_footer(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(ui::faint("AS から結果が届かないときは、AS Patch Finder で保存した結果を"))
            .child(self.tsv_button("tsv-footer", "TSV で読み込めます", cx))
    }

    // ---------- 一覧 ----------

    fn table_head() -> Div {
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(ui::line_strong())
            .text_size(px(12.))
            .text_color(ui::muted())
            .font_weight(FontWeight::SEMIBOLD)
            .child(div().flex_1().child("作品"))
            .child(div().w(px(200.)).flex_none().child("手元 → AS の最新"))
            .child(div().w(px(300.)).flex_none())
    }

    fn row_line(&self, i: usize, r: &Row, cx: &mut Context<Self>) -> Div {
        let is_open = self.open.as_deref() == Some(r.code.as_str());
        let code = r.code.clone();
        let mut actions = div()
            .w(px(300.))
            .flex_none()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap_1();
        if r.fixed {
            actions = actions.child(ui::tag("直した", Some(ui::ok_soft()), ui::ok_color(), None, true));
            if !r.undo_log.is_empty() {
                let log = r.undo_log.clone();
                actions = actions.child(
                    Button::new(("undo", i))
                        .label("戻す")
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| this.undo(log.clone(), window, cx))),
                );
            }
        } else {
            if let Some(url) = safe_url(&r.url) {
                actions = actions.child(
                    Button::new(("thread", i))
                        .label("スレッド")
                        .small()
                        .ghost()
                        .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
                );
            }
            let (c1, c2) = (code.clone(), code.clone());
            actions = actions
                .child(
                    Button::new(("import", i))
                        .label("取り込む…")
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| this.open_mode(c1.clone(), Mode::Import, window, cx))),
                )
                .child(
                    Button::new(("fix", i))
                        .label(m::fix_label(&r.suggested))
                        .small()
                        .primary()
                        .on_click(cx.listener(move |this, _, window, cx| this.open_mode(c2.clone(), Mode::Edit, window, cx))),
                );
        }
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_2()
            .border_b_1()
            .border_color(ui::line())
            .when(is_open, |d| d.bg(ui::surface2()))
            .child(
                div()
                    .id(("toggle", i))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(code.clone(), cx)))
                    .child(div().text_color(ui::faint_color()).child(if is_open { "▾" } else { "▸" }))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(r.fixed, |d| d.text_color(ui::faint_color()))
                            .child(r.label().to_string()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(ui::faint_color())
                            .child(r.code.clone()),
                    ),
            )
            .child(div().w(px(200.)).flex_none().child(m::version_arrow(
                if r.folder_ver.is_empty() { &r.local_ver } else { &r.folder_ver },
                &r.latest,
            )))
            .child(actions)
    }

    fn panel() -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .border_b_1()
            .border_color(ui::line())
            .bg(ui::surface2())
    }

    fn detail(&self, r: &Row, cx: &mut Context<Self>) -> Div {
        let path = r.path.clone();
        let code = r.code.clone();
        let dlsite = dlsite_url(&r.code);
        let route = format!("dedupe?code={}", crate::api::encode(&r.code));
        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(ui::label("場所"))
            .child(div().text_size(px(12.)).child(r.path.clone()))
            .child(
                ui::buttons()
                    .mt_1()
                    .child(
                        Button::new("d-folder")
                            .label(if r.is_archive {
                                "ファイルの場所を開く"
                            } else {
                                "フォルダを開く"
                            })
                            .small()
                            .on_click(cx.listener(move |this, _, window, cx| this.open_folder(path.clone(), window, cx))),
                    )
                    .child(
                        Button::new("d-dlsite")
                            .label("DLsite")
                            .small()
                            .ghost()
                            .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&dlsite))),
                    )
                    .when_some(safe_url(&r.url), |b, url| {
                        b.child(
                            Button::new("d-thread")
                                .label("スレッド")
                                .small()
                                .ghost()
                                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
                        )
                    }),
            );
        let folder_ver = ver_text(&r.folder_ver);
        let right =
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(ui::label("版"))
                .child(format!(
                    "フォルダ名 {}　・　AS の最新 {}",
                    if folder_ver.is_empty() { "なし".into() } else { folder_ver },
                    if r.latest.is_empty() { "不明" } else { r.latest.as_str() }
                ))
                .map(|d| {
                    if r.fixed {
                        d.child(ui::faint("フォルダ名の版は AS の最新と同じです。"))
                    } else {
                        // 直した作品（フォルダ名がもう AS の最新）は取り込むものがない
                        d.child(div().mt_2().child(ui::label("新しい版を落としたら")))
                            .child(div().child(
                                Button::new("d-import").label("新しい版を取り込む…").small().primary().on_click(
                                    cx.listener(move |this, _, window, cx| this.open_mode(code.clone(), Mode::Import, window, cx)),
                                ),
                            ))
                            .child(ui::faint(
                                "展開・セーブの引き継ぎ・古い版の片付け・フォルダ名の版をまとめて行います。",
                            ))
                    }
                })
                .child(div().mt_2().child(ui::label("自分で展開して片付けるとき")))
                .child(
                    ui::buttons()
                        .child(
                            Button::new("d-dedupe")
                                .label("古いほうを片付ける…")
                                .small()
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Navigate(route.clone())))),
                        )
                        .child(
                            Button::new("d-rename")
                                .label("新しいほうの名前をそろえる…")
                                .small()
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate("rename".into())))),
                        ),
                );
        Self::panel().child(div().flex().gap_6().child(left).child(right))
    }

    /// 下見の答え（または理由）を出す
    fn preview_lines(&self, ok: impl Fn(&Value) -> Vec<Div>) -> Vec<Div> {
        match self.preview.as_ref().map(|p| &p.shown) {
            None => Vec::new(),
            Some(Shown::Hint(t)) => vec![ui::faint(t.clone())],
            Some(Shown::Error(e)) => vec![ui::error_text(e.clone())],
            Some(Shown::Ok(v)) => ok(v),
        }
    }

    fn close_button(id: &'static str, cx: &mut Context<Self>) -> Button {
        Button::new(id).label("やめる").small().on_click(cx.listener(|this, _, _, cx| {
            this.mode = Mode::Detail;
            this.preview = None;
            this.row_error = None;
            this.seq += 1;
            cx.notify();
        }))
    }

    fn editor(&self, cx: &mut Context<Self>) -> Div {
        let ready = self.ready(cx).is_some() && !self.renaming;
        Self::panel()
            .child(ui::label("フォルダ名の版を書き換える"))
            .child(div().w(px(220.)).child(Input::new(&self.version)))
            .children(self.preview_lines(|p| {
                vec![
                    ui::faint(text(&p["oldName"])),
                    div().child(format!("↓ {}", text(&p["newName"]))).font_weight(FontWeight::SEMIBOLD),
                ]
            }))
            .child(
                ui::buttons()
                    .child(
                        Button::new("e-ok")
                            .label("名前を変える")
                            .small()
                            .primary()
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, window, cx| this.rename(window, cx))),
                    )
                    .child(Self::close_button("e-cancel", cx)),
            )
            .when_some(self.row_error.clone(), |d, e| d.child(ui::error_text(e)))
            .child(ui::faint(
                "名前を変えたあとも、この画面の「戻す」で元に戻せます。ゲームを起動中だと変えられません。",
            ))
    }

    fn importer(&self, cx: &mut Context<Self>) -> Div {
        let imp = &self.imp;
        let ready = self.ready(cx).is_some() && self.job.is_none();
        let shown = match &self.preview {
            Some(Preview { shown: Shown::Ok(p), key }) if *key == self.preview_key(cx) => Some(p),
            _ => None,
        };
        let is_archive = shown.is_some_and(|p| p["sourceIsArchive"].as_bool().unwrap_or(false));
        let hard_needed = shown.is_some_and(|p| need_hard(p, imp.old));
        let (old, archive) = (imp.old, imp.archive_recycle);
        Self::panel()
            .child(ui::label("新しい版を取り込む"))
            .child(
                ui::buttons()
                    .child(
                        Button::new("i-archive")
                            .label("アーカイブを選ぶ…")
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.pick_source(false, window, cx))),
                    )
                    .child(
                        Button::new("i-folder")
                            .label("展開したフォルダを選ぶ…")
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.pick_source(true, window, cx))),
                    ),
            )
            .child(if imp.source.is_empty() {
                ui::faint("まだ選んでいません（zip・7z・rar のアーカイブか、展開したフォルダ）")
            } else {
                div().text_size(px(12.)).child(imp.source.clone())
            })
            .child(ui::label("新しい版（フォルダ名に入れる版）"))
            .child(div().w(px(220.)).child(Input::new(&self.version)))
            .child(ui::label("古い版"))
            .child(
                Radio::new("i-old-recycle")
                    .label("ごみ箱へ送る（セーブは退避してから、新しい版へ写す）")
                    .checked(imp.old == Old::Recycle)
                    .on_click(cx.listener(|this, _: &bool, _, cx| this.set_old(Old::Recycle, cx))),
            )
            .child(
                Radio::new("i-old-keep")
                    .label("残す（新しい版へセーブを写すだけ）")
                    .checked(imp.old == Old::Keep)
                    .on_click(cx.listener(|this, _: &bool, _, cx| this.set_old(Old::Keep, cx))),
            )
            .when(is_archive, |d| {
                d.child(
                    Checkbox::new("i-archive-recycle")
                        .label("うまくいったら、落としたアーカイブをごみ箱へ送る")
                        .checked(imp.archive_recycle)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            this.imp.archive_recycle = *on;
                            cx.notify();
                        })),
                )
            })
            .when(hard_needed, |d| {
                d.child(
                    div().text_color(ui::warn()).child(
                        Checkbox::new("i-hard")
                            .label("古い版を消すと元に戻せないことを確かめました")
                            .checked(imp.hard)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.imp.hard = *on;
                                cx.notify();
                            })),
                    ),
                )
            })
            .when(!imp.source.is_empty(), |d| {
                d.children(self.preview_lines(|p| {
                    m::import_plan_lines(p, old, archive).into_iter().map(|t| div().child(t)).collect()
                }))
            })
            .child(
                ui::buttons()
                    .child(
                        Button::new("i-ok")
                            .label("取り込む")
                            .small()
                            .primary()
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, window, cx| this.import(window, cx))),
                    )
                    .child(Self::close_button("i-cancel", cx)),
            )
            .when_some(self.row_error.clone(), |d, e| d.child(ui::error_text(e)))
            .child(ui::faint(
                "zip は追加のインストールなしで展開できます。7z・rar は 7-Zip か NanaZip が入っていればそれを使い、なければ Windows に入っている機能で試します（♥ などを含む名前は 7-Zip か NanaZip が要ります）。パスワード付きのアーカイブや分割したアーカイブは、ほかのツールで展開してから「展開したフォルダを選ぶ」で選んでください。展開している間は「やめる」で止められます（古い版には触りません）。",
            ))
    }

    fn table(&self, d: &Data, cx: &mut Context<Self>) -> Div {
        if d.rows.is_empty() {
            return Self::empty_box().child(ui::help("手元より新しい版がある作品はありません。"));
        }
        if self.rows.is_empty() {
            let q = self.search.read(cx).value().to_string();
            return Self::empty_box().child(ui::help(format!("「{}」に当てはまる作品はありません。", q.trim())));
        }
        let mut list = div().flex().flex_col().child(Self::table_head());
        for &ix in &self.rows {
            let r = &d.rows[ix];
            list = list.child(self.row_line(ix, r, cx));
            if self.open.as_deref() == Some(r.code.as_str()) {
                list = list.child(match self.mode {
                    Mode::Detail => self.detail(r, cx),
                    Mode::Edit => self.editor(cx),
                    Mode::Import => self.importer(cx),
                });
            }
        }
        list
    }
}

impl Render for UpdatesPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().flex().flex_col().gap_3();
        let Some(d) = self.data.as_ref() else {
            return root
                .child(ui::page_head("更新", ""))
                .map(|r| match &self.load_error {
                    Some(e) => r.child(ui::error_text(e.clone())).child(
                        div().child(
                            Button::new("reload")
                                .label("読み直す")
                                .on_click(cx.listener(|this, _, window, cx| this.load(window, cx))),
                        ),
                    ),
                    None => r.child(ui::faint("読み込んでいます…")),
                })
                .into_any_element();
        };
        let view = m::view(d);
        root.child(self.head(d, view, cx))
            .children(self.job.as_ref().map(|j| job::bar(j, cx)))
            .when_some(self.status.clone(), |r, (t, ok)| r.child(ui::status_line(t, ok)))
            .children(self.notices(d, cx))
            .map(|r| match view {
                View::Start => r.child(self.start_state(cx)),
                View::NeedOwned => r.child(self.need_owned_state(cx)),
                View::Nothing | View::List => r.child(self.table(d, cx)).child(self.tsv_footer(cx)),
            })
            .into_any_element()
    }
}
