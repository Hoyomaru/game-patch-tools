// 「照らし合わせ」の画面（web/pages/check.js と同じ中身）：気になるリストとゲームフォルダを照らし合わせ、持っている作品のブックマークを消す。
// 候補が合っている・別の作品だと覚える・持っていない作品を AS で検索する・AS で見つかった作品をフォルダにまとめる。
// web 版との違い：
// - AS のページは Edge で開く（AS Patch Finder は Edge の拡張機能）。作品名はいつもクリップボードに入る
// - AS の結果（TSV）は選ぶ窓で選ぶ
// - 知らせ（web のトーストと帯）は、画面の上に並べて出す
// - 確かめる欄と、ブックマークを書き換える途中の欄は、画面の下（「消す」の帯の所）に出す（一覧を下まで見てから押すため）

use crate::api::{Api, open_in_edge};
use crate::bookmark_ops::{self, Write, WritePage};
use crate::check_model::{self as m, Data, Row, STATUSES};
use crate::job::{self, Job, JobPage};
use crate::library::Navigate;
use crate::library_model::{dlsite_url, safe_url, text, when_text};
use crate::ui;
use crate::updates_model::skipped_dirs_text;
use chrono::Local;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};
use std::collections::HashSet;

/// 一覧に最初に出す行の数（web の ROW_LIMIT と同じ）
const ROW_LIMIT: usize = 300;

/// 画面の上の帯（web の banner。key が同じものは置き換える）
struct Notice {
    key: &'static str,
    text: String,
    warn: bool,
}

/// 書き換える前に確かめる欄
enum Ask {
    /// 消す作品
    Delete(Vec<String>),
    /// AS で見つかった作品をまとめる（下見の番号）
    Move(String),
}

struct Asking {
    ask: Ask,
    title: String,
    lines: Vec<String>,
}

