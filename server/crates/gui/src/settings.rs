// 「設定」の画面（web/pages/settings.js と同じ中身）：気になるリスト・ブックマークのフォルダ・ゲームフォルダ・見る深さ・判定の厳しさ。
// 変えたらすぐ保存する（owned_app::settings::update → owned-gui-settings.json）

use crate::api::Api;
use crate::ui;
use gpui_kit::component::button::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::*;
use gpui_kit::component::{Disableable, IndexPath, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use owned_app::settings::{Settings, SettingsPatch};
use owned_app::shell::FileKind;
use owned_app::version_check::{Action, View};
use std::sync::{Arc, Mutex};

/// ブックマークのフォルダの選ぶ欄の、最初の項目（選ばない＝全体）
const WHOLE: &str = "ブックマーク全体";

pub struct SettingsPage {
    api: Api,
    /// 保存を 1 つずつ順に送る（送る直前の最新の設定から中身を作る。web 版の serial と同じ）
    save_lock: Arc<Mutex<()>>,
    /// 今の設定
    s: Option<Settings>,
    load_error: Option<String>,
    /// ブックマークのフォルダの一覧（読んだ元, 一覧か読めなかったわけ）
    folders: Option<(String, Result<Vec<String>, String>)>,
    folder_select: Option<Entity<SelectState<Vec<String>>>>,
    /// まだ足していないブラウザのブックマーク（名前, パス）。None なら選ぶ欄を出さない
    chooser: Option<Vec<(String, String)>>,
    game_dir: Entity<InputState>,
    depth: Entity<InputState>,
    threshold: Entity<InputState>,
    depth_error: Option<String>,
    threshold_error: Option<String>,
    /// 下に出す知らせ（文, うまくいったか）
    status: Option<(String, bool)>,
    /// 新しい版の知らせと、GitHub に尋ねている途中か
    version: Option<View>,
    version_busy: bool,
    _subs: Vec<Subscription>,
}

/// パスの一覧の欄（気になるリスト・ゲームフォルダ）
#[derive(Clone, Copy, PartialEq)]
enum ListKey {
    Sources,
    GameDirs,
}

impl ListKey {
    /// ボタンの名前に使う
    fn id(self) -> &'static str {
        match self {
            ListKey::Sources => "sources",
            ListKey::GameDirs => "gameDirs",
        }
    }

    fn of(self, s: &Settings) -> &[String] {
        match self {
            ListKey::Sources => &s.sources,
            ListKey::GameDirs => &s.game_dirs,
        }
    }

    /// この一覧を list にする変更
    fn patch(self, list: Vec<String>) -> SettingsPatch {
        match self {
            ListKey::Sources => SettingsPatch {
                sources: Some(list),
                ..Default::default()
            },
            ListKey::GameDirs => SettingsPatch {
                game_dirs: Some(list),
                ..Default::default()
            },
        }
    }
}

