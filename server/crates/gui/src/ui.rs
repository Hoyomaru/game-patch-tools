// 画面の共通の部品（web/app.css の card・help・faint・error-text などに当たるもの）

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

/// 見出しと、その横の小さな説明
pub fn page_head(title: &'static str, meta: &'static str) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap_3()
        .child(div().text_size(px(22.)).font_weight(FontWeight::BOLD).child(title))
        .child(div().text_color(faint_color()).child(meta))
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

pub fn help(text: &'static str) -> Div {
    div().text_color(faint_color()).child(text)
}

pub fn faint(text: &'static str) -> Div {
    div().text_color(faint_color()).text_size(px(13.)).child(text)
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
