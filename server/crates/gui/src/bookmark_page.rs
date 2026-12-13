// 「ブックマーク」の画面（web/pages/bookmarks.js と同じ中身）：URL をまとめて追加・バックアップから戻す。
// web 版との違い：
// - 書き込み先・戻し先（ブックマークが複数あるとき）は、選ぶ欄ではなくボタンで選ぶ
// - 「ファイルから読み込む…」は Windows の選ぶ窓で選ぶ
// - 確かめる欄と書き換えの途中の欄（拡張機能の入れ方・Edge の手順）は、画面の下に出す
// - Edge のブックマークを戻すとき、この画面は Edge ではないので閉じなくてよい（web 版は「この画面も閉じてください」）

use crate::api::Api;
use crate::bookmark_ops::{self, Write, WritePage, file_label};
use crate::bookmark_page_model::{self as m, Backup, Backups};
use crate::job::{self, Job, JobPage};
use crate::library_model::when_text;
use crate::ui;
use chrono::Local;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};
use std::time::Duration;

/// 一覧に出すバックアップの数（web と同じ）
const BACKUP_LIMIT: usize = 30;

/// 戻す別プロセスを待っている間、状態を確かめる間（web と同じ）
const POLL_EVERY: Duration = Duration::from_secs(3);

enum Ask {
    /// まとめて追加する（下見の planId）
    Add(String),
    /// バックアップで戻す（名前, 戻し先）
    Restore(String, String),
}

struct Asking {
    ask: Ask,
    title: String,
    lines: Vec<String>,
    ok: &'static str,
}

pub struct BookmarksPage {
    api: Api,
    backups: Option<Backups>,
    load_error: Option<String>,
    text_input: Entity<TextareaState>,
    fetch_titles: bool,
    skip_owned: bool,
    /// 書き込み先・戻し先（targets の位置）
    add_target: usize,
    restore_target: usize,
    job: Option<Job>,
    write: Option<Write>,
    asking: Option<Asking>,
    /// トーストに当たる知らせ（文, うまくいったか）
    status: Option<(String, bool)>,
    /// web の帯（文, 気をつけることか）
    notice: Option<(String, bool)>,
    /// 戻す別プロセスを待っている間の見張り（入れ替えると前のものは止まる）
    _poll: Option<Task<()>>,
}

impl JobPage for BookmarksPage {
    fn api(&self) -> &Api {
        &self.api
    }
    fn job(&mut self) -> &mut Option<Job> {
        &mut self.job
    }
}

impl WritePage for BookmarksPage {
    fn api(&self) -> &Api {
        &self.api
    }
    fn write(&mut self) -> &mut Option<Write> {
        &mut self.write
    }
    fn write_done(&mut self, report: Vec<String>, any_change: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !report.is_empty() {
            self.notice = Some((report.join("\n"), !any_change));
        }
        if any_change {
            self.text_input.update(cx, |st, cx| st.set_value("", window, cx));
        }
        self.load(window, cx);
    }
}

