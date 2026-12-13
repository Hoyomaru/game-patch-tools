// 裏の処理（/api/jobs）を始めて、終わるまで見守る。進み具合の帯と「やめる」（web/lib/job.js に当たるもの）。
// ライブラリ（集める・表紙を取る）と更新（AS で調べる・新しい版を取り込む）で使う

use crate::api::Api;
use crate::ui;
use gpui_kit::component::button::*;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// 裏の処理の様子を見に行く間（web/lib/job.js と同じ）
const POLL: Duration = Duration::from_millis(500);

/// やめたときの Err の文言（やめたことで振る舞いを変える画面が見分けに使う）
pub const CANCELLED: &str = "やめました。";
pub const BUSY: &str = "ほかの処理が動いています。終わるのを待ってください。";

/// 動いている裏の処理
pub struct Job {
    pub message: String,
    pub done: i64,
    pub total: i64,
    pub cancel: Arc<AtomicBool>,
}

/// 裏の処理を 1 つ持つ画面
pub trait JobPage: Sized + 'static {
    fn api(&self) -> &Api;
    fn job(&mut self) -> &mut Option<Job>;
}

/// 裏の処理を始め（POST path に body を送る）、終わるまで進み具合を出す。終わったら done を呼ぶ。
/// 同じ画面でほかの処理が動いていれば、始めずに done に Err（BUSY）を渡す
pub fn start<T: JobPage>(
    page: &mut T,
    path: &'static str,
    body: Value,
    title: &str,
    window: &mut Window,
    cx: &mut Context<T>,
    done: impl FnOnce(&mut T, Result<Value, String>, &mut Window, &mut Context<T>) + 'static,
) {
    if page.job().is_some() {
        done(page, Err(BUSY.into()), window, cx);
        cx.notify();
        return;
    }
    let api = page.api().clone();
    let cancel = Arc::new(AtomicBool::new(false));
    *page.job() = Some(Job {
        message: title.to_string(),
        done: 0,
        total: 0,
        cancel: cancel.clone(),
    });
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
        let r = follow(api, path, body, cancel, &this, cx).await;
        let _ = this.update_in(cx, |this, window, cx| {
            *this.job() = None;
            done(this, r, window, cx);
            cx.notify();
        });
    })
    .detach();
}

async fn follow<T: JobPage>(
    api: Api,
    path: &'static str,
    body: Value,
    cancel: Arc<AtomicBool>,
    this: &WeakEntity<T>,
    cx: &mut AsyncWindowContext,
) -> Result<Value, String> {
    let a = api.clone();
    let started = cx
        .background_executor()
        .spawn(async move { a.call("POST", path, Some(&body)) })
        .await?;
    let id = started["id"]
        .as_str()
        .ok_or_else(|| "処理を始められませんでした。".to_string())?
        .to_string();
    let mut cancel_sent = false;
    loop {
        cx.background_executor().timer(POLL).await;
        if cancel.load(Ordering::Relaxed) && !cancel_sent {
            cancel_sent = true;
            let (a, p) = (api.clone(), format!("/api/jobs/{id}/cancel"));
            // 終わっていれば何もしない
            let _ = cx.background_executor().spawn(async move { a.call("POST", &p, None) }).await;
        }
        let (a, p) = (api.clone(), format!("/api/jobs/{id}"));
        let j = cx.background_executor().spawn(async move { a.get(&p) }).await?;
        let _ = this.update(cx, |this, cx| {
            if let Some(job) = this.job() {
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
            Some("cancelled") => return Err(CANCELLED.into()),
            Some("failed") => return Err(j["error"].as_str().unwrap_or("うまくいきませんでした。").to_string()),
            _ => {}
        }
    }
}

fn cancel<T: JobPage>(page: &mut T, cx: &mut Context<T>) {
    if let Some(job) = page.job() {
        job.cancel.store(true, Ordering::Relaxed);
        job.message = "やめています…".into();
        cx.notify();
    }
}

/// 進み具合の帯と「やめる」
pub fn bar<T: JobPage>(job: &Job, cx: &mut Context<T>) -> Div {
    let pct = if job.total > 0 { job.done as f32 / job.total as f32 } else { 0. };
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
                        .on_click(cx.listener(|this, _, _, cx| cancel(this, cx))),
                ),
        )
        .child(
            div()
                .h(px(6.))
                .w_full()
                .rounded_full()
                .bg(ui::line())
                .child(div().h_full().rounded_full().bg(ui::accent()).w(relative(pct))),
        )
}
