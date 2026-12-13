// 画面の共通の部品（web/app.css の card・help・faint・error-text・tag などに当たるもの）

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub fn text() -> Rgba {
    rgb(0x1f2328)
}

pub fn faint_color() -> Rgba {
    rgb(0x656d76)
}

pub fn subtle() -> Rgba {
    rgb(0xf6f8fa)
}

pub fn border() -> Rgba {
    rgb(0xd0d7de)
}

pub fn error_color() -> Rgba {
    rgb(0xcf222e)
}

pub fn ok_color() -> Rgba {
    rgb(0x1a7f37)
}

// web/app.css の色（ライブラリの印・AS の札）
pub fn accent() -> Rgba {
    rgb(0x2563eb)
}
pub fn accent_soft() -> Rgba {
    rgb(0xeaf1fe)
}
pub fn accent_strong() -> Rgba {
    rgb(0x1d4ed8)
}
pub fn ok_soft() -> Rgba {
    rgb(0xe8f5ec)
}
pub fn warn() -> Rgba {
    rgb(0x92400e)
}
pub fn warn_soft() -> Rgba {
    rgb(0xfdf3e2)
}
pub fn line() -> Rgba {
    rgb(0xe3e6eb)
}
pub fn line_strong() -> Rgba {
    rgb(0xcfd4db)
}
pub fn muted() -> Rgba {
    rgb(0x4b5563)
}
pub fn surface2() -> Rgba {
    rgb(0xf8fafc)
}

/// 見出しと、その横の小さな説明
pub fn page_head(title: impl Into<SharedString>, meta: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap_3()
        .child(div().text_size(px(22.)).font_weight(FontWeight::BOLD).child(title.into()))
        .child(div().text_color(faint_color()).child(meta.into()))
}

/// 枠で囲んだまとまり（見出しつき）
pub fn card(title: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(border())
        .bg(rgb(0xffffff))
        .child(div().text_size(px(16.)).font_weight(FontWeight::BOLD).child(title))
}

pub fn help(text: impl Into<SharedString>) -> Div {
    div().text_color(faint_color()).child(text.into())
}

pub fn faint(text: impl Into<SharedString>) -> Div {
    div().text_color(faint_color()).text_size(px(13.)).child(text.into())
}

pub fn error_text(text: String) -> Div {
    div().text_color(error_color()).child(text)
}

/// ボタンを横に並べる（入りきらなければ折り返す）
pub fn buttons() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

/// 保存した・失敗した、の知らせ
pub fn status_line(text: String, ok: bool) -> Div {
    div()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(if ok { ok_color() } else { error_color() })
        .text_color(if ok { ok_color() } else { error_color() })
        .child(text)
}

/// 画面の上の帯（web の banner。info は青、warn は黄）
pub fn notice(body: impl Into<SharedString>, warn_kind: bool) -> Div {
    div()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(if warn_kind { rgb(0xf0d9b0) } else { rgb(0xc7d8fb) })
        .bg(if warn_kind { warn_soft() } else { accent_soft() })
        .text_color(if warn_kind { warn() } else { text() })
        .child(body.into())
}

/// 確かめる欄（web の .panel-confirm）。見出し（空なら出さない）と文。ボタンは呼ぶ側で足す
pub fn confirm_box(title: impl Into<SharedString>, lines: &[String]) -> Div {
    let title: SharedString = title.into();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(accent())
        .bg(surface2())
        .when(!title.is_empty(), |d| {
            d.child(div().text_size(px(16.)).font_weight(FontWeight::BOLD).child(title))
        })
        .children(lines.iter().map(|t| div().child(t.clone())))
}

/// 欄の小さな見出し（web の .label）
pub fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted())
        .child(text.into())
}

/// 丸い札（web の .tag）。bg が None なら背景なし、edge が Some なら枠を付ける
pub fn tag(text: impl Into<SharedString>, bg: Option<Rgba>, fg: Rgba, edge: Option<Rgba>, bold: bool) -> Div {
    div()
        .px_2()
        .rounded_full()
        .text_size(px(12.))
        .whitespace_nowrap()
        .text_color(fg)
        .when_some(bg, |d, c| d.bg(c))
        .when_some(edge, |d, c| d.border_1().border_color(c))
        .when(bold, |d| d.font_weight(FontWeight::SEMIBOLD))
        .child(text.into())
}