impl BookmarksPage {
    pub fn new(api: Api, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("DLsite の作品URLを貼り付けてください（1 行に 1 つ。ほかの文字が混ざっていても大丈夫です）")
                .rows(8)
        });
        let mut page = BookmarksPage {
            api,
            backups: None,
            load_error: None,
            text_input,
            fetch_titles: true,
            skip_owned: true,
            add_target: 0,
            restore_target: 0,
            job: None,
            write: None,
            asking: None,
            status: None,
            notice: None,
            _poll: None,
        };
        page.load(window, cx);
        page
    }

    // ---------- 読む ----------

    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_executor().spawn(async move { api.get("/api/backups") }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(v) => {
                        this.load_error = None;
                        this.set_backups(Backups::from_value(&v), window, cx);
                    }
                    Err(e) => this.load_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_backups(&mut self, b: Backups, window: &mut Window, cx: &mut Context<Self>) {
        if self.add_target >= b.targets.len() {
            self.add_target = 0;
        }
        if self.restore_target >= b.targets.len() {
            self.restore_target = 0;
        }
        // 戻す別プロセスが待っている間は、状態が変わったら読み直す
        self._poll = b.restore.as_ref().filter(|r| r.waiting()).map(|_| {
            let was = b.restore_raw.clone();
            let api = self.api.clone();
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(POLL_EVERY).await;
                    let a = api.clone();
                    let now = cx.background_executor().spawn(async move { a.get("/api/backups") }).await;
                    if let Ok(v) = now
                        && v["restore"] != was
                    {
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.set_backups(Backups::from_value(&v), window, cx);
                            cx.notify();
                        });
                        break;
                    }
                }
            })
        });
        self.backups = Some(b);
    }

    fn target(&self, ix: usize) -> String {
        self.backups.as_ref().and_then(|b| b.targets.get(ix).cloned()).unwrap_or_default()
    }

    /// 裏のスレッドで道順を呼び、答えで then を呼ぶ。失敗したら知らせる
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

    // ---------- まとめて追加 ----------

    /// ファイルを選んで、中身を入れた文の後ろに足す
    fn read_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let picked = api.call(
                        "POST",
                        "/api/pick-file",
                        Some(&json!({ "title": "読み込むファイルを選ぶ（Session Buddy のエクスポートなど）" })),
                    )?;
                    let Some(path) = picked["path"].as_str().filter(|p| !p.is_empty()) else {
                        return Ok(None);
                    };
                    let bytes = std::fs::read(path).map_err(|e| format!("読めません: {e}"))?;
                    Ok::<_, String>(Some(String::from_utf8_lossy(&bytes).into_owned()))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(Some(add)) => this.text_input.update(cx, |st, cx| {
                        let v = m::append_text(&st.value(), &add);
                        st.set_value(v, window, cx);
                    }),
                    Ok(None) => {}
                    Err(e) => this.status = Some((e, false)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.write.is_some() || self.asking.is_some() {
            return;
        }
        self.status = None;
        self.notice = None;
        let body = json!({
            "text": self.text_input.read(cx).value().to_string(),
            "fetchTitles": self.fetch_titles,
            "skipOwned": self.skip_owned,
            "target": self.target(self.add_target),
        });
        job::start(
            self,
            "/api/bulk-add/preview",
            body,
            "下見しています…",
            window,
            cx,
            |this, r, _, _| match r {
                Ok(p) => {
                    let lines = m::preview_lines(&p);
                    let added = p["added"].as_i64().unwrap_or(0);
                    if added == 0 {
                        this.notice = Some((m::nothing_text(&lines), false));
                    } else {
                        this.asking = Some(Asking {
                            ask: Ask::Add(crate::library_model::text(&p["planId"])),
                            title: format!("「{}」に {added} 作品を追加します", crate::library_model::text(&p["folder"])),
                            lines,
                            ok: "追加する",
                        });
                    }
                }
                Err(e) => this.status = Some((e, false)),
            },
        );
    }

    // ---------- バックアップから戻す ----------

    fn confirm_restore(&mut self, b: &Backup, cx: &mut Context<Self>) {
        if self.write.is_some() {
            return;
        }
        let file = self.target(self.restore_target);
        self.status = None;
        self.asking = Some(Asking {
            ask: Ask::Restore(b.name.clone(), file.clone()),
            title: "このバックアップでブックマークを上書きします".into(),
            lines: m::restore_lines(b, &file, Local::now().naive_local()),
            ok: "戻す",
        });
        cx.notify();
    }

    fn answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.asking.take() else { return };
        if yes {
            match a.ask {
                Ask::Add(plan_id) => bookmark_ops::start(
                    self,
                    "/api/bulk-add/apply",
                    json!({ "planId": plan_id }),
                    "追加しました",
                    window,
                    cx,
                ),
                Ask::Restore(name, target) => {
                    self.post(
                        "/api/backups/restore",
                        json!({ "name": name, "target": target }),
                        window,
                        cx,
                        |this, r, window, cx| {
                            this.notice = Some(m::restore_result(&r));
                            this.load(window, cx);
                        },
                    );
                }
            }
        }
        cx.notify();
    }

    fn cancel_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.post("/api/backups/restore-cancel", json!({}), window, cx, |this, _, window, cx| {
            this.load(window, cx)
        });
    }

    // ---------- 描く ----------

    /// 書き込み先・戻し先を選ぶボタン（ブックマークが複数あるときだけ）
    fn target_buttons(&self, id: &'static str, label: &'static str, restore: bool, cx: &mut Context<Self>) -> Option<Div> {
        let b = self.backups.as_ref()?;
        if b.targets.len() < 2 {
            return None;
        }
        let now = if restore { self.restore_target } else { self.add_target };
        let mut row = ui::buttons().child(ui::label(label));
        for (i, t) in b.targets.iter().enumerate() {
            row = row.child(
                Button::new((id, i))
                    .label(file_label(t))
                    .small()
                    .when(i == now, |b| b.primary())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if restore {
                            this.restore_target = i;
                        } else {
                            this.add_target = i;
                        }
                        cx.notify();
                    })),
            );
        }
        Some(row)
    }

    fn check_line(
        id: &'static str,
        on: bool,
        label: &'static str,
        cx: &mut Context<Self>,
        set: impl Fn(&mut Self, bool) + 'static,
    ) -> impl IntoElement {
        Checkbox::new(id)
            .checked(on)
            .label(label)
            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                set(this, *on);
                cx.notify();
            }))
    }

    fn add_card(&self, cx: &mut Context<Self>) -> Div {
        let busy = self.job.is_some() || self.write.is_some() || self.asking.is_some();
        ui::card("URL をまとめて追加")
            .child(ui::help(
                "貼り付けた DLsite の作品を、設定で選んだブックマークのフォルダに追加します。Session Buddy のエクスポートなどは「ファイルから読み込む」でも入れられます。",
            ))
            .child(div().font_family("Consolas").text_size(px(13.)).child(Textarea::new(&self.text_input)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(Self::check_line(
                        "fetch-titles",
                        self.fetch_titles,
                        "作品名がわからないものは DLsite から取ってくる（送るのは RJ番号だけ）",
                        cx,
                        |this, on| this.fetch_titles = on,
                    ))
                    .child(Self::check_line(
                        "skip-owned",
                        self.skip_owned,
                        "すでに持っている作品は追加しない（ゲームフォルダで判定）",
                        cx,
                        |this, on| this.skip_owned = on,
                    )),
            )
            .children(self.target_buttons("add-target", "書き込み先", false, cx))
            .child(
                ui::buttons()
                    .child(
                        Button::new("preview")
                            .label("下見して追加する…")
                            .primary()
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.preview(window, cx))),
                    )
                    .child(
                        Button::new("read-file")
                            .label("ファイルから読み込む…")
                            .on_click(cx.listener(|this, _, window, cx| this.read_file(window, cx))),
                    ),
            )
    }

    fn restore_state(&self, b: &Backups, cx: &mut Context<Self>) -> Option<Div> {
        let r = b.restore.as_ref()?;
        if r.waiting() {
            return Some(
                ui::confirm_box(
                    format!("Edge が全部終わるのを待っています。終わったら {} で戻します。", r.source),
                    &[],
                )
                .child(
                    ui::buttons().child(
                        Button::new("restore-cancel")
                            .label("戻すのをやめる")
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.cancel_restore(window, cx))),
                    ),
                ),
            );
        }
        let (t, warn) = m::restore_state_text(r, Local::now().naive_local())?;
        Some(div().text_color(if warn { ui::warn() } else { ui::muted() }).child(t))
    }

    fn backup_card(&self, b: &Backups, cx: &mut Context<Self>) -> Div {
        let now = Local::now().naive_local();
        let busy = self.write.is_some() || self.asking.is_some();
        let mut card = ui::card("バックアップから戻す")
            .child(ui::help(
                "消す・追加する・まとめる前に取ったバックアップで、ブックマークを元に戻します。Edge のブックマークは、Edge を全部閉じたときに戻します。同期がオンの Edge では戻せません（同期で今の状態に戻されるため。Edge の「お気に入り」→「削除したお気に入りの復元」を使ってください）。",
            ))
            .children(self.restore_state(b, cx))
            .children(self.target_buttons("restore-target", "戻し先", true, cx));
        if b.items.is_empty() {
            card = card.child(ui::faint("バックアップはまだありません。"));
        } else {
            card = card.children(b.items.iter().take(BACKUP_LIMIT).enumerate().map(|(i, x)| {
                let item = x.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .border_b_1()
                    .border_color(ui::line())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("{}　{}", when_text(x.at, now), x.name)),
                    )
                    .child(
                        Button::new(("restore", i))
                            .label("戻す…")
                            .small()
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| this.confirm_restore(&item, cx))),
                    )
            }));
            if b.items.len() > BACKUP_LIMIT {
                card = card.child(ui::faint(format!(
                    "ほかに {} 件あります（フォルダを開くと見られます）。",
                    b.items.len() - BACKUP_LIMIT
                )));
            }
        }
        card.child(
            ui::buttons().child(Button::new("open-backups").label("バックアップのフォルダを開く").on_click(
                cx.listener(|this, _, window, cx| this.post("/api/backups/open-folder", json!({}), window, cx, |_, _, _, _| {})),
            )),
        )
    }

    fn notice_box(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (t, warn) = self.notice.clone()?;
        Some(
            ui::notice(t, warn).child(
                div().mt_1().child(
                    Button::new("notice-close")
                        .label("閉じる")
                        .xsmall()
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.notice = None;
                            cx.notify();
                        })),
                ),
            ),
        )
    }

    /// 画面の下：書き換えの途中の欄か、確かめる欄
    fn dock(&self, cx: &mut Context<Self>) -> Option<Div> {
        if let Some(w) = &self.write {
            return Some(bookmark_ops::panel(w, cx));
        }
        let a = self.asking.as_ref()?;
        Some(
            ui::confirm_box(a.title.clone(), &a.lines).child(
                ui::buttons()
                    .child(
                        Button::new("ask-ok")
                            .label(a.ok)
                            .small()
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| this.answer(true, window, cx))),
                    )
                    .child(
                        Button::new("ask-no")
                            .label("やめる")
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.answer(false, window, cx))),
                    ),
            ),
        )
    }
}

impl Render for BookmarksPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().size_full().flex().flex_col().gap_3();
        let Some(b) = self.backups.as_ref() else {
            return root
                .child(ui::page_head("ブックマーク", ""))
                .map(|r| match &self.load_error {
                    Some(e) => r.child(ui::error_text(format!("バックアップの一覧を読めませんでした。{e}"))).child(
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
        let body = div()
            .id("bookmarks-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .child(ui::page_head("ブックマーク", ""))
            .children(self.job.as_ref().map(|j| job::bar(j, cx)))
            .when_some(self.status.clone(), |r, (t, ok)| r.child(ui::status_line(t, ok)))
            .when_some(self.load_error.clone(), |r, e| r.child(ui::error_text(e)))
            .children(self.notice_box(cx))
            .child(self.add_card(cx))
            .child(self.backup_card(b, cx));
        root.child(body).children(self.dock(cx)).into_any_element()
    }
}
