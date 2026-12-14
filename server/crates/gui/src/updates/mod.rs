// 「更新」の画面：持っている作品のうち、AS に手元より新しい版があるもの。
// AS で調べる・結果が届くのを待つ・TSV を読み込む・フォルダ名の版を直す／戻す・新しい版を取り込む。
// web 版との違い：
// - AS のページは Edge で開く（この画面はブラウザではないので。AS Patch Finder は Edge の拡張機能）
// - TSV は選ぶ窓で選ぶ
// - 知らせ（web のトーストと帯）は、画面の上に並べて出す
// - 一覧は全部描く（「残りも表示」はない。新しい版がある作品は多くても数百）
// 描く部分（上の帯・知らせ・表・版を直す欄・取り込む欄）は view.rs にある。

mod view;

use crate::api::{Api, open_in_edge};
use crate::job::{self, CANCELLED, Job, JobPage};
use crate::library::Navigate;
use crate::library_model::{safe_url, when_text};
use crate::updates_model::{self as m, Data, Old, Row};
use chrono::Local;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use owned_app::import::{ImportChoice, NewVersion, NewVersionPreview};
use owned_app::shell::FileKind;
use owned_app::updates::NamePreview;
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
    Ok(Answer),
}

/// 下見の答え（版を書き換える・新しい版を取り込む）
enum Answer {
    Rename(NamePreview),
    Import(NewVersionPreview),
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
fn need_hard(p: &Answer, old: Old) -> bool {
    matches!(p, Answer::Import(p) if old == Old::Recycle && !p.old_can_recycle)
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
            let r = cx.background_executor().spawn(async move { api.updates() }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(v) => {
                        this.set_data(Data::from_view(&v), cx);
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
                let Ok(v) = cx.background_executor().spawn(async move { a.updates() }).await else {
                    continue;
                };
                let d = Data::from_view(&v);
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
        job::start_with(
            self,
            |api: &Api| api.start_check(),
            "ゲームフォルダを調べています…",
            window,
            cx,
            |this, r, window, cx| {
                match r {
                    Ok(v) => {
                        let head = format!(
                            "持っている {} 作品（フォルダ名に版があるもの {} 作品）を AS Patch Finder に渡しました。",
                            v.owned_count, v.with_version
                        );
                        this.as_url = safe_url(&v.url);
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
                    let picked = api.pick_file("AS Patch Finder で保存した結果（TSV）を選ぶ", FileKind::Any)?;
                    let Some(path) = picked.as_deref().filter(|p| !p.is_empty()) else {
                        return Ok(None);
                    };
                    let bytes = std::fs::read(path).map_err(|e| format!("読めません: {e}"))?;
                    let text = String::from_utf8_lossy(&bytes);
                    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
                    let count = api.import_tsv(text)?;
                    let name = std::path::Path::new(path)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    Ok::<_, String>(Some((name, count)))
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
        let import = match self.mode {
            Mode::Detail => return,
            Mode::Edit => None,
            Mode::Import if self.imp.source.is_empty() => return,
            Mode::Import => Some(NewVersion {
                code: code.clone(),
                source: self.imp.source.clone(),
                version: version.clone(),
            }),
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
                .spawn(async move {
                    match import {
                        Some(nv) => api.preview_new_version(&nv).map(Answer::Import),
                        None => api.preview_rename(&code, &version).map(Answer::Rename),
                    }
                })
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
    fn ready(&self, cx: &App) -> Option<&Answer> {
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
            let r = cx
                .background_executor()
                .spawn(async move { api.rename_version(&code, &version) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.renaming = false;
                match r {
                    Ok(v) => {
                        this.mode = Mode::Detail;
                        this.preview = None;
                        this.status = Some((format!("名前を変えました：{}", v.new_name), true));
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
            let r = cx.background_executor().spawn(async move { api.undo_rename(&log) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.status = Some(match r {
                    Ok(v) if v.done > 0 => ("名前を元に戻しました。".into(), true),
                    Ok(v) => {
                        let why: Vec<String> = v.skipped.into_iter().map(|s| s.reason).collect();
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
                        api.pick_folder("新しい版を展開したフォルダを選ぶ")
                    } else {
                        api.pick_file("新しい版のアーカイブを選ぶ", FileKind::Archive)
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(v) => {
                        if let Some(p) = v.filter(|p| !p.is_empty()) {
                            this.imp.source = p;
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
        let nv = NewVersion {
            code,
            source: self.imp.source.clone(),
            version: self.version.read(cx).value().to_string(),
        };
        let choice = ImportChoice {
            recycle_old: self.imp.old == Old::Recycle,
            recycle_archive: self.imp.archive_recycle,
            hard: self.imp.hard,
        };
        self.row_error = None;
        self.status = None;
        job::start_with(
            self,
            move |api: &Api| api.start_new_version(&nv, choice),
            "新しい版を取り込んでいます…",
            window,
            cx,
            |this, r, window, cx| match r {
                Ok(res) => {
                    this.imported = Some(Imported {
                        lines: m::import_result_lines(&res),
                        warn: !res.notes.is_empty(),
                        new_path: res.new_path,
                        backup_dir: res.save_backup_dir,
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

    /// 開くだけの操作（失敗したときだけ知らせる）
    fn open_quiet(&mut self, open: impl FnOnce(&Api) -> Result<(), String> + Send + 'static, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_executor().spawn(async move { open(&api) }).await;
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
        self.open_quiet(move |api| api.open_folder(&path), window, cx);
    }
}
