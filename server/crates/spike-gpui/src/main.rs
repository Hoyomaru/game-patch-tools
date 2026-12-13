//! GPUI の試作（docs/gpui-migration-design.md の段 2）。合格ラインを確かめるためだけの小さな窓。
//! - 入力欄 2 つ（IME の確かめ：変換中の表示・確定・Esc・フォーカスを移す・候補の窓の位置）
//! - 日本語の字体の見本（Yu Gothic UI・Meiryo。記号や難しい漢字）
//! - 1,000 行の一覧（作り物の作品名）と、表紙の格子（`--covers <フォルダ>`。jpg・png・webp を最大 500 枚）
//! - `--bench <出力の json>`：一覧と表紙を自動でスクロールして、1 秒あたりの描き直しの数を書いて終わる
#![cfg_attr(not(test), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::button::*;
use gpui_kit::component::input::*;
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const ROWS: usize = 1_000;
const MAX_COVERS: usize = 500;
const COVERS_PER_ROW: usize = 6;
const SAMPLE: &str =
    "髙橋 﨑 𠮷 𩸽 鷗外 剝がす 叱る 繫ぐ　①②③ ⅰⅱⅲ ㈱ ㌔ ～ 〜 ― ‐ ♪ ★☆ ♡ ※ 〒 ≒ ∵ ゔ ヴ ゕ ゖ 「」『』【】〈〉 © ® ™ ½ ° 🎮";

#[derive(Clone, Copy, PartialEq)]
enum View {
    List,
    Covers,
}

struct Bench {
    out: PathBuf,
    phase: usize,
    phase_started: Instant,
    results: Vec<(String, f64, f64)>,
}

struct Spike {
    search: Entity<InputState>,
    memo: Entity<InputState>,
    titles: Rc<Vec<SharedString>>,
    covers: Rc<Vec<PathBuf>>,
    view: View,
    auto_scroll: bool,
    scroll_ix: usize,
    list_scroll: UniformListScrollHandle,
    cover_scroll: UniformListScrollHandle,
    frames: u32,
    last_frame: Option<Instant>,
    worst_frame_ms: f64,
    fps: f64,
    fps_worst_ms: f64,
    started: Instant,
    first_frame_ms: Option<f64>,
    bench: Option<Bench>,
}

impl Spike {
    fn new(window: &mut Window, cx: &mut Context<Self>, args: &Args, started: Instant) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("作品名で探す（IME で日本語を入れる）"));
        let memo = cx.new(|cx| InputState::new(window, cx).placeholder("メモ（Tab やクリックでここへ移す）"));
        let titles = (0..ROWS)
            .map(|i| {
                SharedString::from(format!(
                    "{:>4}  架空の作品 その{} 〜 体験版 Ver.1.{} 【RJ{:06}】",
                    i + 1,
                    i + 1,
                    i % 10,
                    900_000 + i
                ))
            })
            .collect();
        let covers = args.covers.as_deref().map(list_covers).unwrap_or_default();
        // 1 秒ごとに、描き直しの数を数え直す
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(()) = this.update(cx, |this, cx| this.tick(cx)) else { break };
            }
        })
        .detach();
        let bench = args.bench.clone().map(|out| Bench {
            out,
            phase: 0,
            phase_started: Instant::now(),
            results: Vec::new(),
        });
        let auto_scroll = bench.is_some();
        Self {
            search,
            memo,
            titles: Rc::new(titles),
            covers: Rc::new(covers),
            view: View::List,
            auto_scroll,
            scroll_ix: 0,
            list_scroll: UniformListScrollHandle::new(),
            cover_scroll: UniformListScrollHandle::new(),
            frames: 0,
            last_frame: None,
            worst_frame_ms: 0.0,
            fps: 0.0,
            fps_worst_ms: 0.0,
            started,
            first_frame_ms: None,
            bench,
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.fps = self.frames as f64;
        self.fps_worst_ms = self.worst_frame_ms;
        self.frames = 0;
        self.worst_frame_ms = 0.0;
        if let Some(b) = self.bench.as_mut() {
            // 各 5 秒：一覧 → 表紙。最初の 1 秒は暖めとして数えない
            let secs = b.phase_started.elapsed().as_secs_f64();
            if secs > 1.5 {
                let name = if self.view == View::List { "list" } else { "covers" };
                b.results.push((name.to_string(), self.fps, self.fps_worst_ms));
            }
            if secs > 5.5 {
                b.phase += 1;
                b.phase_started = Instant::now();
                self.scroll_ix = 0;
                if b.phase == 1 {
                    self.view = View::Covers;
                } else {
                    write_bench(b, self.first_frame_ms.unwrap_or(-1.0), self.covers.len());
                    cx.quit();
                }
            }
        }
        cx.notify();
    }

    fn render_list(&self) -> impl IntoElement {
        let titles = self.titles.clone();
        uniform_list("titles", titles.len(), move |range, _, _| {
            range
                .map(|i| {
                    div()
                        .id(i)
                        .w_full()
                        .h(px(28.))
                        .px_3()
                        .flex()
                        .items_center()
                        .when(i % 2 == 1, |d| d.bg(rgb(0xf4f5f7)))
                        .child(titles[i].clone())
                })
                .collect()
        })
        .track_scroll(&self.list_scroll)
        .size_full()
    }

    fn render_covers(&self) -> impl IntoElement {
        let covers = self.covers.clone();
        let rows = covers.len().div_ceil(COVERS_PER_ROW);
        uniform_list("covers", rows, move |range, _, _| {
            range
                .map(|r| {
                    let start = r * COVERS_PER_ROW;
                    let end = (start + COVERS_PER_ROW).min(covers.len());
                    div()
                        .id(r)
                        .h(px(176.))
                        .flex()
                        .gap_2()
                        .p_1()
                        .children(covers[start..end].iter().map(|p| {
                            img(p.clone())
                                .w(px(120.))
                                .h(px(168.))
                                .object_fit(ObjectFit::Contain)
                                .bg(rgb(0xe8e8e8))
                        }))
                })
                .collect()
        })
        .track_scroll(&self.cover_scroll)
        .size_full()
    }
}

