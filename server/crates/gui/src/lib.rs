// 所持チェックの GPUI の画面（docs/gpui-migration-design.md の段 7。移す途中）。
// exe を -Gui を付けて起動したときだけ開く（組み立てには --features gui が要る）。Web 版（Edge のアプリ窓）もそのまま使える。
// 画面は 1 つずつ移す：設定 → ライブラリ → 更新 → 照らし合わせ → フォルダ名 → 重なった作品 → ブックマーク。
// まだ移していない画面は、Web 版で開く。
// 開いている間は Web 版と同じく 5 秒ごとに合図（/api/ping）を送る。窓を閉じると合図が止まり、
// Web 版の窓を閉じたときと同じく、しばらくしてサーバーが終わる（遊んでいるゲームがあれば終わらない）

mod api;
mod settings;
mod ui;

pub use api::Api;
use gpui_kit::component::button::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use owned_app::server::App;
use settings::SettingsPage;
use std::sync::Arc;
use std::time::Duration;

/// 画面の一覧（名前, Web 版の道順, GPUI に移したか）。web/index.html の並びと同じ
const PAGES: &[(&str, &str, bool)] = &[
    ("ライブラリ", "library", false),
    ("更新", "updates", false),
    ("照らし合わせ", "check", false),
    ("フォルダ名", "rename", false),
    ("重なった作品", "dedupe", false),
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
    settings: Entity<SettingsPage>,
}

impl Shell {
    fn new(api: Api, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = cx.new(|cx| SettingsPage::new(api.clone(), window, cx));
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
            page: "settings",
            settings,
        }
    }

    /// Web 版の画面を Edge のアプリ窓で開く
    fn open_web(&self) {
        let url = format!("http://127.0.0.1:{}/#token={}", self.api.app().port, self.api.app().token);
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.page = route;
                        cx.notify();
                    }))
            }))
            .child(div().flex_1())
            .child(
                Button::new("open-web")
                    .label("Web 版を開く")
                    .w_full()
                    .ghost()
                    .on_click(cx.listener(|this, _, _, _| this.open_web())),
            )
    }

    fn not_yet(&self, label: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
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
                        .on_click(cx.listener(|this, _, _, _| this.open_web())),
                ),
            )
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, _, native) = PAGES.iter().copied().find(|p| p.1 == self.page).unwrap_or(PAGES[0]);
        div()
            .size_full()
            .flex()
            .font_family("Yu Gothic UI")
            .text_size(px(14.))
            .bg(rgb(0xffffff))
            .text_color(ui::text())
            .child(self.nav(cx))
            .child(div().id("content").flex_1().min_w_0().h_full().overflow_y_scroll().p_5().map(|d| {
                if native {
                    d.child(self.settings.clone())
                } else {
                    d.child(self.not_yet(label, cx))
                }
            }))
    }
}