pub struct CheckPage {
    api: Api,
    data: Option<Data>,
    load_error: Option<String>,
    /// 絞り込んで並べた行（data.rows の番号）
    rows: Vec<usize>,
    search: Entity<InputState>,
    /// 判定の絞り込み（None なら全部）
    only: Option<&'static str>,
    limit: usize,
    /// 詳しい欄を開いている作品
    open: Option<String>,
    /// 消すチェックの付いた作品
    del: HashSet<String>,
    job: Option<Job>,
    write: Option<Write>,
    /// 今の書き換えの結果を出す帯の key（消す・移す）
    write_key: &'static str,
    asking: Option<Asking>,
    /// AS で見つかった作品をまとめる欄を開いている
    mover: bool,
    move_name: Entity<InputState>,
    /// トーストに当たる知らせ（文, うまくいったか）
    status: Option<(String, bool)>,
    notices: Vec<Notice>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Navigate> for CheckPage {}

impl JobPage for CheckPage {
    fn api(&self) -> &Api {
        &self.api
    }
    fn job(&mut self) -> &mut Option<Job> {
        &mut self.job
    }
}

impl WritePage for CheckPage {
    fn api(&self) -> &Api {
        &self.api
    }
    fn write(&mut self) -> &mut Option<Write> {
        &mut self.write
    }
    fn write_done(&mut self, report: Vec<String>, any_change: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !report.is_empty() {
            self.set_notice(self.write_key, report.join("\n"), !any_change);
        }
        // 消したら、ブックマークだけ読み直す（ゲームフォルダは変わっていないので、前回の候補を使う）
        if self.write_key == "delete-report" {
            self.run(true, true, window, cx);
        }
    }
}

impl CheckPage {
    pub fn new(api: Api, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("作品名・RJ 番号で絞り込む"));
        let move_name = cx.new(|cx| InputState::new(window, cx).default_value("ASで見つかった"));
        let subs = vec![
            cx.subscribe_in(&search, window, |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.limit = ROW_LIMIT;
                    this.refresh_rows(cx);
                }
            }),
            cx.subscribe_in(&move_name, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.move_preview(window, cx);
                }
            }),
        ];
        let mut page = CheckPage {
            api,
            data: None,
            load_error: None,
            rows: Vec::new(),
            search,
            only: None,
            limit: ROW_LIMIT,
            open: None,
            del: HashSet::new(),
            job: None,
            write: None,
            write_key: "",
            asking: None,
            mover: false,
            move_name,
            status: None,
            notices: Vec::new(),
            _subs: subs,
        };
        page.load(false, window, cx);
        page
    }

    // ---------- 読む ----------

    /// 読み直す（keep：判定が変わらなかった作品の「消す」のチェックを残す）
    pub fn load(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.load_error = None;
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_executor().spawn(async move { api.get("/api/check") }).await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(v) => this.set_data(Data::from_value(&v), keep, cx),
                    Err(e) => this.load_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_data(&mut self, d: Data, keep: bool, cx: &mut Context<Self>) {
        let prev = self.data.as_ref().filter(|_| keep).map(|p| p.rows.as_slice());
        self.del = m::keep_checks(&d.rows, prev, &self.del);
        if let Some(code) = &self.open
            && !d.rows.iter().any(|r| r.code == *code)
        {
            self.open = None;
        }
        self.data = Some(d);
        self.refresh_rows(cx);
    }

    fn refresh_rows(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        let text = self.search.read(cx).value().to_string();
        self.rows = m::shown_rows(&d.rows, &text, self.only);
        cx.notify();
    }

    fn set_notice(&mut self, key: &'static str, text: String, warn: bool) {
        self.notices.retain(|n| n.key != key);
        if !text.is_empty() {
            self.notices.push(Notice { key, text, warn });
        }
    }

    /// 裏のスレッドで道順を呼び、答えで then を呼ぶ。失敗したら知らせに出す
    fn post(
        &mut self,
        path: &'static str,
        body: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Value, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { api.call("POST", path, Some(&body)) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(v) => then(this, v, window, cx),
                    Err(e) => this.status = Some((e, false)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---------- 照らし合わせる ----------

    /// reuse：前回の手元の候補を使う（ブックマークだけ読み直す）。keep：判定が変わらなかった作品のチェックを残す
    fn run(&mut self, reuse: bool, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.status = None;
        let title = if reuse {
            "照らし合わせ直しています…"
        } else {
            "気になるリストを読んでいます…"
        };
        job::start(
            self,
            "/api/check/run",
            json!({ "reuse": reuse }),
            title,
            window,
            cx,
            move |this, r, window, cx| match r {
                Ok(v) => {
                    let list = |k: &str| -> Vec<String> { v[k].as_array().map(|a| a.iter().map(text).collect()).unwrap_or_default() };
                    let skipped = skipped_dirs_text(
                        &list("missingDirs"),
                        &list("unreadableDirs"),
                        "（この中の作品は「持っていない」になっています）",
                    );
                    this.set_notice("check-missing", skipped, true);
                    this.load(keep, window, cx);
                }
                Err(e) => this.status = Some((e, false)),
            },
        );
    }

    /// この候補で合っている（same）・別の作品だと覚える
    fn link(&mut self, code: String, same: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.post(
            "/api/check/link",
            json!({ "code": code, "same": same }),
            window,
            cx,
            move |this, v, _, cx| {
                this.set_data(Data::from_value(&v), true, cx);
                this.status = Some((
                    if same {
                        "この候補で合っていると覚えました。"
                    } else {
                        "別の作品だと覚えました。"
                    }
                    .into(),
                    true,
                ));
            },
        );
    }

    // ---------- 持っていない作品を AS で検索 ----------

    /// 「RJ番号<TAB>作品名」をクリップボードへ（AS Patch Finder の「RJ番号を貼り付け…」で作品名でも探せる）。AS は Edge で開く
    fn search_not_owned(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        let rows: Vec<&Row> = d.rows.iter().filter(|r| r.status == "notowned").collect();
        if rows.is_empty() {
            self.status = Some(("「持っていない」作品がありません。".into(), false));
            cx.notify();
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(m::not_owned_clip(&rows)));
        let codes: Vec<&str> = rows.iter().map(|r| r.code.as_str()).collect();
        let url = m::as_search_url(&codes, &d.extension_version);
        let n = rows.len();
        if !self.api.app().args.no_browser {
            open_in_edge(url);
        }
        self.set_notice(
            "as-search",
            format!(
                "「持っていない」{n} 作品を AS で順番に検索します。Edge で開いた AS のページの上に出る「自動検索」の「開始」を押してください。\nRJ番号で見つからない作品を作品名でも探すときは、開始の前に「RJ番号を貼り付け…」を押して Ctrl+V で貼り付け、「このリストにする」を押してください（作品名をクリップボードにコピーしてあります）。"
            ),
            false,
        );
        cx.notify();
    }

    // ---------- 消す ----------

    fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.data else { return };
        let codes: Vec<String> = d
            .rows
            .iter()
            .filter(|r| self.del.contains(&r.code))
            .map(|r| r.code.clone())
            .collect();
        if codes.is_empty() {
            return;
        }
        let maybe = d.rows.iter().filter(|r| self.del.contains(&r.code) && r.status == "maybe").count();
        let hidden = self.hidden_checks(d);
        self.asking = Some(Asking {
            title: format!("{} 作品のブックマークを消します", codes.len()),
            lines: m::delete_lines(&d.bookmark_folder, maybe, hidden),
            ask: Ask::Delete(codes),
        });
        cx.notify();
    }

    /// チェックした作品のうち、絞り込みで今は表に出ていないものの数
    fn hidden_checks(&self, d: &Data) -> usize {
        let visible: HashSet<&str> = self.rows.iter().map(|&i| d.rows[i].code.as_str()).collect();
        self.del.iter().filter(|c| !visible.contains(c.as_str())).count()
    }

    /// 確かめる欄で決めるボタンを押した
    fn answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.asking.take() else { return };
        self.status = None;
        match a.ask {
            Ask::Delete(codes) => {
                self.write_key = "delete-report";
                bookmark_ops::start(self, "/api/check/delete", json!({ "codes": codes }), "消しました", window, cx);
            }
            Ask::Move(plan_id) => {
                self.write_key = "move-report";
                bookmark_ops::start(self, "/api/as-move/apply", json!({ "planId": plan_id }), "移しました", window, cx);
            }
        }
        cx.notify();
    }

    // ---------- AS で見つかった作品をフォルダにまとめる ----------
    // 「持っていない作品を AS で検索」の結果（AS Patch Finder で保存した TSV）を読み込み、見つかった作品をサブフォルダへ移す

    fn move_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.write.is_some() {
            return;
        }
        let name = self.move_name.read(cx).value().to_string();
        self.status = None;
        self.post("/api/as-move/preview", json!({ "name": name }), window, cx, |this, p, _, _| {
            let mut lines = Vec::new();
            if p["created"].as_bool() == Some(true) {
                lines.push("フォルダはまだないので作ります。".to_string());
            }
            let skipped = p["skippedMark"].as_i64().unwrap_or(0);
            if skipped > 0 {
                lines.push(format!("「見送り」の印を付けた {skipped} 作品は移しません。"));
            }
            lines.push("移す前にバックアップを取ります。".into());
            this.asking = Some(Asking {
                title: format!(
                    "「{} / {}」に {} 作品のブックマークを移します",
                    text(&p["folder"]),
                    text(&p["name"]),
                    p["moved"].as_i64().unwrap_or(0)
                ),
                lines,
                ask: Ask::Move(text(&p["planId"])),
            });
        });
    }

    /// AS Patch Finder で保存した結果（TSV）を読み込む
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
                    let res = api.call("POST", "/api/check/as-import", Some(&json!({ "text": text })))?;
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
                        this.load(true, window, cx);
                    }
                    Ok(None) => {}
                    Err(e) => this.status = Some((e, false)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_folder(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.post("/api/open-folder", json!({ "path": path }), window, cx, |_, _, _, _| {});
    }

    // ---------- 描く ----------

    fn run_button(&self, id: &'static str, ran: bool, cx: &mut Context<Self>) -> Button {
        Button::new(id)
            .label(if ran { "照らし合わせ直す" } else { "照らし合わせる" })
            .primary()
            .disabled(self.job.is_some() || self.write.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.run(false, false, window, cx)))
    }

    fn head(&self, d: &Data, cx: &mut Context<Self>) -> Div {
        let meta = if d.ran {
            format!(
                "{}　・　気になるリスト {} 作品　・　手元 {} 件",
                when_text(d.ran_at, Local::now().naive_local()),
                d.wish_count,
                d.cand_count
            )
        } else {
            String::new()
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(ui::page_head("照らし合わせ", meta))
            .child(div().flex_1())
            .when(d.ran, |h| h.child(div().w(px(240.)).child(Input::new(&self.search))))
            .child(self.run_button("run", d.ran, cx))
    }

    fn settings_line(d: &Data, cx: &mut Context<Self>) -> Div {
        let folder = if d.bookmark_folder.is_empty() {
            "ブックマーク全体"
        } else {
            d.bookmark_folder.as_str()
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(ui::faint(format!(
                "ブックマークのフォルダ：{folder}　・　ゲームフォルダ {} か所　・　判定の厳しさ {:.2}",
                d.game_dir_count, d.threshold
            )))
            .child(
                Button::new("to-settings")
                    .label("設定で変える")
                    .xsmall()
                    .ghost()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Navigate("settings".into())))),
            )
    }

    fn chips(&self, d: &Data, cx: &mut Context<Self>) -> Div {
        let n = m::summary(&d.rows);
        let mut row = div().flex().flex_wrap().items_center().gap_2();
        for (i, key) in STATUSES.into_iter().enumerate() {
            let on = self.only == Some(key);
            row = row.child(
                Button::new(("chip", i))
                    .label(format!("{} {}", m::status_label(key), n[i]))
                    .small()
                    .when(on, |b| b.primary())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.only = if this.only == Some(key) { None } else { Some(key) };
                        this.limit = ROW_LIMIT;
                        this.refresh_rows(cx);
                    })),
            );
        }
        row.child(div().flex_1())
            .child(
                Button::new("as-search")
                    .label("持っていない作品を AS で検索")
                    .small()
                    .disabled(n[2] == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.search_not_owned(cx))),
            )
            .child(
                Button::new("as-move")
                    .label("AS で見つかった作品をまとめる…")
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.mover = true;
                        this.move_name.update(cx, |st, cx| st.focus(window, cx));
                        cx.notify();
                    })),
            )
    }

    fn mover_box(&self, cx: &mut Context<Self>) -> Div {
        ui::confirm_box(
            "AS で見つかった作品をフォルダにまとめる",
            &["AS で見つかった「持っていない」「たぶん」の作品のブックマークを、ブックマークのフォルダの中のサブフォルダに移します（気になるリストからは外れません）。AS の欄が空なら、先に AS Patch Finder で保存した結果を読み込んでください。".into()],
        )
        .child(ui::label("まとめる先のフォルダ名"))
        .child(
            ui::buttons()
                .child(div().w(px(220.)).child(Input::new(&self.move_name)))
                .child(
                    Button::new("move-preview")
                        .label("下見して移す…")
                        .small()
                        .primary()
                        .disabled(self.write.is_some())
                        .on_click(cx.listener(|this, _, window, cx| this.move_preview(window, cx))),
                )
                .child(
                    Button::new("move-tsv")
                        .label("AS の結果（TSV）を読み込む…")
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.read_tsv(window, cx))),
                )
                .child(Button::new("move-close").label("閉じる").small().ghost().on_click(cx.listener(|this, _, _, cx| {
                    this.mover = false;
                    cx.notify();
                }))),
        )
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

    fn table_head(has_as: bool) -> Div {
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
            .child(div().w(px(150.)).flex_none().child("判定"))
            .child(div().flex_1().child("作品"))
            .child(div().w(px(240.)).flex_none().child("手元の候補"))
            .child(div().w(px(44.)).flex_none().child("似かた"))
            .when(has_as, |d| d.child(div().w(px(120.)).flex_none().child("AS")))
            .child(div().w(px(36.)).flex_none().child("消す"))
    }

    fn status_tag(r: &Row) -> Div {
        let (bg, fg) = match r.status.as_str() {
            "owned" => (ui::ok_soft(), ui::ok_color()),
            "maybe" => (ui::warn_soft(), ui::warn()),
            _ => (ui::subtle(), ui::muted()),
        };
        let label = format!("{}{}", m::status_label(&r.status), if r.confirmed { "（確かめた）" } else { "" });
        ui::tag(label, Some(bg), fg, None, true)
    }

    fn row_line(&self, ix: usize, r: &Row, d: &Data, has_as: bool, cx: &mut Context<Self>) -> Div {
        let is_open = self.open.as_deref() == Some(r.code.as_str());
        let code = r.code.clone();
        let cand = if !r.match_name.is_empty() {
            div().truncate().child(r.match_name.clone())
        } else if !r.near.is_empty() {
            div()
                .truncate()
                .text_color(ui::faint_color())
                .child(format!("いちばん近い {}", r.near))
        } else {
            div().text_color(ui::faint_color()).child("—")
        };
        let del: AnyElement = if r.status == "notowned" {
            div().into_any_element()
        } else {
            let c = r.code.clone();
            Checkbox::new(("del", ix))
                .checked(self.del.contains(&r.code))
                .disabled(self.write.is_some())
                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                    if *on {
                        this.del.insert(c.clone());
                    } else {
                        this.del.remove(&c);
                    }
                    cx.notify();
                }))
                .into_any_element()
        };
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_2()
            .border_b_1()
            .border_color(ui::line())
            .when(is_open, |d| d.bg(ui::surface2()))
            .child(div().w(px(150.)).flex_none().child(Self::status_tag(r)))
            .child(
                div()
                    .id(("toggle", ix))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open = if this.open.as_deref() == Some(code.as_str()) {
                            None
                        } else {
                            Some(code.clone())
                        };
                        cx.notify();
                    }))
                    .child(div().text_color(ui::faint_color()).child(if is_open { "▾" } else { "▸" }))
                    .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(r.title.clone()))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(ui::faint_color())
                            .child(r.code.clone()),
                    ),
            )
            .child(div().w(px(240.)).flex_none().min_w_0().child(cand))
            .child(
                div()
                    .w(px(44.))
                    .flex_none()
                    .child(if r.has_cand() { m::score_word(r.score, d.threshold) } else { "" }),
            )
            .when(has_as, |line| {
                line.child(
                    div()
                        .w(px(120.))
                        .flex_none()
                        .truncate()
                        .child(r.as_cell.as_ref().map(m::as_text).unwrap_or_default()),
                )
            })
            .child(div().w(px(36.)).flex_none().child(del))
    }

    fn detail(&self, r: &Row, cx: &mut Context<Self>) -> Div {
        let path = r.path().to_string();
        let place_label = if !r.match_path.is_empty() {
            "手元の候補の場所"
        } else if !r.near_path.is_empty() {
            "いちばん近い候補の場所"
        } else {
            "手元の候補"
        };
        let dlsite = safe_url(&r.url).unwrap_or_else(|| dlsite_url(&r.code));
        let thread = r.as_cell.as_ref().and_then(|a| safe_url(&a.url));
        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(ui::label(place_label))
            .child(div().text_size(px(12.)).child(if path.is_empty() {
                "似た名前のものが見つかりませんでした。".to_string()
            } else {
                path.clone()
            }))
            .child(
                ui::buttons()
                    .mt_1()
                    .when(!path.is_empty(), |b| {
                        let p = path.clone();
                        b.child(
                            Button::new("d-folder")
                                .label("フォルダを開く")
                                .small()
                                .on_click(cx.listener(move |this, _, window, cx| this.open_folder(p.clone(), window, cx))),
                        )
                    })
                    .child(
                        Button::new("d-dlsite")
                            .label("DLsite")
                            .small()
                            .ghost()
                            .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&dlsite))),
                    )
                    .when_some(thread, |b, url| {
                        b.child(
                            Button::new("d-thread")
                                .label("AS のスレッド")
                                .small()
                                .ghost()
                                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url))),
                        )
                    }),
            );
        let (c1, c2) = (r.code.clone(), r.code.clone());
        let right = (!path.is_empty()).then(|| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(ui::label("この候補は"))
                .child(
                    ui::buttons()
                        .child(
                            Button::new("d-same")
                                .label("この作品で合っている")
                                .small()
                                .on_click(cx.listener(move |this, _, window, cx| this.link(c1.clone(), true, window, cx))),
                        )
                        .child(
                            Button::new("d-other")
                                .label("別の作品")
                                .small()
                                .on_click(cx.listener(move |this, _, window, cx| this.link(c2.clone(), false, window, cx))),
                        ),
                )
                .child(ui::faint(format!(
                    "似かた {}（{}）。覚えた対応は、次から照らし合わせに使います。",
                    r.score,
                    if r.how.is_empty() { "—" } else { r.how.as_str() }
                )))
        });
        div()
            .flex()
            .gap_6()
            .p_3()
            .border_b_1()
            .border_color(ui::line())
            .bg(ui::surface2())
            .child(left)
            .children(right)
    }

    fn table(&self, d: &Data, cx: &mut Context<Self>) -> Div {
        if self.rows.is_empty() {
            return Self::empty_box().child(ui::help("当てはまる作品はありません。"));
        }
        let has_as = d.has_as();
        let mut list = div().flex().flex_col().child(Self::table_head(has_as));
        for &ix in self.rows.iter().take(self.limit) {
            let r = &d.rows[ix];
            list = list.child(self.row_line(ix, r, d, has_as, cx));
            if self.open.as_deref() == Some(r.code.as_str()) {
                list = list.child(self.detail(r, cx));
            }
        }
        let rest = self.rows.len().saturating_sub(self.limit);
        list.when(rest > 0, |l| {
            l.child(
                div().mt_2().child(
                    Button::new("more")
                        .label(format!("残りも表示（{rest} 作品）"))
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.limit = usize::MAX;
                            cx.notify();
                        })),
                ),
            )
        })
    }

    /// 画面の下：確かめる欄・書き換えの途中の欄・「消す」の帯
    fn dock(&self, d: &Data, cx: &mut Context<Self>) -> Option<Div> {
        if let Some(w) = &self.write {
            return Some(bookmark_ops::panel(w, cx));
        }
        if let Some(a) = &self.asking {
            let ok = match a.ask {
                Ask::Delete(_) => "消す",
                Ask::Move(_) => "移す",
            };
            return Some(
                ui::confirm_box(a.title.clone(), &a.lines).child(
                    ui::buttons()
                        .child(
                            Button::new("ask-ok")
                                .label(ok)
                                .small()
                                .primary()
                                .on_click(cx.listener(|this, _, window, cx| this.answer(window, cx))),
                        )
                        .child(
                            Button::new("ask-cancel")
                                .label("やめる")
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.asking = None;
                                    cx.notify();
                                })),
                        ),
                ),
            );
        }
        let n = self.del.len();
        if n == 0 || !d.ran {
            return None;
        }
        let hidden = self.hidden_checks(d);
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
                .child(format!(
                    "チェックした {n} 作品{}",
                    if hidden > 0 {
                        format!("（表示していない {hidden} 作品を含む）")
                    } else {
                        String::new()
                    }
                ))
                .child(div().flex_1())
                .child(if d.can_delete {
                    Button::new("delete")
                        .label("ブックマークから消す…")
                        .primary()
                        .disabled(self.job.is_some())
                        .on_click(cx.listener(|this, _, _, cx| this.confirm_delete(cx)))
                        .into_any_element()
                } else {
                    ui::faint(d.delete_note.clone()).into_any_element()
                }),
        )
    }
}

