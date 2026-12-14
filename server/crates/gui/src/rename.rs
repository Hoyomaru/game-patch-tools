// 「フォルダ名」の画面（web/pages/rename.js と同じ中身）：手元のフォルダ・ファイルの名前を「RJ番号 正式な作品名 v版」にそろえる。変えた記録から戻す。
// web 版との違い：
// - 番号の候補は、行の「選ぶ・入れる…」で開く欄にボタンで並べる（web は行の中の選ぶ欄）
// - 確かめる欄（検索するか・作品名を取るか・名前を変えるか・戻すか）は、画面の下（「名前を変える」の帯の所）に出す
// - 知らせ（web のトーストと帯）は、画面の上に並べて出す
// - 集めたらすぐ一覧を出し、そのあとで検索するか・作品名を取るかを確かめる（web は全部終わってから一覧を出す）

use crate::api::Api;
use crate::job::{self, CANCELLED, Job, JobPage};
use crate::library_model::when_text;
use crate::rename_model::{self as m, Data, Row};
use crate::ui;
use chrono::Local;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::BTreeSet;

/// 一覧に最初に出す行の数（web の ROW_LIMIT と同じ）
const ROW_LIMIT: usize = 300;

/// 画面の上の帯（web の banner。key が同じものは置き換える）
struct Notice {
    key: &'static str,
    text: String,
    warn: bool,
}

/// 確かめる欄で決めること
enum Ask {
    /// RJ番号がわからない作品を DLsite で検索する（そのあとで作品名を取るか確かめる数）
    Search(i64),
    /// 正式な作品名を取る
    Titles,
    /// チェックした行の名前を変える
    Apply(Vec<i64>),
    /// 記録から元の名前に戻す（記録の場所）
    Undo(String),
}

struct Asking {
    ask: Ask,
    title: String,
    lines: Vec<String>,
    ok: &'static str,
    no: &'static str,
}

/// 行の下に開く入力の欄
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// RJ番号か作品ページの URL を入れる（候補から選ぶ）
    Code,
    /// ほかのお店：お店の名前と作品名を入れる
    Manual,
}

struct Edit {
    id: i64,
    mode: Mode,
    note: String,
}

pub struct RenamePage {
    api: Api,
    data: Option<Data>,
    load_error: Option<String>,
    /// 並べた行（data.rows の位置）
    order: Vec<usize>,
    /// 名前を変えるチェックの付いた行（id）
    chosen: BTreeSet<i64>,
    edit: Option<Edit>,
    limit: usize,
    job: Option<Job>,
    asking: Option<Asking>,
    code_input: Entity<InputState>,
    store_input: Entity<InputState>,
    title_input: Entity<InputState>,
    /// トーストに当たる知らせ（文, うまくいったか）
    status: Option<(String, bool)>,
    notices: Vec<Notice>,
    _subs: Vec<Subscription>,
}

impl JobPage for RenamePage {
    fn api(&self) -> &Api {
        &self.api
    }
    fn job(&mut self) -> &mut Option<Job> {
        &mut self.job
    }
}