impl SettingsPage {
    pub fn new(api: Api, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let game_dir = cx.new(|cx| InputState::new(window, cx).placeholder("フォルダのパスを貼り付けて「足す」"));
        let depth = cx.new(|cx| InputState::new(window, cx));
        let threshold = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![
            cx.subscribe_in(&game_dir, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.add_typed_game_dir(window, cx);
                }
            }),
            cx.subscribe_in(&depth, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.number_changed(NumKey::Depth, window, cx);
                }
            }),
            cx.subscribe_in(&threshold, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.number_changed(NumKey::Threshold, window, cx);
                }
            }),
        ];
        let mut page = SettingsPage {
            api,
            save_lock: Arc::new(Mutex::new(())),
            s: None,
            load_error: None,
            folders: None,
            folder_select: None,
            chooser: None,
            game_dir,
            depth,
            threshold,
            depth_error: None,
            threshold_error: None,
            status: None,
            version: None,
            version_busy: false,
            _subs: subs,
        };
        page.load(window, cx);
        page.load_version(window, cx);
        page
    }

    /// 新しい版の知らせの状態を読み直す（画面を開くたびに Shell から呼ぶ）
    pub fn load_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_executor().spawn(async move { api.version_status() }).await;
            let _ = this.update_in(cx, |this, _, cx| {
                if let Ok(v) = r {
                    this.version = Some(v);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 「今すぐ確かめる」（None）か、確かめる・確かめないの切り替え（Allow・Deny）
    fn version_action(&mut self, action: Option<Action>, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        self.version_busy = action.is_none();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    match action {
                        None => crate::api::check_version_now(&api),
                        Some(a) => api.version_act(&a),
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.version_busy = false;
                match r {
                    Ok(v) => this.version = Some(v),
                    Err(e) => this.status = Some((e, false)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_error = None;
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_executor().spawn(async move { api.settings() }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(s) => this.set_settings(s, &[NumKey::Depth, NumKey::Threshold], window, cx),
                    Err(e) => this.load_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 設定を受け取ったとき。sync に挙げた数の欄は、受け取った値に書き直す（打ちかけの欄は書き直さない）
    fn set_settings(&mut self, s: Settings, sync: &[NumKey], window: &mut Window, cx: &mut Context<Self>) {
        for key in sync {
            let (input, text) = match key {
                NumKey::Depth => (&self.depth, model::number_text(f64::from(s.depth), 0)),
                NumKey::Threshold => (&self.threshold, model::number_text(s.threshold, 2)),
            };
            input.update(cx, |st, cx| st.set_value(text, window, cx));
        }
        self.s = Some(s);
        self.refresh_folders(window, cx);
    }

    /// 保存する。patch は送る直前の最新の設定から、変える所を作る。失敗したら知らせるだけ（打ち込んだものは消さない）
    fn save(
        &mut self,
        patch: impl FnOnce(&Settings) -> SettingsPatch + Send + 'static,
        ok_text: &str,
        sync: &'static [NumKey],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let api = self.api.clone();
        let lock = self.save_lock.clone();
        let ok_text = ok_text.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let _one = lock.lock().unwrap_or_else(|e| e.into_inner());
                    let cur = api.settings()?;
                    api.update_settings(&patch(&cur))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(s) => {
                        this.set_settings(s, sync, window, cx);
                        this.status = Some((ok_text, true));
                    }
                    Err(e) => this.status = Some((e, false)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sources(&self) -> Vec<String> {
        self.s.as_ref().map(|s| s.sources.clone()).unwrap_or_default()
    }

    // ---------- 気になるリスト ----------

    fn show_browser_bookmarks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx.background_executor().spawn(async move { api.browser_bookmarks() }).await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(found) => this.chooser = Some(model::left_browsers(&found, &this.sources())),
                    Err(e) => this.status = Some((e, false)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 選ぶ窓を出して、選んだパスを足す（folder ならフォルダを、でなければファイルを選ぶ）
    fn pick_and_add(&mut self, folder: bool, title: &'static str, key: ListKey, window: &mut Window, cx: &mut Context<Self>) {
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    if folder {
                        api.pick_folder(title)
                    } else {
                        api.pick_file(title, FileKind::Any)
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match r {
                    Ok(Some(p)) if !p.is_empty() => {
                        this.save(
                            move |cur| key.patch(model::with_added(key.of(cur), &p)),
                            "足しました",
                            &[],
                            window,
                            cx,
                        );
                    }
                    Ok(_) => {}
                    Err(e) => this.status = Some((e, false)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_path(&mut self, key: ListKey, p: String, window: &mut Window, cx: &mut Context<Self>) {
        self.save(move |cur| key.patch(model::without(key.of(cur), &p)), "外しました", &[], window, cx);
    }

    // ---------- ブックマークのフォルダ ----------

    /// 気になるリストのブラウザのブックマークが変わったら、フォルダの一覧を読み直す（同じなら読み直さない）
    fn refresh_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(src) = self.sources().into_iter().find(|p| model::is_bookmarks(p)) else {
            self.folders = None;
            self.folder_select = None;
            return;
        };
        if self.folders.as_ref().is_some_and(|(s, _)| *s == src) {
            self.rebuild_folder_select(window, cx);
            return;
        }
        let api = self.api.clone();
        cx.spawn_in(window, async move |this, cx| {
            let from = src.clone();
            let r = cx.background_executor().spawn(async move { api.bookmark_folders(&from) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.folders = Some((src, r));
                this.rebuild_folder_select(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn rebuild_folder_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.s.as_ref().map(|s| s.bookmark_folder.clone()).unwrap_or_default();
        let list = match &self.folders {
            Some((_, Ok(list))) => list.clone(),
            _ => Vec::new(),
        };
        let items = model::folder_items(WHOLE, &list, &chosen);
        let selected = items.iter().position(|i| if chosen.is_empty() { i == WHOLE } else { *i == chosen });
        let state = cx.new(|cx| SelectState::new(items, selected.map(IndexPath::new), window, cx));
        self._subs.push(
            cx.subscribe_in(&state, window, |this, _, ev: &SelectEvent<Vec<String>>, window, cx| {
                let SelectEvent::Confirm(Some(v)) = ev else { return };
                let folder = if v == WHOLE { String::new() } else { v.clone() };
                this.save(
                    move |_| SettingsPatch {
                        bookmark_folder: Some(folder),
                        ..Default::default()
                    },
                    "保存しました",
                    &[],
                    window,
                    cx,
                );
            }),
        );
        self.folder_select = Some(state);
    }

    // ---------- ゲームフォルダ ----------

    fn add_typed_game_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let v = model::typed_path(&self.game_dir.read(cx).value());
        if v.is_empty() {
            return;
        }
        self.game_dir.update(cx, |st, cx| st.set_value("", window, cx));
        self.save(
            move |cur| ListKey::GameDirs.patch(model::with_added(&cur.game_dirs, &v)),
            "足しました",
            &[],
            window,
            cx,
        );
    }

    // ---------- 判定 ----------

    fn number_changed(&mut self, key: NumKey, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.s.as_ref() else { return };
        let (input, now, min, max) = match key {
            NumKey::Depth => (&self.depth, f64::from(s.depth), 1.0, 6.0),
            NumKey::Threshold => (&self.threshold, s.threshold, 0.3, 0.95),
        };
        let text = input.read(cx).value().to_string();
        let parsed = model::parse_number(&text, min, max);
        let error = match key {
            NumKey::Depth => &mut self.depth_error,
            NumKey::Threshold => &mut self.threshold_error,
        };
        match parsed {
            Err(e) => *error = Some(e),
            Ok(v) => {
                *error = None;
                // 変わっていなければ保存しない（欄から出るたびに保存しない）
                if now != v {
                    let (sync, patch): (&'static [NumKey], SettingsPatch) = match key {
                        NumKey::Depth => (
                            &[NumKey::Depth],
                            SettingsPatch {
                                depth: Some(v as i32),
                                ..Default::default()
                            },
                        ),
                        NumKey::Threshold => (
                            &[NumKey::Threshold],
                            SettingsPatch {
                                threshold: Some(v),
                                ..Default::default()
                            },
                        ),
                    };
                    self.save(move |_| patch, "保存しました", sync, window, cx);
                }
            }
        }
        cx.notify();
    }

    // ---------- 描く ----------

    fn path_list(&self, key: ListKey, items: &[String], empty: &'static str, cx: &mut Context<Self>) -> AnyElement {
        if items.is_empty() {
            return ui::faint(empty).into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .children(items.iter().enumerate().map(|(i, p)| {
                let p2 = p.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(ui::subtle())
                    .child(div().flex_1().min_w_0().child(p.clone()))
                    .child(
                        Button::new((SharedString::from(format!("remove-{}", key.id())), i))
                            .label("外す")
                            .small()
                            .ghost()
                            .on_click(cx.listener(move |this, _, window, cx| this.remove_path(key, p2.clone(), window, cx))),
                    )
            }))
            .into_any_element()
    }

    fn sources_card(&self, s: &Settings, cx: &mut Context<Self>) -> impl IntoElement {
        ui::card("気になるリスト")
            .child(ui::help("DLsite の作品 URL を読む場所です。ブラウザのブックマーク（Bookmarks ファイル）か、Session Buddy などのエクスポートしたファイルを足せます。"))
            .child(self.path_list(ListKey::Sources, &s.sources, "まだありません。", cx))
            .child(
                ui::buttons()
                    .child(
                        Button::new("add-browser")
                            .label("ブラウザのブックマークを足す")
                            .on_click(cx.listener(|this, _, window, cx| this.show_browser_bookmarks(window, cx))),
                    )
                    .child(Button::new("add-source-file").label("ファイルを足す…").on_click(cx.listener(|this, _, window, cx| {
                        this.pick_and_add(false, "気になるリストのファイルを選ぶ", ListKey::Sources, window, cx)
                    }))),
            )
            .when_some(self.chooser.clone(), |card, left| {
                card.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(ui::border())
                        .child(if left.is_empty() {
                            "このPCのブラウザのブックマークは、もう全部入っています。"
                        } else {
                            "足すブラウザを選んでください"
                        })
                        .children(left.into_iter().enumerate().map(|(i, (label, path))| {
                            let done = format!("{label} を足しました");
                            Button::new(("browser", i)).label(label).small().on_click(cx.listener(move |this, _, window, cx| {
                                this.chooser = None;
                                let path = path.clone();
                                this.save(
                                    move |cur| ListKey::Sources.patch(model::with_added(&cur.sources, &path)),
                                    &done,
                                    &[],
                                    window,
                                    cx,
                                );
                            }))
                        }))
                        .child(Button::new("chooser-close").label("閉じる").small().ghost().on_click(cx.listener(|this, _, _, cx| {
                            this.chooser = None;
                            cx.notify();
                        }))),
                )
            })
    }

    fn folder_card(&self, s: &Settings) -> impl IntoElement {
        let card = ui::card("ブックマークのフォルダ").child(ui::help(
            "気になる作品を入れているフォルダです。選ぶと、そのフォルダの中だけを読み、消すのもその中だけになります。",
        ));
        let has_src = s.sources.iter().any(|p| model::is_bookmarks(p));
        if !has_src {
            return card.child(ui::faint("気になるリストにブラウザのブックマークを足すと選べます。"));
        }
        let chosen = s.bookmark_folder.as_str();
        card.when_some(self.folder_select.as_ref(), |card, st| {
            card.child(div().w(px(320.)).child(Select::new(st)))
        })
        .map(|card| match &self.folders {
            Some((_, Err(e))) => card.child(ui::error_text(e.clone())),
            Some((_, Ok(list))) if !chosen.is_empty() && !list.iter().any(|f| f == chosen) => card.child(ui::error_text(format!(
                "選んでいるフォルダ「{chosen}」が、今のブックマークに見つかりません。"
            ))),
            _ => card,
        })
    }

    fn game_dirs_card(&self, s: &Settings, cx: &mut Context<Self>) -> impl IntoElement {
        ui::card("ゲームフォルダ")
            .child(ui::help(
                "手元のゲームを置いているフォルダです。この中のフォルダ名・ファイル名と照らし合わせます。",
            ))
            .child(self.path_list(
                ListKey::GameDirs,
                &s.game_dirs,
                "まだありません。「更新」を使うには 1 つ以上足してください。",
                cx,
            ))
            .child(
                ui::buttons()
                    .child(Button::new("pick-game-dir").label("フォルダを選んで足す…").on_click(
                        cx.listener(|this, _, window, cx| this.pick_and_add(true, "ゲームフォルダを選ぶ", ListKey::GameDirs, window, cx)),
                    ))
                    .child(div().flex_1().min_w(px(200.)).child(Input::new(&self.game_dir)))
                    .child(
                        Button::new("add-game-dir")
                            .label("足す")
                            .on_click(cx.listener(|this, _, window, cx| this.add_typed_game_dir(window, cx))),
                    ),
            )
    }

    fn number_field(label: &'static str, help: &'static str, input: &Entity<InputState>, error: Option<&String>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .mb_3()
            .child(label)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(96.)).child(Input::new(input)))
                    .when_some(error.cloned(), |d, e| d.child(ui::error_text(e))),
            )
            .child(ui::faint(help))
    }

    fn judge_card(&self) -> impl IntoElement {
        ui::card("判定")
            .child(Self::number_field(
                "見る深さ",
                "ゲームフォルダの何階層下まで作品を探すか。深いほど時間がかかります。（1〜6）",
                &self.depth,
                self.depth_error.as_ref(),
            ))
            .child(Self::number_field(
                "判定の厳しさ",
                "高いほど、名前がよく似ていないと「持っている」とみなしません。ふつうは 0.60。（0.3〜0.95）",
                &self.threshold,
                self.threshold_error.as_ref(),
            ))
    }

    fn version_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let card = ui::card("新しい版のお知らせ").child(ui::help(
            "Ludifolio の新しい版が出たかを、GitHub に 7 日に 1 回確かめ、出ていれば画面の上に知らせます。GitHub に送るのは確かめる要求だけで、作品やフォルダのことは送りません。入れ替えは自動ではしません。",
        ));
        let Some(v) = self.version.clone() else {
            return card.child(ui::faint("読み込んでいます…"));
        };
        let allowed = v.allow == Some(true);
        card.child(div().child(model::version_summary(&v)))
            .when_some(v.last_error.clone(), |d, e| d.child(ui::error_text(e)))
            .child(
                ui::buttons()
                    .child(
                        Button::new("version-now")
                            .label(if self.version_busy {
                                "確かめています…"
                            } else {
                                "今すぐ確かめる"
                            })
                            .disabled(self.version_busy)
                            .on_click(cx.listener(|this, _, window, cx| this.version_action(None, window, cx))),
                    )
                    .child(
                        Button::new("version-toggle")
                            .label(if allowed {
                                "自分から確かめない"
                            } else {
                                "7 日に 1 回確かめる"
                            })
                            .ghost()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.version_action(Some(if allowed { Action::Deny } else { Action::Allow }), window, cx)
                            })),
                    ),
            )
    }
}

#[derive(Clone, Copy, PartialEq)]
enum NumKey {
    Depth,
    Threshold,
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        let head = ui::page_head("設定", "変えるとすぐ保存します。");
        let Some(s) = self.s.clone() else {
            return div()
                .flex()
                .flex_col()
                .gap_3()
                .child(head)
                .map(|d| match &self.load_error {
                    Some(e) => d.child(ui::error_text(e.clone())).child(
                        Button::new("reload")
                            .label("読み直す")
                            .on_click(cx.listener(|this, _, window, cx| this.load(window, cx))),
                    ),
                    None => d.child(ui::faint("読み込んでいます…")),
                })
                .into_any_element();
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(head)
            .child(self.sources_card(&s, cx))
            .child(self.folder_card(&s))
            .child(self.game_dirs_card(&s, cx))
            .child(self.judge_card())
            .child(self.version_card(cx))
            .when_some(self.status.clone(), |d, (text, ok)| d.child(ui::status_line(text, ok)))
            .into_any_element()
    }
}

/// 画面に頼らない部分（テストする）
pub(crate) mod model {
    use owned_app::settings::BrowserBookmarks;
    use owned_app::version_check::View;

    /// 新しい版の知らせの、今の様子の 1 行（今の版・確かめるか・最後に確かめた時・最新）
    pub fn version_summary(v: &View) -> String {
        let current = v.current.as_str();
        let how = match v.allow {
            Some(true) => "7 日に 1 回確かめます",
            Some(false) => "自分からは確かめません",
            None => "まだ決めていません",
        };
        let when = v
            .last_check
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
            .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string());
        let latest = match (when, v.latest.as_deref()) {
            (None, _) => "まだ確かめていません".to_string(),
            (Some(w), Some(l)) if owned_app::version_check::is_newer(l, current) => {
                format!("最後に確かめた時：{w}（新しい版 v{l} があります）")
            }
            (Some(w), Some(_)) => format!("最後に確かめた時：{w}（今の版が最新です）"),
            (Some(w), None) => format!("最後に確かめた時：{w}"),
        };
        format!("今の版：v{current}。{how}。{latest}")
    }

    /// ブラウザのブックマーク（…\Bookmarks）か。web 版の /[\\/]Bookmarks$/i と同じ
    pub fn is_bookmarks(p: &str) -> bool {
        let lower = p.to_lowercase();
        lower.ends_with("\\bookmarks") || lower.ends_with("/bookmarks")
    }

    /// 一覧に足す（送る直前の最新の一覧に足す。同じものを足したときの扱いはサーバーに任せる）
    pub fn with_added(list: &[String], p: &str) -> Vec<String> {
        let mut v = list.to_vec();
        v.push(p.to_string());
        v
    }

    pub fn without(list: &[String], p: &str) -> Vec<String> {
        list.iter().filter(|x| *x != p).cloned().collect()
    }

    /// まだ足していないブラウザのブックマーク（名前, パス）。パスは大文字小文字を区別せずに比べる
    pub fn left_browsers(found: &[BrowserBookmarks], sources: &[String]) -> Vec<(String, String)> {
        found
            .iter()
            .filter(|b| !sources.iter().any(|s| s.to_lowercase() == b.path.to_lowercase()))
            .map(|b| (b.label.clone(), b.path.clone()))
            .collect()
    }

    /// 打ち込んだパス（前後の空白と、エクスプローラーの「パスのコピー」で付く " を外す）
    pub fn typed_path(text: &str) -> String {
        let t = text.trim();
        let t = t.strip_prefix('"').unwrap_or(t);
        t.strip_suffix('"').unwrap_or(t).to_string()
    }

    /// 数の欄。min〜max でなければ、出す文言
    pub fn parse_number(text: &str, min: f64, max: f64) -> Result<f64, String> {
        match text.trim().parse::<f64>() {
            Ok(v) if v.is_finite() && v >= min && v <= max => Ok(v),
            _ => Err(format!("{min}〜{max} で入れてください")),
        }
    }

    /// 欄に出す数（threshold は 0.60 のように小数 2 けた）
    pub fn number_text(v: f64, decimals: usize) -> String {
        format!("{v:.decimals$}")
    }

    /// 選ぶ欄の項目：全体・選んでいるもの（一覧にないときも）・残りの一覧
    pub fn folder_items(whole: &str, list: &[String], chosen: &str) -> Vec<String> {
        let mut items = vec![whole.to_string()];
        if !chosen.is_empty() {
            items.push(chosen.to_string());
        }
        items.extend(list.iter().filter(|f| *f != chosen).cloned());
        items
    }
}

#[cfg(test)]
mod tests {
    use super::model::*;
    use owned_app::settings::BrowserBookmarks;
    use owned_app::version_check::View;

    fn view(allow: Option<bool>, last_check: Option<i64>, latest: Option<&str>) -> View {
        View {
            current: "3.1.0".into(),
            ask: allow.is_none(),
            allow,
            newer: None,
            newer_url: None,
            latest: latest.map(str::to_string),
            updated: None,
            last_check,
            last_error: None,
            due: false,
        }
    }

    #[test]
    fn version_summary_text() {
        assert_eq!(
            version_summary(&view(None, None, None)),
            "今の版：v3.1.0。まだ決めていません。まだ確かめていません"
        );
        let checked = |latest: &str| version_summary(&view(Some(true), Some(0), Some(latest)));
        assert!(checked("3.2.0").ends_with("（新しい版 v3.2.0 があります）"), "{}", checked("3.2.0"));
        assert!(checked("3.1.0").ends_with("（今の版が最新です）"));
        assert!(checked("3.0.0").ends_with("（今の版が最新です）"), "Release より手元が新しいとき");
        assert!(checked("3.1.0").contains("7 日に 1 回確かめます"));
    }

    #[test]
    fn bookmarks_path() {
        assert!(is_bookmarks(r"C:\Users\a\AppData\Local\Microsoft\Edge\User Data\Default\Bookmarks"));
        assert!(is_bookmarks("/home/a/.config/microsoft-edge/Default/bookmarks"));
        assert!(!is_bookmarks(r"C:\a\Bookmarks.bak"));
        assert!(!is_bookmarks("Bookmarks"));
    }

    #[test]
    fn lists() {
        let cur = vec!["a".to_string(), "b".to_string()];
        assert_eq!(with_added(&cur, "c"), ["a", "b", "c"]);
        assert_eq!(without(&cur, "a"), ["b"]);
        assert_eq!(with_added(&[], "c"), ["c"]);
    }

    #[test]
    fn browsers_left() {
        let b = |label: &str, path: &str| BrowserBookmarks {
            label: label.into(),
            path: path.into(),
        };
        let found = [b("Edge", "C:\\E\\Bookmarks"), b("Chrome", "C:\\C\\Bookmarks")];
        assert_eq!(
            left_browsers(&found, &["c:\\e\\bookmarks".into()]),
            vec![("Chrome".to_string(), "C:\\C\\Bookmarks".to_string())]
        );
    }

    #[test]
    fn typed_and_numbers() {
        assert_eq!(typed_path("  \"D:\\Games\"  "), "D:\\Games");
        assert_eq!(parse_number("3", 1.0, 6.0), Ok(3.0));
        assert_eq!(parse_number("7", 1.0, 6.0), Err("1〜6 で入れてください".into()));
        assert_eq!(parse_number("x", 0.3, 0.95), Err("0.3〜0.95 で入れてください".into()));
        assert_eq!(number_text(0.6, 2), "0.60");
        assert_eq!(number_text(3.0, 0), "3");
    }

    #[test]
    fn folder_items_keep_missing_choice() {
        let list = vec!["A".to_string(), "B".to_string()];
        assert_eq!(folder_items("全体", &list, ""), vec!["全体", "A", "B"]);
        assert_eq!(folder_items("全体", &list, "B"), vec!["全体", "B", "A"]);
        assert_eq!(folder_items("全体", &list, "Z"), vec!["全体", "Z", "A", "B"]);
    }
}
