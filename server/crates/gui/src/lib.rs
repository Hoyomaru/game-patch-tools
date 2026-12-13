// 所持チェックの GPUI の画面（docs/gpui-migration-design.md の段 7。移す途中）。
// exe を -Gui を付けて起動したときだけ開く（組み立てには --features gui が要る）。Web 版（Edge のアプリ窓）もそのまま使える。
// 画面は 1 つずつ移す：設定 → ライブラリ → 更新 → 照らし合わせ → フォルダ名 → 重なった作品 → ブックマーク。
// まだ移していない画面は、Web 版で開く。
// 開いている間は Web 版と同じく 5 秒ごとに合図（/api/ping）を送る。窓を閉じると合図が止まり、
// Web 版の窓を閉じたときと同じく、しばらくしてサーバーが終わる（遊んでいるゲームがあれば終わらない）

mod api;
mod bookmark_ops;
mod check;
mod check_model;
mod dedupe;
mod dedupe_model;
mod job;
mod library;
mod library_model;
mod rename;
mod rename_model;
mod settings;
mod ui;
mod updates;
mod updates_model;

pub use api::Api;
use check::CheckPage;
use dedupe::DedupePage;
use gpui_kit::component::button::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use library::{LibraryPage, Navigate};
use owned_app::server::App;
use rename::RenamePage;
use settings::SettingsPage;
use std::sync::Arc;
use std::time::Duration;
use updates::UpdatesPage;

/// 画面の一覧（名前, Web 版の道順, GPUI に移したか）。web/index.html の並びと同じ
const PAGES: &[(&str, &str, bool)] = &[
    ("ライブラリ", "library", true),
    ("更新", "updates", true),
    ("照らし合わせ", "check", true),
    ("フォルダ名", "rename", true),
    ("重なった作品", "dedupe", true),
    ("ブックマーク", "bookmarks", false),
    ("設定", "settings", true),
];

/// 合図を送る間（web/app.js と同じ）
const PING_EVERY: Duration = Duration::from_secs(5);

/// 窓を開き、閉じられるか、サーバーが終わるまで戻らない
pub fn run(app: Arc<App>) {
    let api = Api::new(app);
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        let bounds = Bounds::centered(None, size(px(1100.), px(800.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("所持チェック".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| Shell::new(api, window, cx))).detach_and_log_err(cx);
    });
}

struct Shell {
    api: Api,
    /// 開いている画面（PAGES の道順）
    page: &'static str,
    library: Entity<LibraryPage>,
    updates: Entity<UpdatesPage>,
    check: Entity<CheckPage>,
    rename: Entity<RenamePage>,
    dedupe: Entity<DedupePage>,
    settings: Entity<SettingsPage>,
    _subs: Vec<Subscription>,
}

impl Shell {
    fn new(api: Api, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let library = cx.new(|cx| LibraryPage::new(api.clone(), window, cx));
        let updates = cx.new(|cx| UpdatesPage::new(api.clone(), window, cx));
        let check = cx.new(|cx| CheckPage::new(api.clone(), window, cx));
        let rename = cx.new(|cx| RenamePage::new(api.clone(), window, cx));
        let dedupe = cx.new(|cx| DedupePage::new(api.clone(), window, cx));
        let settings = cx.new(|cx| SettingsPage::new(api.clone(), window, cx));
        let subs = vec![
            cx.subscribe_in(&library, window, |this, _, ev: &Navigate, window, cx| this.go(&ev.0, window, cx)),
            cx.subscribe_in(&updates, window, |this, _, ev: &Navigate, window, cx| this.go(&ev.0, window, cx)),
            cx.subscribe_in(&check, window, |this, _, ev: &Navigate, window, cx| this.go(&ev.0, window, cx)),
        ];
        // 窓を閉じたら、この画面だけを終える（サーバーは合図が途絶えてから終わる）
        window.on_window_should_close(cx, |_, cx| {
            cx.quit();
            true
        });
        // 合図を送り、サーバーが終わったら（Web 版の「終了」など）窓も閉じる
        let ping = api.clone();
        cx.spawn(async move |_, cx| {
            loop {
                let a = ping.clone();
                let alive = cx
                    .background_executor()
                    .spawn(async move { a.get("/api/ping").is_ok() || a.app().running() })
                    .await;
                if !alive {
                    cx.update(|cx| cx.quit());
                    break;
                }
                cx.background_executor().timer(PING_EVERY).await;
            }
        })
        .detach();
        Shell {
            api,
            page: "library",
            library,
            updates,
            check,
            rename,
            dedupe,
            settings,
            _subs: subs,
        }
    }