impl RenamePage {
    pub fn new(api: Api, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let code_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("RJ01234567 か、DLsite・Steam・FANZA・BOOTH・Getchu・DiGiket の作品ページの URL")
        });
        let store_input = cx.new(|cx| InputState::new(window, cx).placeholder("例：Steam 123456・DMM など（空でもよい）"));
        let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("正式な作品名"));
        let subs = vec![
            cx.subscribe_in(&code_input, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.code_ok(window, cx);
                }
            }),
            cx.subscribe_in(&title_input, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.manual_ok(window, cx);
                }
            }),
        ];
        let mut page = RenamePage {
            api,
            data: None,
            load_error: None,
            order: Vec::new(),
            chosen: BTreeSet::new(),
            edit: None,
            limit: ROW_LIMIT,
            job: None,
            asking: None,
            code_input,
            store_input,
            title_input,
            status: None,
            notices: Vec::new(),
            _subs: subs,
        };
        page.load(true, window, cx);
        page
    }

    // ---------- 読む ----------

    /// 読み直す（reset：チェックを最初の選び方に戻す。そうでなければ、まだ変えられる行のチェックを残す）
    pub fn load(&mut self, reset: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.load_then(reset, window, cx, |_, _, _| {});
    }

    fn load_then(
        &mut self,
        reset: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.load_error = None;
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_executor().spawn(async move { api.rename() }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(v) => {
                        this.set_data(Data::from_view(&v), reset);
                        then(this, window, cx);
                    }
                    Err(e) => this.load_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_data(&mut self, d: Data, reset: bool) {
        self.chosen = m::choose(&d.rows, &self.chosen, reset);
        if let Some(e) = &self.edit
            && d.row(e.id).is_none_or(|r| !r.can_edit_code)
        {
            self.edit = None;
        }
        self.order = m::sorted(&d.rows);
        self.data = Some(d);
    }

    fn set_notice(&mut self, key: &'static str, text: String, warn: bool) {
        self.notices.retain(|n| n.key != key);
        if !text.is_empty() {
            self.notices.push(Notice { key, text, warn });
        }
    }

    fn generation(&self) -> String {
        self.data.as_ref().map(|d| d.generation.clone()).unwrap_or_default()
    }

    /// 裏のスレッドで操作を呼び、答え（失敗も）で then を呼ぶ
    fn post<R: Send + 'static>(
        &mut self,
        f: impl FnOnce(&Api) -> Result<R, String> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<R, String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_executor().spawn(async move { f(&api) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                then(this, r, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    // ---------- 対象を集める → （要れば）DLsite で検索 → （要れば）作品名を取る ----------

    fn collect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.status = None;
        self.asking = None;
        self.edit = None;
        // 裏の処理の結果（後始末の答え）は JSON のまま
        job::start_with(
            self,
            |api: &Api| api.start_rename_collect(),
            "名前を変えるフォルダを集めています…",
            window,
            cx,
            |this, r, window, cx| {
                match r {
                    Ok(c) => {
                        if c["count"].as_i64().unwrap_or(0) == 0 {
                            this.set_notice(
                                "rename",
                                "名前を変えられるフォルダはありません（名前に RJ番号が入っていない作品が見つかりませんでした。「たぶん持っている」は、照らし合わせで確かめると対象になります）。".into(),
                                false,
                            );
                        } else {
                            let need = c["needTitles"].as_i64().unwrap_or(0);
                            match c["searchTerms"].as_i64().unwrap_or(0) {
                                0 => this.ask_titles(need),
                                n => this.ask_search(n, need),
                            }
                        }
                    }
                    Err(e) => this.status = Some((e, false)),
                }
                this.load(true, window, cx);
            },
        );
    }

    fn ask_search(&mut self, terms: i64, need_titles: i64) {
        self.asking = Some(Asking {
            ask: Ask::Search(need_titles),
            title: format!("RJ番号がわからない {terms} 件を DLsite で検索しますか"),
            lines: vec![
                "ブックマークにない作品のうち、RJ番号がわからないものを DLsite で検索して、候補を出します。".into(),
                "送るのは検索する言葉（ゲームの中の作品名か、フォルダ名を整えたもの）だけです。1 件に 1 秒ほどかかり、途中で止められます。"
                    .into(),
                "検索しなくても、一覧で自分で番号を入れられます。".into(),
            ],
            ok: "検索する",
            no: "検索しない",
        });
    }

    /// 作品名を取るか確かめる（取る番号がなければ何もしない）
    fn ask_titles(&mut self, need: i64) {
        if need <= 0 {
            return;
        }
        self.asking = Some(Asking {
            ask: Ask::Titles,
            title: format!("正式な作品名を取るため、番号 {need} 件を送ります"),
            lines: vec!["新しい名前に使う正式な作品名を、DLsite（Steam・FANZA・BOOTH・Getchu・DiGiket の作品はそのお店）から取ります。送るのは番号だけです。".into()],
            ok: "送る",
            no: "送らない",
        });
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        job::start_with(
            self,
            |api: &Api| api.start_rename_search(),
            "DLsite で検索しています…",
            window,
            cx,
            |this, r, window, cx| {
                match r {
                    Ok(r) => {
                        if r["gaveUp"].as_bool() == Some(true) {
                            this.set_notice(
                                "rename",
                                format!(
                                    "DLsite につながらないことが続いたので、検索を止めました（{} 件まで調べました）。ネットにつながっているか確かめてから、もう一度「対象を集める」を押すと、残りを検索します。",
                                    r["searched"].as_i64().unwrap_or(0)
                                ),
                                true,
                            );
                        }
                        this.ask_titles(r["needTitles"].as_i64().unwrap_or(0));
                    }
                    Err(e) => this.status = Some((e, false)),
                }
                this.load(true, window, cx);
            },
        );
    }

    fn titles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        job::start_with(
            self,
            |api: &Api| api.start_rename_titles(""),
            "作品名を取っています…",
            window,
            cx,
            |this, r, window, cx| {
                match r {
                    Ok(t) => {
                        let failed = t["failed"].as_i64().unwrap_or(0);
                        if failed > 0 {
                            this.set_notice(
                                "rename-titles",
                                format!("{failed} 件はお店から作品名を取れませんでした（ネットにつながっているか確かめてください）。"),
                                true,
                            );
                        }
                    }
                    Err(e) => this.status = Some((e, false)),
                }
                this.load(true, window, cx);
            },
        );
    }

    // ---------- 番号を決める・作品名を入れる ----------

    fn open_editor(&mut self, id: i64, mode: Mode, store: &str, note: String, window: &mut Window, cx: &mut Context<Self>) {
        let code = self
            .data
            .as_ref()
            .and_then(|d| d.row(id))
            .map(|r| r.code_input().to_string())
            .unwrap_or_default();
        match mode {
            Mode::Code => self.code_input.update(cx, |st, cx| {
                st.set_value(code, window, cx);
                st.focus(window, cx);
            }),
            Mode::Manual => {
                self.store_input.update(cx, |st, cx| st.set_value(store.to_string(), window, cx));
                self.title_input.update(cx, |st, cx| {
                    st.set_value("", window, cx);
                    st.focus(window, cx);
                });
            }
        }
        self.edit = Some(Edit { id, mode, note });
        cx.notify();
    }

    /// 番号の欄の「決める」：空なら作品名を入れる欄へ
    fn code_ok(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.edit.as_ref().map(|e| e.id) else { return };
        let t = self.code_input.read(cx).value().trim().to_string();
        if t.is_empty() {
            self.open_editor(id, Mode::Manual, "", String::new(), window, cx);
        } else {
            self.set_code(id, t, window, cx);
        }
    }

    fn set_code(&mut self, id: i64, text_in: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        let generation = self.generation();
        self.post(
            move |api| api.set_rename_code(row_index(id), &generation, &text_in),
            window,
            cx,
            move |this, r, window, cx| match r {
                Ok(r) => {
                    this.set_data(Data::from_view(&r.list), false);
                    if r.fetch_title {
                        this.fetch_title(id, r.code, r.store, window, cx);
                    } else {
                        this.code_decided(id, r.need_title, r.store, window, cx);
                    }
                }
                Err(e) => {
                    this.status = Some((e, false));
                    this.open_editor(
                        id,
                        Mode::Manual,
                        "",
                        "番号やお店の URL ではなかったので、作品名を入れてください（ほかのお店で買った作品など）。".into(),
                        window,
                        cx,
                    );
                }
            },
        );
    }

    /// 作品名は裏の処理で取る（お店が遅くても画面が止まらない。進み具合と「やめる」が出る）。取れても取れなくても一覧を読み直す
    fn fetch_title(&mut self, id: i64, code: String, store: String, window: &mut Window, cx: &mut Context<Self>) {
        self.edit = None;
        let title = format!("{code} の作品名を取っています…（送るのは番号だけ）");
        job::start_with(
            self,
            move |api: &Api| api.start_rename_titles(&code),
            &title,
            window,
            cx,
            move |this, r, window, cx| {
                let ok = match r {
                    Ok(t) => t["failed"].as_i64().unwrap_or(0) == 0,
                    Err(e) => {
                        let msg = if e == CANCELLED {
                            "作品名を取るのをやめました。".to_string()
                        } else {
                            e
                        };
                        this.status = Some((msg, false));
                        false
                    }
                };
                this.load_then(false, window, cx, move |this, window, cx| {
                    this.code_decided(id, !ok && !store.is_empty(), store, window, cx);
                });
            },
        );
    }

    /// 番号が決まったあと：作品名が要れば入れる欄を開く。そうでなく変えられるようになったらチェックを付ける
    fn code_decided(&mut self, id: i64, need_title: bool, store: String, window: &mut Window, cx: &mut Context<Self>) {
        if need_title {
            let note = format!("{store} の作品名をお店から取れませんでした。作品名を入れてください。");
            self.open_editor(id, Mode::Manual, &store, note, window, cx);
            return;
        }
        self.edit = None;
        if self.data.as_ref().and_then(|d| d.row(id)).is_some_and(Row::is_ok) {
            self.chosen.insert(id);
        }
        cx.notify();
    }

    fn manual_ok(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.edit.as_ref().filter(|e| e.mode == Mode::Manual).map(|e| e.id) else {
            return;
        };
        let store = self.store_input.read(cx).value().to_string();
        let title = self.title_input.read(cx).value().to_string();
        let generation = self.generation();
        let set = move |api: &Api| api.set_rename_manual(row_index(id), &generation, &store, &title);
        self.post(set, window, cx, move |this, r, _, _| match r {
            Ok(list) => {
                this.set_data(Data::from_view(&list), false);
                this.edit = None;
                if this.data.as_ref().and_then(|d| d.row(id)).is_some_and(Row::is_ok) {
                    this.chosen.insert(id);
                }
            }
            Err(e) => this.status = Some((e, false)),
        });
    }

    // ---------- 名前を変える・戻す ----------

    fn confirm_apply(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<i64> = self.chosen.iter().copied().collect();
        if ids.is_empty() {
            return;
        }
        self.asking = Some(Asking {
            title: format!("{} 件のフォルダ・ファイルの名前を変えます", ids.len()),
            lines: vec![
                "ゲームを起動中のものは変えられません。閉じてから進めてください。".into(),
                "変えた記録を残すので、この画面の下の「戻す」で元に戻せます。".into(),
            ],
            ask: Ask::Apply(ids),
            ok: "名前を変える",
            no: "やめる",
        });
        cx.notify();
    }

    fn confirm_undo(&mut self, log: &m::Log, cx: &mut Context<Self>) {
        self.asking = Some(Asking {
            title: format!("「{}」の {} 件を元の名前に戻します", log.name, log.count),
            lines: vec!["ゲームを起動中のものは戻せません。".into()],
            ask: Ask::Undo(log.path.clone()),
            ok: "戻す",
            no: "やめる",
        });
        cx.notify();
    }

    /// 確かめる欄のボタンを押した（yes：決めるほう）
    fn answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.asking.take() else { return };
        self.status = None;
        match a.ask {
            Ask::Search(need) => {
                if yes {
                    self.search(window, cx);
                } else {
                    self.ask_titles(need);
                }
            }
            Ask::Titles => {
                if yes {
                    self.titles(window, cx);
                }
            }
            Ask::Apply(ids) if yes => {
                let generation = self.generation();
                let ids: Vec<i32> = ids.iter().filter_map(|&i| i32::try_from(i).ok()).collect();
                let apply = move |api: &Api| api.apply_rename(&generation, &ids);
                self.post(apply, window, cx, |this, r, window, cx| {
                    match r {
                        Ok(r) => {
                            let (t, warn) = m::apply_lines(&r);
                            this.set_notice("rename", t, warn);
                        }
                        Err(e) => this.status = Some((e, false)),
                    }
                    this.load(true, window, cx);
                });
            }
            Ask::Undo(log) if yes => {
                self.post(
                    move |api| api.undo_rename_list(&log),
                    window,
                    cx,
                    |this, r, window, cx| match r {
                        Ok(r) => {
                            let (t, warn) = m::undo_lines(&r);
                            this.set_notice("rename", t, warn);
                            this.load(true, window, cx);
                        }
                        Err(e) => this.status = Some((e, false)),
                    },
                );
            }
            _ => {}
        }
        cx.notify();
    }

    fn open_folder(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.post(
            move |api| api.open_folder(&path),
            window,
            cx,
            |this, r, _, _| {
                if let Err(e) = r {
                    this.status = Some((e, false));
                }
            },
        );
    }

    // ---------- 描く ----------

    fn collect_button(&self, id: &'static str, collected: bool, cx: &mut Context<Self>) -> Button {
        Button::new(id)
            .label(if collected { "集め直す" } else { "対象を集める" })
            .primary()
            .disabled(self.job.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.collect(window, cx)))
    }

    fn head(&self, d: &Data, cx: &mut Context<Self>) -> Div {
        let meta = if d.collected {
            format!("対象 {} 件　・　変えられる {} 件", d.rows.len(), d.ok_count())
        } else {
            String::new()
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(ui::page_head("フォルダ名をそろえる", meta))
            .child(div().flex_1())
            .child(self.collect_button("collect", d.collected, cx))
    }

    fn notices(&self, cx: &mut Context<Self>) -> Vec<Div> {
        self.notices
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let key = n.key;
                ui::notice(n.text.clone(), n.warn).child(
                    div().mt_1().child(
                        Button::new(("notice-close", i))
                            .label("閉じる")
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_notice(key, String::new(), false);
                                cx.notify();
                            })),
                    ),
                )
            })
            .collect()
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
            .child(div().w(px(36.)).flex_none().child("変える"))
            .child(div().flex_1().child("今の名前"))
            .child(div().w(px(200.)).flex_none().child("番号"))
            .child(div().flex_1().child("新しい名前"))
            .child(div().w(px(130.)).flex_none().child("手がかり・決め手"))
            .child(div().w(px(130.)).flex_none().child("状態"))
    }

    fn state_tag(r: &Row) -> Div {
        let (bg, fg) = match r.state.as_str() {
            "ok" => (ui::ok_soft(), ui::ok_color()),
            "nocode" => (ui::warn_soft(), ui::warn()),
            _ => (ui::subtle(), ui::muted()),
        };
        ui::tag(r.state_text.clone(), Some(bg), fg, None, false)
    }

    fn row_line(&self, ix: usize, r: &Row, cx: &mut Context<Self>) -> Div {
        let ok = r.is_ok();
        let id = r.id;
        let busy = self.job.is_some();
        let check = Checkbox::new(("chk", ix))
            .checked(ok && self.chosen.contains(&id))
            .disabled(!ok || busy)
            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                if *on {
                    this.chosen.insert(id);
                } else {
                    this.chosen.remove(&id);
                }
                cx.notify();
            }));
        let path = r.path.clone();
        let code_text = if r.can_pick() && r.code.is_empty() {
            div()
                .w_full()
                .text_color(ui::faint_color())
                .child(format!("候補 {} 件から選ぶ", r.choices.len()))
        } else {
            div().w_full().truncate().child(r.code_text())
        };
        let editing = self.edit.as_ref().is_some_and(|e| e.id == id);
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_2()
            .border_b_1()
            .border_color(ui::line())
            .when(!ok, |d| d.text_color(ui::muted()))
            .when(editing, |d| d.bg(ui::surface2()))
            .child(div().w(px(36.)).flex_none().child(check))
            .child(
                div()
                    .id(("path", ix))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .text_color(ui::accent_strong())
                    .child(r.old_name.clone())
                    .on_click(cx.listener(move |this, _, window, cx| this.open_folder(path.clone(), window, cx))),
            )
            .child(
                div()
                    .w(px(200.))
                    .flex_none()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    // ボタンを欄の幅に伸ばさない（伸ばすと文字が真ん中に寄る）
                    .items_start()
                    .gap_1()
                    .child(code_text)
                    .when(r.can_edit_code, |c| {
                        c.child(
                            div().child(
                                Button::new(("edit", ix))
                                    .label(if r.can_pick() { "選ぶ・入れる…" } else { "入れる…" })
                                    .xsmall()
                                    .ghost()
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if this.edit.as_ref().is_some_and(|e| e.id == id) {
                                            this.edit = None;
                                            cx.notify();
                                        } else {
                                            this.open_editor(id, Mode::Code, "", String::new(), window, cx);
                                        }
                                    })),
                            ),
                        )
                    }),
            )
            .child(div().flex_1().min_w_0().truncate().child(r.new_name.clone()))
            .child(
                div()
                    .w(px(130.))
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(ui::faint_color())
                    .child(r.clue_text.clone())
                    .when(!r.how.is_empty(), |d| d.child(div().child(r.how.clone()))),
            )
            .child(div().w(px(130.)).flex_none().child(Self::state_tag(r)))
    }

    /// 自分で調べるための手がかり。コピーと、ブラウザで検索
    fn words_box(r: &Row, cx: &mut Context<Self>) -> Option<Div> {
        if r.words.is_empty() {
            return None;
        }
        let mut list = div().flex().flex_col().gap_1().child(ui::label(
            "調べるための手がかり（検索で作品ページを見つけたら、その URL を下に貼ってください）",
        ));
        for (i, w) in r.words.iter().enumerate() {
            let copy = w.text.clone();
            let urls = m::search_urls(&w.term);
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().child(format!("{}　{}", w.kind, w.text)))
                    .child(
                        Button::new(("w-copy", i))
                            .label("コピー")
                            .xsmall()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                this.status = Some((format!("「{copy}」をコピーしました。"), true));
                                cx.notify();
                            })),
                    )
                    .when_some(urls, |line, (dl, g)| {
                        line.child(
                            Button::new(("w-dl", i))
                                .label("DLsite で検索")
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&dl))),
                        )
                        .child(
                            Button::new(("w-g", i))
                                .label("Google で検索")
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&g))),
                        )
                    }),
            );
        }
        Some(list)
    }

    fn close_button(cx: &mut Context<Self>) -> Button {
        Button::new("e-close")
            .label("やめる")
            .small()
            .on_click(cx.listener(|this, _, _, cx| {
                this.edit = None;
                cx.notify();
            }))
    }

    fn editor(&self, e: &Edit, r: &Row, cx: &mut Context<Self>) -> Div {
        let panel = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .border_b_1()
            .border_color(ui::line())
            .bg(ui::surface2());
        let busy = self.job.is_some();
        if e.mode == Mode::Manual {
            return panel
                .when(!e.note.is_empty(), |p| p.child(e.note.clone()))
                .child(
                    div()
                        .flex()
                        .gap_3()
                        .child(
                            div()
                                .w(px(220.))
                                .flex_none()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(ui::label("お店の名前（フォルダ名の頭に付けます）"))
                                .child(Input::new(&self.store_input)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(ui::label("正式な作品名"))
                                .child(Input::new(&self.title_input)),
                        ),
                )
                .child(
                    ui::buttons()
                        .child(
                            Button::new("e-manual")
                                .label("決める")
                                .small()
                                .primary()
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| this.manual_ok(window, cx))),
                        )
                        .child(Self::close_button(cx)),
                );
        }
        let id = r.id;
        let choices = (r.can_pick()).then(|| {
            let mut b = ui::buttons();
            for (i, c) in r.choices.iter().enumerate() {
                let code = c.code.clone();
                b = b.child(
                    Button::new(("choice", i))
                        .label(c.label.clone())
                        .small()
                        .when(c.code.eq_ignore_ascii_case(&r.code), |b| b.primary())
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| this.set_code(id, code.clone(), window, cx))),
                );
            }
            div().flex().flex_col().gap_1().child(ui::label("候補から選ぶ")).child(b)
        });
        panel
            .children(choices)
            .children(Self::words_box(r, cx))
            .child(ui::label(format!(
                "「{}」の RJ番号か、作品ページの URL（DLsite・Steam・FANZA・BOOTH・Getchu・DiGiket）",
                r.old_name
            )))
            .child(
                ui::buttons()
                    .child(div().flex_1().min_w(px(260.)).child(Input::new(&self.code_input)))
                    .child(
                        Button::new("e-code")
                            .label("決める")
                            .small()
                            .primary()
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.code_ok(window, cx))),
                    )
                    .child(Button::new("e-other").label("ほかのお店（作品名を入れる）").small().on_click(
                        cx.listener(move |this, _, window, cx| this.open_editor(id, Mode::Manual, "", String::new(), window, cx)),
                    ))
                    .child(Self::close_button(cx)),
            )
    }

    fn table(&self, d: &Data, cx: &mut Context<Self>) -> Div {
        if d.rows.is_empty() {
            return Self::empty_box().child(ui::help("名前を変えられるフォルダはありません。"));
        }
        let editing = self.edit.as_ref().map(|e| e.id);
        let (shown, rest) = m::shown(&self.order, &d.rows, self.limit, editing);
        let mut list = div().flex().flex_col().child(Self::table_head());
        for ix in shown {
            let r = &d.rows[ix];
            list = list.child(self.row_line(ix, r, cx));
            if let Some(e) = self.edit.as_ref().filter(|e| e.id == r.id) {
                list = list.child(self.editor(e, r, cx));
            }
        }
        list.when(rest > 0, |l| {
            l.child(
                div().mt_2().child(
                    Button::new("more")
                        .label(format!("残りも表示（{rest} 件）"))
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.limit = usize::MAX;
                            cx.notify();
                        })),
                ),
            )
        })
    }

    fn logs(&self, d: &Data, cx: &mut Context<Self>) -> Div {
        let now = Local::now().naive_local();
        let card = ui::card("フォルダ名を戻す").child(ui::help(
            "名前を変えた記録から、元の名前に戻します（更新の画面で版を直したものも入っています）。",
        ));
        if d.logs.is_empty() {
            return card.child(ui::faint("名前を変えた記録はまだありません。"));
        }
        let busy = self.job.is_some();
        card.children(d.logs.iter().enumerate().map(|(i, l)| {
            let log = l.clone();
            div()
                .flex()
                .items_center()
                .gap_2()
                .py_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(format!("{}　{}", when_text(l.at, now), l.name)),
                )
                .child(ui::faint(format!("（戻せるもの {} 件）", l.count)))
                .child(
                    Button::new(("undo", i))
                        .label("戻す…")
                        .small()
                        .disabled(l.count == 0 || busy)
                        .on_click(cx.listener(move |this, _, _, cx| this.confirm_undo(&log, cx))),
                )
        }))
    }

    /// 画面の下：確かめる欄か、「名前を変える」の帯
    fn dock(&self, d: &Data, cx: &mut Context<Self>) -> Option<Div> {
        if let Some(a) = &self.asking {
            return Some(
                ui::confirm_box(a.title.clone(), &a.lines).child(
                    ui::buttons()
                        .child(
                            Button::new("ask-ok")
                                .label(a.ok)
                                .small()
                                .primary()
                                .disabled(self.job.is_some())
                                .on_click(cx.listener(|this, _, window, cx| this.answer(true, window, cx))),
                        )
                        .child(
                            Button::new("ask-no")
                                .label(a.no)
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| this.answer(false, window, cx))),
                        ),
                ),
            );
        }
        let n = self.chosen.len();
        if n == 0 || !d.collected {
            return None;
        }
        Some(
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .rounded_md()
                .border_1()
                .border_color(ui::line_strong())
                .bg(ui::surface2())
                .child(format!("チェックした {n} 件"))
                .child(div().flex_1())
                .child(
                    Button::new("apply")
                        .label("名前を変える…")
                        .primary()
                        .disabled(self.job.is_some())
                        .on_click(cx.listener(|this, _, _, cx| this.confirm_apply(cx))),
                ),
        )
    }
}

