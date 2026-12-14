// 裏の処理（App の jobs。様子は Api::job_status）を始めて、終わるまで見守る。進み具合の帯と「やめる」（web/lib/job.js に当たるもの）。
// ライブラリ（集める・表紙を取る）と更新（AS で調べる・新しい版を取り込む）で使う

use crate::api::Api;
use crate::ui;
use gpui_kit::component::button::*;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use owned_app::jobs::JobState;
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

/// 裏の処理を始める操作（答えは処理の id）。裏のスレッドで呼ぶ
pub trait Begin: FnOnce(&Api) -> Result<String, String> + Send + 'static {}
impl<F: FnOnce(&Api) -> Result<String, String> + Send + 'static> Begin for F {}

/// 裏の処理を始め（POST path に body を送る）、終わるまで進み具合を出す（まだ型のある操作にしていない画面のため）
pub fn start<T: JobPage>(
    page: &mut T,
    path: &'static str,
    body: Value,
    title: &str,
    window: &mut Window,
    cx: &mut Context<T>,
    done: impl FnOnce(&mut T, Result<Value, String>, &mut Window, &mut Context<T>) + 'static,
) {
    let begin = move |api: &Api| {
        let started = api.call("POST", path, Some(&body))?;
        started["id"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| "処理を始められませんでした。".to_string())
    };
    start_with(page, begin, title, window, cx, done);
}

/// 裏の処理を begin で始め、終わるまで進み具合を出す。終わったら done に結果を渡す。
/// 同じ画面でほかの処理が動いていれば、始めずに done に Err（BUSY）を渡す
pub fn start_with<T: JobPage>(
    page: &mut T,
    begin: impl Begin,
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
        let r = follow(api, begin, cancel, &this, cx).await;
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
    begin: impl Begin,
    cancel: Arc<AtomicBool>,
    this: &WeakEntity<T>,
    cx: &mut AsyncWindowContext,
) -> Result<Value, String> {
    let a = api.clone();
    let id = cx.background_executor().spawn(async move { begin(&a) }).await?;
    let mut cancel_sent = false;
    loop {
        cx.background_executor().timer(POLL).await;
        if cancel.load(Ordering::Relaxed) && !cancel_sent {
            cancel_sent = true;
            let (a, id) = (api.clone(), id.clone());
            // 終わっていれば何もしない
            let _ = cx.background_executor().spawn(async move { a.job_cancel(&id) }).await;
        }
        let (a, i) = (api.clone(), id.clone());
        let j = cx.background_executor().spawn(async move { a.job_status(&i) }).await?;
        let _ = this.update(cx, |this, cx| {
            if let Some(job) = this.job() {
                if !j.message.is_empty() && !cancel_sent {
                    job.message = j.message.clone();
                }
                job.done = j.done;
                job.total = j.total;
            }
            cx.notify();
        });
        match j.state {
            JobState::Done => return Ok(j.result),
            JobState::Cancelled => return Err(CANCELLED.into()),
            JobState::Failed => {
                return Err(if j.error.is_empty() {
                    "うまくいきませんでした。".to_string()
                } else {
                    j.error
                });
            }
            JobState::Running => {}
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