impl Render for Spike {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        if let Some(prev) = self.last_frame {
            let ms = now.duration_since(prev).as_secs_f64() * 1000.0;
            if ms > self.worst_frame_ms {
                self.worst_frame_ms = ms;
            }
        }
        self.last_frame = Some(now);
        self.frames += 1;
        if self.first_frame_ms.is_none() {
            self.first_frame_ms = Some(self.started.elapsed().as_secs_f64() * 1000.0);
        }
        if self.auto_scroll {
            // 毎回 1 行ずつ進め、次の描き直しをすぐ頼む（どこまで速く描けるかを見る）
            let count = if self.view == View::List {
                self.titles.len()
            } else {
                self.covers.len().div_ceil(COVERS_PER_ROW)
            };
            if count > 0 {
                self.scroll_ix = (self.scroll_ix + 1) % count;
                let handle = if self.view == View::List {
                    &self.list_scroll
                } else {
                    &self.cover_scroll
                };
                handle.scroll_to_item(self.scroll_ix, ScrollStrategy::Top);
            }
            window.request_animation_frame();
        } else {
            self.last_frame = None;
        }

        let search_value = self.search.read(cx).value();
        let memo_value = self.memo.read(cx).value();
        let view = self.view;
        let auto = self.auto_scroll;

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .font_family("Yu Gothic UI")
            .text_size(px(14.))
            .bg(rgb(0xffffff))
            .text_color(rgb(0x1f2328))
            .child(Label::new("GPUI の試作（段 2）").text_size(px(18.)))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.search)))
                    .child(div().flex_1().child(Input::new(&self.memo))),
            )
            .child(format!("確定した文字：［{search_value}］［{memo_value}］"))
            .child(div().font_family("Yu Gothic UI").child(format!("Yu Gothic UI：{SAMPLE}")))
            .child(div().font_family("Meiryo").child(format!("Meiryo：{SAMPLE}")))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("list")
                            .label(format!("一覧（{} 行）", self.titles.len()))
                            .when(view == View::List, |b| b.primary())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.view = View::List;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("covers")
                            .label(format!("表紙（{} 枚）", self.covers.len()))
                            .when(view == View::Covers, |b| b.primary())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.view = View::Covers;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("auto")
                            .label(if auto {
                                "自動スクロールを止める"
                            } else {
                                "自動スクロール"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.auto_scroll = !this.auto_scroll;
                                cx.notify();
                            })),
                    )
                    .child(format!(
                        "描き直し {:.0} 回/秒　いちばん長い間 {:.1} ms　最初に描くまで {:.0} ms",
                        self.fps,
                        self.fps_worst_ms,
                        self.first_frame_ms.unwrap_or(0.0)
                    )),
            )
            .child(div().flex_1().min_h_0().border_1().border_color(rgb(0xd0d7de)).map(|d| {
                if view == View::List {
                    d.child(self.render_list())
                } else {
                    d.child(self.render_covers())
                }
            }))
    }
}

struct Args {
    covers: Option<PathBuf>,
    bench: Option<PathBuf>,
}

fn parse_args() -> Args {
    let mut a = Args { covers: None, bench: None };
    let mut it = std::env::args().skip(1);
    while let Some(s) = it.next() {
        match s.as_str() {
            "--covers" => a.covers = it.next().map(PathBuf::from),
            "--bench" => a.bench = it.next().map(PathBuf::from),
            _ => {}
        }
    }
    a
}

fn list_covers(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp")
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v.truncate(MAX_COVERS);
    v
}

fn write_bench(b: &Bench, first_frame_ms: f64, covers: usize) {
    let avg = |name: &str| {
        let xs: Vec<&(String, f64, f64)> = b.results.iter().filter(|r| r.0 == name).collect();
        let n = xs.len().max(1) as f64;
        let fps = xs.iter().map(|r| r.1).sum::<f64>() / n;
        let worst = xs.iter().map(|r| r.2).fold(0.0, f64::max);
        (fps, worst)
    };
    let (lf, lw) = avg("list");
    let (cf, cw) = avg("covers");
    let json = format!(
        "{{\"first_frame_ms\":{first_frame_ms:.0},\"list_fps\":{lf:.1},\"list_worst_ms\":{lw:.1},\"covers\":{covers},\"covers_fps\":{cf:.1},\"covers_worst_ms\":{cw:.1}}}\n"
    );
    let _ = std::fs::write(&b.out, json);
}

fn main() {
    let started = Instant::now();
    let args = parse_args();
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        let bounds = Bounds::centered(None, size(px(1100.), px(820.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| Spike::new(window, cx, &args, started))).detach_and_log_err(cx);
    });
}
