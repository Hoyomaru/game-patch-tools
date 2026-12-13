// 「ライブラリ」の画面（web/pages/library.js と同じ中身）：持っている作品の一覧（探す・絞り込む・並べ替える・表とカード）と、
// 起動・表紙・印とメモ・遊んだ時間。
// web 版との違い：
// - 一覧は見えている所だけを描く（uniform_list）。300 件ずつの「もっと見る」はない
// - 行の高さをそろえるため、印・メモの欄と起動する exe の選ぶ欄は、一覧の中ではなく一覧の上に出す
// - 表とカードのどちらで並べるかは、開いている間だけ覚える
// - ほかの画面へのリンク（更新・重なり）は、まだ移していない画面なら Web 版で開く

use crate::api::Api;
use crate::library_model::{self as m, Data, Item};
use crate::ui;
use chrono::{Local, NaiveDateTime};
use gpui_kit::component::button::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::*;
use gpui_kit::component::{Disableable, IndexPath, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// 遊んでいる作品があるとき、遊んだ時間を読み直す間
const PLAY_REFRESH: Duration = Duration::from_secs(30);
/// 裏の処理の様子を見に行く間（web/lib/job.js と同じ）
const JOB_POLL: Duration = Duration::from_millis(500);
/// 表の 1 行の高さ
const ROW_H: f32 = 96.;
/// カードの幅（これより狭くはしない）と、1 段の高さ
const CARD_W: f32 = 240.;
const CARD_H: f32 = 440.;
/// 一覧の横の余り（メニューの幅・余白・スクロールバー）
const SIDE: f32 = 180. + 40. + 16.;

/// ほかの画面へ（#/ の後ろ。例：updates、dedupe?code=RJ01000001）
pub struct Navigate(pub String);

#[derive(Clone, Copy, PartialEq)]
enum View {
    Table,
    Cards,
}

/// 動いている裏の処理（集める・表紙を取る）
struct Job {
    message: String,
    done: i64,
    total: i64,
    cancel: Arc<AtomicBool>,
}

type Choice = Entity<SelectState<Vec<String>>>;

pub struct LibraryPage {
    api: Api,
    data: Option<Data>,
    load_error: Option<String>,
    /// 絞り込んで並べ替えた行（data.items の番号）
    rows: Rc<Vec<usize>>,
    show: usize,
    sort: usize,
    /// 印の絞り込み（""：すべて、"none"：印なし、ほかは印の値）
    mark: String,
    mark_values: Vec<String>,
    view: View,
    /// カードの 1 段の数（描くときに窓の幅から決める）
    cols: usize,
    /// 印・メモを直している作品の key
    edit: Option<String>,
    /// 起動する exe を選んでいる作品（key, exe の一覧）
    choose: Option<(String, Vec<String>)>,
    search: Entity<InputState>,
    memo: Entity<InputState>,
    show_select: Choice,
    sort_select: Choice,
    mark_select: Option<Choice>,
    edit_mark: Option<Choice>,
    job: Option<Job>,
    /// 一覧の上に出す知らせ（文, うまくいったか）
    status: Option<(String, bool)>,
    watching: bool,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Navigate> for LibraryPage {}

fn labels(list: &[(&str, &str)]) -> Vec<String> {
    list.iter().map(|(_, l)| l.to_string()).collect()
}

fn chosen_row(state: &Choice, cx: &App) -> Option<usize> {
    state.read(cx).selected_index(cx).map(|ix| ix.row)
}

impl LibraryPage {
    pub fn new(api: Api, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("作品名・RJ 番号・メモで探す"));
        let memo = cx.new(|cx| InputState::new(window, cx).placeholder("メモ（例：2 章の途中・翻訳パッチ待ち）"));
        let show_select = cx.new(|cx| SelectState::new(labels(m::SHOWS), Some(IndexPath::new(0)), window, cx));
        let sort_select = cx.new(|cx| SelectState::new(labels(m::SORTS), Some(IndexPath::new(0)), window, cx));
        let subs = vec![
            cx.subscribe_in(&search, window, |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.refresh_rows(cx);
                }
            }),
            cx.subscribe_in(&memo, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.save_note(window, cx);
                }
            }),
            cx.subscribe_in(&show_select, window, |this, st, ev: &SelectEvent<Vec<String>>, _, cx| {
                if let SelectEvent::Confirm(Some(_)) = ev {
                    this.show = chosen_row(st, cx).unwrap_or(0);
                    this.refresh_rows(cx);
                }
            }),
            cx.subscribe_in(&sort_select, window, |this, st, ev: &SelectEvent<Vec<String>>, _, cx| {
                if let SelectEvent::Confirm(Some(_)) = ev {
                    this.sort = chosen_row(st, cx).unwrap_or(0);
                    this.refresh_rows(cx);
                }
            }),
        ];
        let mut page = LibraryPage {
            api,
            data: None,
            load_error: None,
            rows: Rc::new(Vec::new()),
            show: 0,
            sort: 0,
            mark: String::new(),
            mark_values: Vec::new(),
            view: View::Table,
            cols: 3,
            edit: None,
            choose: None,
            search,
            memo,
            show_select,
            sort_select,
            mark_select: None,
            edit_mark: None,
            job: None,
            status: None,
            watching: false,
            scroll: UniformListScrollHandle::new(),
            _subs: subs,
        };
        page.load(window, cx);
        page
    }

    // ---------- 読む ----------

    fn read_library(api: &Api) -> Result<Data, String> {
        let mut d = Data::from_value(&api.get("/api/library")?);
        // 表紙のファイルは、表紙の置き場の中の、名前の形が合うものだけ（web 版の /covers/ と同じ確かめ）
        let dir = &api.app().paths.covers;
        for it in &mut d.items {
            it.cover_file = it.cover_path().and_then(|p| owned_app::web::resolve_cover_file(dir, p));
        }
        Ok(d)
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_error = None;
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_executor().spawn(async move { Self::read_library(&api) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(d) => {
                        this.data = Some(d);
                        this.edit = None;
                        this.choose = None;
                        this.build_mark_select(window, cx);
                        this.refresh_counts(window, cx);
                        this.refresh_rows(cx);
                        this.watch_play(window, cx);
                    }
                    Err(e) => this.load_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn build_mark_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        let mut values = vec![String::new(), "none".to_string()];
        let mut names = vec!["すべての印".to_string(), "印なし".to_string()];
        for (v, l) in &d.marks {
            values.push(v.clone());
            names.push(l.clone());
        }
        let selected = values.iter().position(|v| *v == self.mark).unwrap_or(0);
        if self.mark_values == values && self.mark_select.is_some() {
            return;
        }
        self.mark_values = values;
        let state = cx.new(|cx| SelectState::new(names, Some(IndexPath::new(selected)), window, cx));
        self._subs
            .push(cx.subscribe_in(&state, window, |this, st, ev: &SelectEvent<Vec<String>>, _, cx| {
                if let SelectEvent::Confirm(Some(_)) = ev {
                    let row = chosen_row(st, cx).unwrap_or(0);
                    this.mark = this.mark_values.get(row).cloned().unwrap_or_default();
                    this.refresh_rows(cx);
                }
            }));
        self.mark_select = Some(state);
    }

    /// 絞り込みの選択肢の数（印やメモを変えたあと）
    fn refresh_counts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        let n = m::counts(&d.items);
        let items: Vec<String> = m::SHOWS.iter().zip(&n).map(|((_, l), n)| format!("{l}（{n}）")).collect();
        let show = self.show;
        self.show_select.update(cx, |st, cx| {
            st.set_items(items, window, cx);
            st.set_selected_index(Some(IndexPath::new(show)), window, cx);
        });
    }

    fn refresh_rows(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        let text = self.search.read(cx).value().to_string();
        let mut rows = m::filter(&d.items, &text, m::SHOWS[self.show].0, &self.mark);
        m::sort(&d.items, &mut rows, m::SORTS[self.sort].0);
        self.rows = Rc::new(rows);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn item(&self, key: &str) -> Option<&Item> {
        self.data.as_ref()?.items.iter().find(|it| it.key == key)
    }

    fn item_mut(&mut self, key: &str) -> Option<&mut Item> {
        self.data.as_mut()?.items.iter_mut().find(|it| it.key == key)
    }

    /// 遊んでいる作品がある間、遊んだ時間だけを読み直す（印・メモの欄や exe の選択を開いているときは次に回す）
    fn watch_play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.watching || !self.data.as_ref().is_some_and(|d| m::any_playing(&d.items)) {
            return;
        }
        self.watching = true;
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(PLAY_REFRESH).await;
                let Ok(busy) = this.update(cx, |this, _| this.edit.is_some() || this.choose.is_some()) else {
                    break;
                };
                if busy {
                    continue;
                }
                let a = api.clone();
                let Ok(fresh) = cx.background_executor().spawn(async move { Self::read_library(&a) }).await else {
                    continue;
                };
                let still = this.update_in(cx, |this, window, cx| {
                    let still = this.data.as_mut().is_some_and(|d| m::merge_play(&mut d.items, &fresh.items));
                    this.refresh_counts(window, cx);
                    this.refresh_rows(cx);
                    if !still {
                        this.watching = false;
                    }
                    still
                });
                if !matches!(still, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    // ---------- 裏の処理 ----------

    /// 裏の処理を始め、終わるまで進み具合と「やめる」を出す。終わったら done を呼ぶ
    fn run_job(
        &mut self,
        path: &'static str,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<Value, String>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.job.is_some() {
            self.status = Some(("ほかの処理が動いています。終わるのを待ってください。".into(), false));
            cx.notify();
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.job = Some(Job {
            message: title.to_string(),
            done: 0,
            total: 0,
            cancel: cancel.clone(),
        });
        self.status = None;
        cx.notify();
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = Self::follow_job(api, path, cancel, &this, cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.job = None;
                done(this, r, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    async fn follow_job(
        api: Api,
        path: &'static str,
        cancel: Arc<AtomicBool>,
        this: &WeakEntity<Self>,
        cx: &mut AsyncWindowContext,
    ) -> Result<Value, String> {
        let a = api.clone();
        let started = cx
            .background_executor()
            .spawn(async move { a.call("POST", path, Some(&json!({}))) })
            .await?;
        let id = started["id"]
            .as_str()
            .ok_or_else(|| "処理を始められませんでした。".to_string())?
            .to_string();
        let mut cancel_sent = false;
        loop {
            cx.background_executor().timer(JOB_POLL).await;
            if cancel.load(Ordering::Relaxed) && !cancel_sent {
                cancel_sent = true;
                let (a, p) = (api.clone(), format!("/api/jobs/{id}/cancel"));
                // 終わっていれば何もしない
                let _ = cx.background_executor().spawn(async move { a.call("POST", &p, None) }).await;
            }
            let (a, p) = (api.clone(), format!("/api/jobs/{id}"));
            let j = cx.background_executor().spawn(async move { a.get(&p) }).await?;
            let _ = this.update(cx, |this, cx| {
                if let Some(job) = &mut this.job {
                    if let Some(msg) = j["message"].as_str().filter(|s| !s.is_empty() && !cancel_sent) {
                        job.message = msg.to_string();
                    }
                    job.done = j["done"].as_i64().unwrap_or(0);
                    job.total = j["total"].as_i64().unwrap_or(0);
                }
                cx.notify();
            });
            match j["state"].as_str() {
                Some("done") => return Ok(j["result"].clone()),
                Some("cancelled") => return Err("やめました。".into()),
                Some("failed") => return Err(j["error"].as_str().unwrap_or("うまくいきませんでした。").to_string()),
                _ => {}
            }
        }
    }

    fn cancel_job(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &mut self.job {
            job.cancel.store(true, Ordering::Relaxed);
            job.message = "やめています…".into();
            cx.notify();
        }
    }

    fn collect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_job(
            "/api/library/collect",
            "作品を集めています…",
            window,
            cx,
            |this, r, window, cx| match r {
                Ok(v) => {
                    this.status = Some((format!("{} 作品を集めました。", v["count"].as_i64().unwrap_or(0)), true));
                    this.load(window, cx);
                }
                Err(e) => this.status = Some((e, false)),
            },
        );
    }

    fn get_covers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_job(
            "/api/library/covers",
            "お店から表紙を取っています…",
            window,
            cx,
            |this, r, window, cx| match r {
                Ok(v) => {
                    let n = |k: &str| v[k].as_i64().unwrap_or(0);
                    let mut parts = vec![format!("表紙を {} 件取りました。", n("got"))];
                    if n("missing") > 0 {
                        parts.push(format!("お店に表紙のない作品 {} 件は、次から飛ばします。", n("missing")));
                    }
                    if n("failed") > 0 {
                        parts.push(format!(
                            "{} 件は取れませんでした（{}）。もう一度押すと取り直します。",
                            n("failed"),
                            v["error"].as_str().unwrap_or("")
                        ));
                    }
                    this.status = Some((parts.join("\n"), n("failed") == 0));
                    this.load(window, cx);
                }
                Err(e) => this.status = Some((e, false)),
            },
        );
    }

    // ---------- 起動・フォルダ ----------

    fn launch(&mut self, key: String, exe: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(it) = self.item(&key) else { return };
        let body = json!({ "path": it.path, "exe": exe });
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { api.call("POST", "/api/library/launch", Some(&body)) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(v) if v["launched"].as_bool() == Some(true) => {
                        let mut title = String::new();
                        if let Some(it) = this.item_mut(&key) {
                            it.playing = true;
                            title = it.title.clone();
                        }
                        this.choose = None;
                        this.status = Some((
                            format!(
                                "「{title}」を起動しました（{}）。終わるまでの時間を数えます。",
                                v["exe"].as_str().unwrap_or("")
                            ),
                            true,
                        ));
                        this.refresh_counts(window, cx);
                        this.refresh_rows(cx);
                        this.watch_play(window, cx);
                    }
                    Ok(v) => {
                        let list = v["choose"]
                            .as_array()
                            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                            .unwrap_or_default();
                        this.choose = Some((key, list));
                        this.edit = None;
                    }
                    Err(e) => this.status = Some((e, false)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_folder(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { api.call("POST", "/api/open-folder", Some(&json!({ "path": path }))) })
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

    // ---------- 印とメモ ----------

    fn open_editor(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        self.choose = None;
        if self.edit.as_deref() == Some(key.as_str()) {
            self.edit = None;
            cx.notify();
            return;
        }
        let Some(d) = &self.data else { return };
        let Some(it) = d.items.iter().find(|it| it.key == key) else {
            return;
        };
        let mut names = vec!["印なし".to_string()];
        names.extend(d.marks.iter().map(|(_, l)| l.clone()));
        let selected = d.marks.iter().position(|(v, _)| *v == it.mark).map_or(0, |i| i + 1);
        let memo = it.memo.clone();
        self.edit_mark = Some(cx.new(|cx| SelectState::new(names, Some(IndexPath::new(selected)), window, cx)));
        self.memo.update(cx, |st, cx| st.set_value(memo, window, cx));
        self.edit = Some(key);
        cx.notify();
    }

    fn save_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(key), Some(d)) = (self.edit.clone(), &self.data) else {
            return;
        };
        let row = self.edit_mark.as_ref().and_then(|s| chosen_row(s, cx)).unwrap_or(0);
        let mark = if row == 0 {
            String::new()
        } else {
            d.marks.get(row - 1).map(|(v, _)| v.clone()).unwrap_or_default()
        };
        let memo = self.memo.read(cx).value().to_string();
        let body = json!({ "key": key, "mark": mark, "memo": memo });
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { api.call("PUT", "/api/library/note", Some(&body)) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(_) => {
                        if let Some(it) = this.item_mut(&key) {
                            it.mark = mark;
                            it.memo = m::memo_text(&memo);
                        }
                        this.edit = None;
                        this.refresh_counts(window, cx);
                        this.refresh_rows(cx);
                    }
                    Err(e) => this.status = Some((e, false)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---------- 部品 ----------

    fn cover(it: &Item, w: Length, h: Length, font: f32) -> AnyElement {
        match &it.cover_file {
            Some(p) => img(p.clone())
                .w(w)
                .h(h)
                .flex_none()
                .rounded_md()
                .border_1()
                .border_color(ui::line())
                .bg(ui::surface2())
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .w(w)
                .h(h)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .border_1()
                .border_color(ui::line())
                .bg(ui::accent_soft())
                .text_color(ui::faint_color())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(font))
                .child(m::cover_initial(&it.title))
                .into_any_element(),
        }
    }

    fn badges(&self, it: &Item) -> Vec<Div> {
        let a = m::as_state(it);
        let marks = self.data.as_ref().map(|d| d.marks.as_slice()).unwrap_or_default();
        let mark = m::mark_label(marks, &it.mark);
        let mut out = Vec::new();
        if !it.exists {
            out.push(ui::tag(
                "見つかりません（集め直してください）",
                Some(ui::warn_soft()),
                ui::warn(),
                None,
                false,
            ));
        }
        if it.playing {
            out.push(ui::tag("遊んでいます", Some(ui::accent_strong()), rgb(0xffffff), None, true));
        }
        if it.is_archive {
            out.push(ui::tag("アーカイブ", Some(ui::line()), ui::muted(), None, false));
        }
        match a.key {
            "new" => out.push(ui::tag(a.label, Some(ui::accent_soft()), ui::accent_strong(), None, true)),
            "latest" => out.push(ui::tag(a.label, Some(ui::surface2()), ui::muted(), Some(ui::line()), false)),
            "error" => out.push(ui::tag(a.label, Some(ui::warn_soft()), ui::warn(), None, false)),
            "" => {}
            _ => out.push(ui::tag(a.label, Some(ui::line()), ui::muted(), None, false)),
        }
        if a.patch {
            out.push(ui::tag("翻訳あり", Some(ui::ok_soft()), ui::ok_color(), None, true));
        }
        if !mark.is_empty() {
            let (fg, edge) = match it.mark.as_str() {
                "playing" => (ui::accent_strong(), ui::accent()),
                "cleared" => (ui::ok_color(), ui::ok_color()),
                "dropped" => (ui::faint_color(), ui::line_strong()),
                _ => (ui::text(), ui::line_strong()),
            };
            out.push(ui::tag(mark.to_string(), None, fg, Some(edge), false));
        }
        out
    }

    /// DLsite・AS・ほかの画面へのリンク
    fn links(&self, i: usize, it: &Item, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().gap_1();
        if !it.code.is_empty() {
            let url = m::dlsite_url(&it.code);
            row = row.child(
                Button::new(("dlsite", i))
                    .label("DLsite")
                    .xsmall()
                    .ghost()
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
            );
        }
        if let Some(url) = it.as_info.as_ref().and_then(|a| m::safe_url(&a.url)) {
            row = row.child(
                Button::new(("as", i))
                    .label("AS")
                    .xsmall()
                    .ghost()
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
            );
        }
        if m::as_state(it).key == "new" {
            row = row.child(
                Button::new(("to-updates", i))
                    .label("更新の画面へ")
                    .xsmall()
                    .ghost()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate("updates".into())))),
            );
        }
        if !it.code.is_empty() {
            let route = format!("dedupe?code={}", crate::api::encode(&it.code));
            row = row.child(
                Button::new(("to-dedupe", i))
                    .label("重なりを見る")
                    .xsmall()
                    .ghost()
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Navigate(route.clone())))),
            );
        }
        row
    }

    fn actions(&self, i: usize, it: &Item, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().gap_1();
        if !it.is_archive && it.exists {
            let key = it.key.clone();
            row = row.child(
                Button::new(("launch", i))
                    .label("起動")
                    .small()
                    .on_click(cx.listener(move |this, _, window, cx| this.launch(key.clone(), String::new(), window, cx))),
            );
        }
        if it.exists {
            let path = it.path.clone();
            row = row.child(
                Button::new(("folder", i))
                    .label("フォルダ")
                    .small()
                    .on_click(cx.listener(move |this, _, window, cx| this.open_folder(path.clone(), window, cx))),
            );
        }
        let key = it.key.clone();
        let editing = self.edit.as_deref() == Some(it.key.as_str());
        row.child(
            Button::new(("note", i))
                .label("印・メモ")
                .small()
                .when(editing, |b| b.primary())
                .on_click(cx.listener(move |this, _, window, cx| this.open_editor(key.clone(), window, cx))),
        )
    }

    fn small_faint(text: impl Into<SharedString>) -> Div {
        div().text_size(px(12.)).text_color(ui::faint_color()).truncate().child(text.into())
    }

    // ---------- 表 ----------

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
            .child(div().w(px(64.)).flex_none())
            .child(div().flex_1().child("作品"))
            .child(div().w(px(170.)).flex_none().child("AS・印"))
            .child(div().w(px(190.)).flex_none().child("大きさ・セーブ・遊んだ時間"))
            .child(div().w(px(200.)).flex_none())
    }

    fn table_row(&self, i: usize, now: NaiveDateTime, cx: &mut Context<Self>) -> AnyElement {
        let Some(it) = self.data.as_ref().and_then(|d| d.items.get(self.rows[i])) else {
            return div().into_any_element();
        };
        let facts = div()
            .w(px(190.))
            .flex_none()
            .flex()
            .flex_col()
            .text_size(px(12.))
            .child(div().child(if it.size >= 0 { m::size_text(it.size) } else { "—".into() }))
            .child(match &it.saves {
                Some(s) => div().child(format!("セーブ {}", m::save_text(s, now))),
                None => Self::small_faint("セーブなし"),
            })
            .children(m::play_lines(it, now).into_iter().map(|t| {
                if m::has_play_record(it) {
                    div().truncate().child(t)
                } else {
                    Self::small_faint(t)
                }
            }));
        div()
            .id(("row", i))
            .h(px(ROW_H))
            .w_full()
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .border_b_1()
            .border_color(ui::line())
            .when(!it.exists, |d| d.opacity(0.6))
            .child(Self::cover(it, px(64.).into(), px(48.).into(), 18.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(it.title.clone()))
                    .child(Self::small_faint(m::sub_line(it)))
                    .when(!it.memo.is_empty(), |d| {
                        d.child(div().text_size(px(12.)).truncate().child(it.memo.clone()))
                    })
                    .child(self.links(i, it, cx)),
            )
            .child(div().w(px(170.)).flex_none().flex().flex_wrap().gap_1().children(self.badges(it)))
            .child(facts)
            .child(div().w(px(200.)).flex_none().child(self.actions(i, it, cx)))
            .into_any_element()
    }

    // ---------- カード ----------

    fn card(&self, i: usize, now: NaiveDateTime, cx: &mut Context<Self>) -> AnyElement {
        let Some(it) = self.data.as_ref().and_then(|d| d.items.get(self.rows[i])) else {
            return div().flex_1().into_any_element();
        };
        let size = if it.size >= 0 {
            m::size_text(it.size)
        } else {
            "大きさ —".into()
        };
        let saves = it
            .saves
            .as_ref()
            .map(|s| format!(" ・ セーブ {}", m::save_text(s, now)))
            .unwrap_or_default();
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(ui::line())
            .overflow_hidden()
            .when(!it.exists, |d| d.opacity(0.6))
            .child(Self::cover(it, relative(1.).into(), px(170.).into(), 40.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .min_h_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).line_clamp(2).child(it.title.clone()))
                    .child(Self::small_faint(m::sub_line(it)))
                    .child(div().flex().flex_wrap().gap_1().children(self.badges(it)))
                    .child(Self::small_faint(format!("{size}{saves}")))
                    .child(Self::small_faint(m::play_lines(it, now).join("・")))
                    .when(!it.memo.is_empty(), |d| {
                        d.child(div().text_size(px(12.)).truncate().child(it.memo.clone()))
                    })
                    .child(self.actions(i, it, cx))
                    .child(self.links(i, it, cx)),
            )
            .into_any_element()
    }

    fn card_row(&self, r: usize, now: NaiveDateTime, cx: &mut Context<Self>) -> AnyElement {
        let cols = self.cols.max(1);
        let start = r * cols;
        let end = (start + cols).min(self.rows.len());
        div()
            .id(("card-row", r))
            .h(px(CARD_H))
            .w_full()
            .flex()
            .gap_3()
            .pb_3()
            .children((start..end).map(|i| self.card(i, now, cx)))
            // 最後の段の空き（カードの幅をほかの段とそろえる）
            .children((end..start + cols).map(|_| div().flex_1()))
            .into_any_element()
    }

    // ---------- 一覧の上の欄 ----------

    fn editor(&self, cx: &mut Context<Self>) -> Option<Div> {
        let it = self.item(self.edit.as_deref()?)?;
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(ui::border())
                .bg(ui::subtle())
                .child(format!("「{}」の印とメモ", it.title))
                .when_some(self.edit_mark.as_ref(), |d, st| d.child(div().w(px(160.)).child(Select::new(st))))
                .child(div().flex_1().min_w(px(240.)).child(Input::new(&self.memo)))
                .child(
                    Button::new("note-save")
                        .label("保存")
                        .small()
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| this.save_note(window, cx))),
                )
                .child(
                    Button::new("note-close")
                        .label("やめる")
                        .small()
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.edit = None;
                            cx.notify();
                        })),
                ),
        )
    }

    fn chooser(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (key, list) = self.choose.as_ref()?;
        let it = self.item(key)?;
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(ui::border())
                .bg(ui::subtle())
                .child(format!(
                    "「{}」で起動する exe を選んでください（次からはこれを起動します）",
                    it.title
                ))
                .children(list.iter().enumerate().map(|(i, exe)| {
                    let (key, exe2) = (key.clone(), exe.clone());
                    Button::new(("choose", i))
                        .label(exe.clone())
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| this.launch(key.clone(), exe2.clone(), window, cx)))
                }))
                .child(
                    Button::new("choose-close")
                        .label("やめる")
                        .small()
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.choose = None;
                            cx.notify();
                        })),
                ),
        )
    }

    fn job_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let job = self.job.as_ref()?;
        let pct = if job.total > 0 { job.done as f32 / job.total as f32 } else { 0. };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(ui::accent())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().child(job.message.clone()))
                        .when(job.total > 0, |d| d.child(format!("{} / {}", job.done, job.total)))
                        .child(
                            Button::new("job-cancel")
                                .label("やめる")
                                .small()
                                .disabled(job.cancel.load(Ordering::Relaxed))
                                .on_click(cx.listener(|this, _, _, cx| this.cancel_job(cx))),
                        ),
                )
                .child(
                    div()
                        .h(px(6.))
                        .w_full()
                        .rounded_full()
                        .bg(ui::line())
                        .child(div().h_full().rounded_full().bg(ui::accent()).w(relative(pct))),
                ),
        )
    }

    fn head(&self, d: &Data, cx: &mut Context<Self>) -> Div {
        let meta = d
            .scanned_at
            .map(|t| {
                format!(
                    "{} 作品 ・ {} に集めました",
                    d.items.len(),
                    m::when_text(Some(t), Local::now().naive_local())
                )
            })
            .unwrap_or_default();
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(ui::page_head("ライブラリ", meta))
            .child(div().flex_1())
            .when(d.scanned_at.is_some(), |h| {
                h.child(
                    Button::new("get-covers")
                        .label("表紙を取る")
                        .on_click(cx.listener(|this, _, window, cx| this.get_covers(window, cx))),
                )
                .child(
                    Button::new("collect-again")
                        .label("集め直す")
                        .on_click(cx.listener(|this, _, window, cx| this.collect(window, cx))),
                )
            })
    }

    fn notes(d: &Data) -> Vec<Div> {
        let mut out = Vec::new();
        if !d.missing_dirs.is_empty() {
            out.push(ui::faint(format!(
                "集めたときに見つからなかったゲームフォルダ：{}",
                d.missing_dirs.join("、")
            )));
        }
        if !d.unreadable_dirs.is_empty() {
            let bad = &d.unreadable_dirs;
            let mut shown = bad.iter().take(10).cloned().collect::<Vec<_>>().join("、");
            if bad.len() > 10 {
                shown.push_str(&format!("、ほか {} か所", bad.len() - 10));
            }
            out.push(ui::faint(format!(
                "集めたときに開けなかったフォルダ（この中の作品は出ていません）：{shown}"
            )));
        }
        if !d.as_received {
            out.push(ui::faint(
                "AS の結果はまだありません（「更新」の画面で「AS で更新を調べる」を押すと、新しい版・翻訳の有無が出ます）。",
            ));
        }
        out
    }

    fn tools(&self, d: &Data, cx: &mut Context<Self>) -> Div {
        let view_button = |id: &'static str, label: &'static str, v: View, cx: &mut Context<Self>| {
            Button::new(id)
                .label(label)
                .small()
                .when(self.view == v, |b| b.primary())
                .when(self.view != v, |b| b.ghost())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.view = v;
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }))
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(div().w(px(280.)).child(Input::new(&self.search)))
            .child(div().w(px(200.)).child(Select::new(&self.show_select)))
            .when_some(self.mark_select.as_ref(), |t, st| t.child(div().w(px(140.)).child(Select::new(st))))
            .child(div().w(px(220.)).child(Select::new(&self.sort_select)))
            .child(view_button("view-table", "表", View::Table, cx))
            .child(view_button("view-cards", "カード", View::Cards, cx))
            .child(ui::faint(m::count_text(self.rows.len(), d.items.len())))
    }

    fn list(&self, d: &Data, cx: &mut Context<Self>) -> AnyElement {
        if self.rows.is_empty() {
            // 集めた作品が 0 件なのと、絞り込みで 0 件なのとで、することが違う
            let text = if d.items.is_empty() {
                "ゲームフォルダに作品が見つかりませんでした。設定のゲームフォルダが合っているか確かめて、「集め直す」を押してください。"
            } else {
                "当てはまる作品はありません。言葉や絞り込みを変えてください。"
            };
            return div().p_4().child(ui::help(text)).into_any_element();
        }
        match self.view {
            View::Table => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(Self::table_head())
                .child(
                    uniform_list(
                        "library-rows",
                        self.rows.len(),
                        cx.processor(|this, range: Range<usize>, _, cx| {
                            let now = Local::now().naive_local();
                            range.map(|i| this.table_row(i, now, cx)).collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(&self.scroll)
                    .flex_1(),
                )
                .into_any_element(),
            View::Cards => {
                let n = self.rows.len().div_ceil(self.cols.max(1));
                div()
                    .flex_1()
                    .min_h_0()
                    .child(
                        uniform_list(
                            "library-cards",
                            n,
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                let now = Local::now().naive_local();
                                range.map(|r| this.card_row(r, now, cx)).collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .size_full(),
                    )
                    .into_any_element()
            }
        }
    }
}

impl Render for LibraryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // カードの 1 段の数は、窓の幅から決める
        let width = f32::from(window.viewport_size().width) - SIDE;
        self.cols = ((width + 12.) / (CARD_W + 12.)).floor().max(1.) as usize;

        let root = div().size_full().flex().flex_col().gap_3();
        let Some(d) = self.data.as_ref() else {
            return root
                .child(ui::page_head("ライブラリ", ""))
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
        let root = root
            .child(self.head(d, cx))
            .children(self.job_bar(cx))
            .when_some(self.status.clone(), |r, (t, ok)| r.child(ui::status_line(t, ok)));
        if d.scanned_at.is_none() {
            return root
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_4()
                        .rounded_lg()
                        .border_1()
                        .border_color(ui::line())
                        .child(ui::help(
                            "まだ作品を集めていません。「作品を集める」で、設定のゲームフォルダから持っている作品を集めます（番号のない作品やアーカイブも入ります）。",
                        ))
                        .child(div().child(Button::new("collect").label("作品を集める").primary().on_click(
                            cx.listener(|this, _, window, cx| this.collect(window, cx)),
                        ))),
                )
                .into_any_element();
        }
        root.children(Self::notes(d))
            .child(self.tools(d, cx))
            .children(self.editor(cx))
            .children(self.chooser(cx))
            .child(self.list(d, cx))
            .into_any_element()
    }
}