    /// ほかの画面へ（route は #/ の後ろ。例：dedupe?code=RJ01000001）。まだ移していない画面は Web 版で開く
    fn go(&mut self, route: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = route.split('?').next().unwrap_or(route);
        match PAGES.iter().find(|p| p.1 == name) {
            // 重なった作品は ?code=… の番号の組だけを出す
            Some(&(_, "dedupe", true)) => {
                let code = dedupe_model::route_code(route);
                self.dedupe.update(cx, |p, cx| p.open(code, window, cx));
                self.page = "dedupe";
                cx.notify();
            }
            Some(&(_, r, true)) => self.show(r, window, cx),
            _ => self.open_web(Some(route)),
        }
    }

    /// GPUI の画面を出す。更新・照らし合わせ・フォルダ名・重なった作品は開くたびに読み直す（Web 版で画面を開いたときと同じ。ライブラリで集め直したあとなど）。
    /// 重なった作品はメニューから開くと全部の組を出す（いま開いていても）
    fn show(&mut self, route: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != route || route == "dedupe" {
            match route {
                "updates" => self.updates.update(cx, |p, cx| p.load(window, cx)),
                "check" => self.check.update(cx, |p, cx| p.load(true, window, cx)),
                "rename" => self.rename.update(cx, |p, cx| p.load(true, window, cx)),
                "dedupe" => self.dedupe.update(cx, |p, cx| p.open(String::new(), window, cx)),
                _ => {}
            }
        }
        self.page = route;
        cx.notify();
    }

    /// Web 版の画面を Edge のアプリ窓で開く。route があれば、その画面を開く（web/app.js の #token=…&go=/…）
    fn open_web(&self, route: Option<&str>) {
        let go = route.map(|r| format!("&go=/{r}")).unwrap_or_default();
        let url = format!("http://127.0.0.1:{}/#token={}{go}", self.api.app().port, self.api.app().token);
        std::thread::spawn(move || owned_app::winsys::open_app_window(&url));
    }

    fn nav(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .w(px(180.))
            .p_3()
            .border_r_1()
            .border_color(ui::border())
            .bg(ui::subtle())
            .child(div().text_size(px(16.)).font_weight(FontWeight::BOLD).mb_3().child("所持チェック"))
            .children(PAGES.iter().map(|&(label, route, _)| {
                Button::new(route)
                    .label(label)
                    .w_full()
                    .when(self.page == route, |b| b.primary())
                    .when(self.page != route, |b| b.ghost())
                    .on_click(cx.listener(move |this, _, window, cx| this.show(route, window, cx)))
            }))
            .child(div().flex_1())
            .child(
                Button::new("open-web")
                    .label("Web 版を開く")
                    .w_full()
                    .ghost()
                    .on_click(cx.listener(|this, _, _, _| this.open_web(None))),
            )
    }

    fn not_yet(&self, label: &'static str, route: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(ui::page_head(label, "この画面はまだ Web 版だけです。"))
            .child(ui::help(
                "GPUI の画面へは 1 つずつ移しています。この画面は Web 版で使ってください。",
            ))
            .child(
                div().child(
                    Button::new("open-web-page")
                        .label("Web 版を開く")
                        .primary()
                        .on_click(cx.listener(move |this, _, _, _| this.open_web(Some(route)))),
                ),
            )
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, route, native) = PAGES.iter().copied().find(|p| p.1 == self.page).unwrap_or(PAGES[0]);
        let content = div().flex_1().min_w_0().h_full().p_5();
        div()
            .size_full()
            .flex()
            .font_family("Yu Gothic UI")
            .text_size(px(14.))
            .bg(rgb(0xffffff))
            .text_color(ui::text())
            .child(self.nav(cx))
            .map(|d| match (route, native) {
                // ライブラリは一覧が自分でスクロールする（見えている所だけを描く）
                ("library", true) => d.child(content.flex().flex_col().child(self.library.clone())),
                // 照らし合わせは「消す」の帯を下に置いたまま、一覧だけがスクロールする
                ("check", true) => d.child(content.flex().flex_col().child(self.check.clone())),
                ("rename", true) => d.child(content.flex().flex_col().child(self.rename.clone())),
                ("dedupe", true) => d.child(content.flex().flex_col().child(self.dedupe.clone())),
                ("updates", true) => d.child(content.id("content").overflow_y_scroll().child(self.updates.clone())),
                (_, true) => d.child(content.id("content").overflow_y_scroll().child(self.settings.clone())),
                _ => d.child(content.child(self.not_yet(label, route, cx))),
            })
    }
}