impl Render for CheckPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().size_full().flex().flex_col().gap_3();
        let Some(d) = self.data.as_ref() else {
            return root
                .child(ui::page_head("照らし合わせ", ""))
                .map(|r| match &self.load_error {
                    Some(e) => r.child(ui::error_text(e.clone())).child(
                        div().child(
                            Button::new("reload")
                                .label("読み直す")
                                .on_click(cx.listener(|this, _, window, cx| this.load(false, window, cx))),
                        ),
                    ),
                    None => r.child(ui::faint("読み込んでいます…")),
                })
                .into_any_element();
        };
        let body = div()
            .id("check-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.head(d, cx))
            .child(Self::settings_line(d, cx))
            .children(self.job.as_ref().map(|j| job::bar(j, cx)))
            .when_some(self.status.clone(), |r, (t, ok)| r.child(ui::status_line(t, ok)))
            .children(self.notices(cx))
            .map(|r| {
                if !d.ran {
                    r.child(
                        Self::empty_box()
                            .child(ui::help(
                                "気になるリスト（ブラウザのブックマークなど）の作品を、ゲームフォルダの中と照らし合わせて、持っているかどうかを判定します。",
                            ))
                            .child(div().child(self.run_button("run-empty", false, cx))),
                    )
                } else {
                    r.child(self.chips(d, cx))
                        .when(self.mover, |r| r.child(self.mover_box(cx)))
                        .child(self.table(d, cx))
                }
            });
        root.child(body).children(self.dock(d, cx)).into_any_element()
    }
}