impl Render for RenamePage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().size_full().flex().flex_col().gap_3();
        let Some(d) = self.data.as_ref() else {
            return root
                .child(ui::page_head("フォルダ名をそろえる", ""))
                .map(|r| match &self.load_error {
                    Some(e) => r.child(ui::error_text(e.clone())).child(
                        div().child(
                            Button::new("reload")
                                .label("読み直す")
                                .on_click(cx.listener(|this, _, window, cx| this.load(true, window, cx))),
                        ),
                    ),
                    None => r.child(ui::faint("読み込んでいます…")),
                })
                .into_any_element();
        };
        let body = div()
            .id("rename-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.head(d, cx))
            .child(ui::faint(
                "持っている作品のフォルダ・ファイルの名前を「RJ番号 正式な作品名 v版」に変えます（版は今の名前から読めたときだけ）。最初からチェックが付くのは、手がかりが確かなものだけです。",
            ))
            .children(self.job.as_ref().map(|j| job::bar(j, cx)))
            .when_some(self.status.clone(), |r, (t, ok)| r.child(ui::status_line(t, ok)))
            .children(self.notices(cx))
            .map(|r| {
                if d.collected {
                    r.child(self.table(d, cx))
                } else {
                    r.child(
                        Self::empty_box()
                            .child(ui::help("「対象を集める」を押すと、名前を変えられるフォルダ・ファイルを集めます。"))
                            .child(div().child(self.collect_button("collect-empty", false, cx))),
                    )
                }
            })
            .child(self.logs(d, cx));
        root.child(body).children(self.dock(d, cx)).into_any_element()
    }
}

/// 行の番号（id）をサーバーの一覧の番号にする（負の数は、ない行の番号にする）
fn row_index(id: i64) -> usize {
    usize::try_from(id).unwrap_or(usize::MAX)
}
