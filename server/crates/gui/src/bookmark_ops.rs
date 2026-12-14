// ブックマークを書き換える流れ（消す・足す・移す）の共通部分（web/ui/bookmark-ops.js の runBookmarkWrite に当たるもの）。
// サーバーの結果（needExtension / edge / done / skipped / browserRunning）を受けて、
// 拡張機能の入れ方・Edge で「実行する」までの手順・結果の一言を、画面の中の欄で進める。
// web 版は await で答えを待つが、ここでは今の段（Stage）を覚えておき、ボタンが押されたら次へ進める

use crate::api::Api;
use crate::ui;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::*;
use gpui_kit::*;
use owned_app::check::WriteResult;
use std::collections::VecDeque;
use std::sync::Arc;

/// 書き換えの途中で、今出している欄
enum Stage {
    /// サーバーの答えを待っている（出す文）
    Working(String),
    /// 拡張機能がまだ入っていない（入れるフォルダ）
    NeedExtension(String),
    /// Edge で DLsite のページを開いた。「済んだ」を待っている
    Edge,
}

/// 拡張機能で書き換える 1 つのファイルの手順
struct EdgeRun {
    id: String,
    file: String,
    /// 今の回（0 から）と回の数
    step: usize,
    steps: usize,
    changed: bool,
}

/// 書き換えを頼む操作（拡張機能を入れたと答えたら、もう一度呼ぶ）。裏のスレッドで呼ぶ
pub type Request = Arc<dyn Fn(&Api) -> Result<Vec<WriteResult>, String> + Send + Sync>;

/// 動いている書き換え
pub struct Write {
    request: Request,
    /// 「消しました」「足しました」「移しました」
    verb: &'static str,
    /// まだ見ていないサーバーの結果
    queue: VecDeque<WriteResult>,
    edge: Option<EdgeRun>,
    report: Vec<String>,
    any_change: bool,
    stage: Stage,
}

/// ブックマークを書き換える画面
pub trait WritePage: Sized + 'static {
    fn api(&self) -> &Api;
    fn write(&mut self) -> &mut Option<Write>;
    /// 書き換えが終わった（report：結果の一言。any_change：どれかが変わった）
    fn write_done(&mut self, report: Vec<String>, any_change: bool, window: &mut Window, cx: &mut Context<Self>);
}

/// 書き換えを始める（request を呼ぶ。拡張機能を入れたと答えたら、もう一度呼ぶ）
pub fn start<T: WritePage>(
    page: &mut T,
    request: impl Fn(&Api) -> Result<Vec<WriteResult>, String> + Send + Sync + 'static,
    verb: &'static str,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    if page.write().is_some() {
        return;
    }
    *page.write() = Some(Write {
        request: Arc::new(request),
        verb,
        queue: VecDeque::new(),
        edge: None,
        report: Vec::new(),
        any_change: false,
        stage: Stage::Working("書き換えています…".into()),
    });
    call(page, window, cx);
}

/// 裏のスレッドで f を呼び、答えで then を呼ぶ。失敗したら、その文を結果に足して終える
fn request<T: WritePage, R: Send + 'static>(
    page: &T,
    f: impl FnOnce(&Api) -> Result<R, String> + Send + 'static,
    window: &mut Window,
    cx: &mut Context<T>,
    then: impl FnOnce(&mut T, R, &mut Window, &mut Context<T>) + 'static,
) {
    let api = page.api().clone();
    cx.spawn_in(window, async move |this, cx| {
        let r = cx.background_executor().spawn(async move { f(&api) }).await;
        let _ = this.update_in(cx, |this, window, cx| {
            match r {
                Ok(v) => then(this, v, window, cx),
                Err(e) => {
                    if let Some(w) = this.write() {
                        w.report.push(e);
                    }
                    finish(this, window, cx);
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn set_stage<T: WritePage>(page: &mut T, stage: Stage, cx: &mut Context<T>) {
    if let Some(w) = page.write() {
        w.stage = stage;
    }
    cx.notify();
}

fn call<T: WritePage>(page: &mut T, window: &mut Window, cx: &mut Context<T>) {
    let Some(w) = page.write() else { return };
    let req = w.request.clone();
    request(
        page,
        move |api| req(api),
        window,
        cx,
        |this, results, window, cx| {
            let Some(w) = this.write() else { return };
            let need = results.iter().find_map(|x| match x {
                WriteResult::NeedExtension { extension_dir, .. } => Some(extension_dir.clone()),
                _ => None,
            });
            if let Some(dir) = need {
                w.stage = Stage::NeedExtension(dir);
                return;
            }
            w.queue = results.into();
            advance(this, window, cx);
        },
    );
}

/// 拡張機能を入れたと答えた：覚えてから、もう一度頼む
fn extension_ready<T: WritePage>(page: &mut T, window: &mut Window, cx: &mut Context<T>) {
    set_stage(page, Stage::Working("書き換えています…".into()), cx);
    let api = page.api().clone();
    cx.spawn_in(window, async move |this, cx| {
        let r = cx
            .background_executor()
            .spawn(async move {
                api.update_settings(&owned_app::settings::SettingsPatch {
                    extension_ready: Some(true),
                    ..Default::default()
                })
            })
            .await;
        let _ = this.update_in(cx, |this, window, cx| match r {
            Ok(_) => call(this, window, cx),
            Err(e) => {
                if let Some(w) = this.write() {
                    w.report.push(e);
                }
                finish(this, window, cx);
            }
        });
    })
    .detach();
}

/// 次の結果へ。一言で済むものは結果に足し、拡張機能の手順があれば 1 回目を開く。なくなれば終える
fn advance<T: WritePage>(page: &mut T, window: &mut Window, cx: &mut Context<T>) {
    loop {
        let Some(w) = page.write() else { return };
        let Some(x) = w.queue.pop_front() else { break };
        if let Some(line) = result_line(&x, w.verb) {
            if done_count(&x) > 0 {
                w.any_change = true;
            }
            w.report.push(line);
            continue;
        }
        let WriteResult::Edge { id, file, steps, .. } = x else {
            continue;
        };
        w.edge = Some(EdgeRun {
            id,
            file,
            step: 0,
            steps,
            changed: false,
        });
        open_step(page, window, cx);
        return;
    }
    finish(page, window, cx);
}

/// 拡張機能の手順の今の回を、Edge で開く
fn open_step<T: WritePage>(page: &mut T, window: &mut Window, cx: &mut Context<T>) {
    let Some(e) = page.write().as_ref().and_then(|w| w.edge.as_ref()) else {
        return;
    };
    if e.step >= e.steps {
        edge_end(page, false, window, cx);
        return;
    }
    let (id, step) = (e.id.clone(), e.step);
    set_stage(page, Stage::Working("Edge で開いています…".into()), cx);
    request(
        page,
        move |api| api.bookmark_op_open(&id, step),
        window,
        cx,
        |this, _, _, cx| set_stage(this, Stage::Edge, cx),
    );
}

/// 「済んだ」：Edge がブックマークを書き出すのを待ち、次の回へ
fn step_done<T: WritePage>(page: &mut T, window: &mut Window, cx: &mut Context<T>) {
    let Some(e) = page.write().as_ref().and_then(|w| w.edge.as_ref()) else {
        return;
    };
    let (id, step) = (e.id.clone(), e.step);
    set_stage(page, Stage::Working("Edge がブックマークを書き出すのを待っています…".into()), cx);
    request(
        page,
        move |api| api.bookmark_op_done(&id, step),
        window,
        cx,
        |this, changed, window, cx| {
            if let Some(e) = this.write().as_mut().and_then(|w| w.edge.as_mut()) {
                e.changed |= changed;
                e.step += 1;
            }
            open_step(this, window, cx);
        },
    );
}

/// 拡張機能の手順を終える（stopped：「やめる」を押した）
fn edge_end<T: WritePage>(page: &mut T, stopped: bool, window: &mut Window, cx: &mut Context<T>) {
    if let Some(w) = page.write()
        && let Some(e) = w.edge.take()
    {
        let name = file_label(&e.file);
        if e.changed {
            w.any_change = true;
            w.report.push(format!(
                "{name}：Edge の拡張機能で{}{}（数は Edge のページに出ています）",
                w.verb,
                if stopped {
                    "（途中でやめたので、一部だけ）"
                } else {
                    ""
                }
            ));
        } else if stopped {
            w.report.push(format!("{name}：やめたので、変えていません"));
        } else {
            w.report.push(format!(
                "{name}：ブックマークのファイルが書き換わっていません。「実行する」を押していなければ、何も変わっていません。"
            ));
        }
    }
    advance(page, window, cx);
}

fn finish<T: WritePage>(page: &mut T, window: &mut Window, cx: &mut Context<T>) {
    if let Some(w) = page.write().take() {
        page.write_done(w.report, w.any_change, window, cx);
    }
    cx.notify();
}

/// 拡張機能を入れる前に「やめる」を押した
fn cancel<T: WritePage>(page: &mut T, window: &mut Window, cx: &mut Context<T>) {
    page.write().take();
    page.write_done(vec!["やめたので、何も変えていません。".into()], false, window, cx);
    cx.notify();
}

/// 書き換えの途中の欄（拡張機能の入れ方・Edge の手順・待っている文）
pub fn panel<T: WritePage>(w: &Write, cx: &mut Context<T>) -> Div {
    match &w.stage {
        Stage::Working(msg) => ui::confirm_box("", &[]).child(msg.clone()),
        Stage::NeedExtension(dir) => ui::confirm_box(
            "Edge の拡張機能を入れてください（最初の 1 回だけ）",
            &[
                "Edge のブックマークは、Edge の拡張機能「Ludifolio」に書き換えてもらいます（Ludifolio が直接書き換えると、同期で元に戻されてしまうため）。".into(),
                "1. Edge のアドレス欄に edge://extensions と入れて開く　2. 左の「開発者モード」をオンにする　3. 「展開して読み込み」を押し、次のフォルダを選ぶ".into(),
                dir.clone(),
            ],
        )
        .child(
            ui::buttons()
                .child(
                    Button::new("bm-ext-ok")
                        .label("入れました")
                        .small()
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| extension_ready(this, window, cx))),
                )
                .child(
                    Button::new("bm-ext-cancel")
                        .label("やめる")
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| cancel(this, window, cx))),
                ),
        ),
        Stage::Edge => {
            let part = w
                .edge
                .as_ref()
                .filter(|e| e.steps > 1)
                .map(|e| format!("（{} / {} 回目）", e.step + 1, e.steps))
                .unwrap_or_default();
            ui::confirm_box(
                format!("Edge で DLsite のページを開きました{part}"),
                &[
                    "ページの右下に出る内容を確かめて「実行する」を押し、結果が出たら、ここの「済んだ」を押してください。".into(),
                    "ページに何も出ないときは、拡張機能が入っているか確かめてください。".into(),
                ],
            )
            .child(
                ui::buttons()
                    .child(
                        Button::new("bm-step-done")
                            .label("済んだ")
                            .small()
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| step_done(this, window, cx))),
                    )
                    .child(
                        Button::new("bm-step-stop")
                            .label("やめる")
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| edge_end(this, true, window, cx))),
                    ),
            )
        }
    }
}

// ---------- 描かない計算 ----------

/// done の数（消したものは removed、足した・移したものは count）。done でなければ 0
fn done_count(x: &WriteResult) -> usize {
    match x {
        WriteResult::Done { removed, count, .. } => removed.or(*count).unwrap_or(0),
        _ => 0,
    }
}

/// ブックマークのファイルの呼び名（Edge・Chrome はプロフィールの名前、ほかはパスのまま）
pub fn file_label(path: &str) -> String {
    let parts: Vec<&str> = path.split('\\').collect();
    let n = parts.len();
    if n >= 5
        && parts[n - 1].eq_ignore_ascii_case("Bookmarks")
        && parts[n - 3].eq_ignore_ascii_case("User Data")
        && !parts[n - 2].is_empty()
    {
        let (a, b) = (parts[n - 5], parts[n - 4]);
        let browser = if a.eq_ignore_ascii_case("Microsoft") && b.eq_ignore_ascii_case("Edge") {
            Some("Edge")
        } else if a.eq_ignore_ascii_case("Google") && b.eq_ignore_ascii_case("Chrome") {
            Some("Chrome")
        } else {
            None
        };
        if let Some(browser) = browser {
            return format!("{browser}（{}）", parts[n - 2]);
        }
    }
    path.to_string()
}

/// 書き換えの結果の一言（Edge の拡張機能の手順のもの（edge）は、手順を進める側で作るので None）
pub fn result_line(x: &WriteResult, verb: &str) -> Option<String> {
    match x {
        WriteResult::Done { file, backup, .. } => {
            let name = file_label(file);
            let leaf = backup.rsplit(['\\', '/']).next().unwrap_or("");
            let tail = if backup.is_empty() {
                String::new()
            } else {
                format!("（バックアップ：{leaf}）")
            };
            Some(format!("{name}：{} 件{verb}{tail}", done_count(x)))
        }
        WriteResult::Skipped { file, reason } => Some(format!("{}：{reason}", file_label(file))),
        WriteResult::BrowserRunning { file, browsers } => Some(format!(
            "{}：ブラウザ（{}）が起動中なので変えていません。終了してから、もう一度押してください。",
            file_label(file),
            browsers.join(" / ")
        )),
        WriteResult::NeedExtension { file, .. } => Some(format!("{}：拡張機能が入っていないので、変えていません。", file_label(file))),
        WriteResult::Edge { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    // super::* だと gpui の test（属性）も入り、ふつうの #[test] と取り違えるので、使うものだけを入れる
    use super::{file_label, result_line};
    use owned_app::check::WriteResult;

    #[test]
    fn labels() {
        assert_eq!(
            file_label("C:\\Users\\u\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Bookmarks"),
            "Edge（Default）"
        );
        assert_eq!(
            file_label("C:\\x\\Google\\Chrome\\User Data\\Profile 1\\Bookmarks"),
            "Chrome（Profile 1）"
        );
        assert_eq!(file_label("D:\\export\\bookmarks.html"), "D:\\export\\bookmarks.html");
    }

    #[test]
    fn lines() {
        let f = "C:\\x\\Microsoft\\Edge\\User Data\\Default\\Bookmarks";
        let done = WriteResult::Done {
            file: f.into(),
            removed: Some(3),
            count: None,
            backup: "C:\\b\\Bookmarks-20261201.json".into(),
        };
        assert_eq!(
            result_line(&done, "消しました").unwrap(),
            "Edge（Default）：3 件消しました（バックアップ：Bookmarks-20261201.json）"
        );
        let moved = WriteResult::Done {
            file: "D:\\b.json".into(),
            removed: None,
            count: Some(2),
            backup: String::new(),
        };
        assert_eq!(result_line(&moved, "移しました").unwrap(), "D:\\b.json：2 件移しました");
        let running = WriteResult::BrowserRunning {
            file: "D:\\b.json".into(),
            browsers: vec!["chrome".into(), "vivaldi".into()],
        };
        assert!(result_line(&running, "").unwrap().contains("（chrome / vivaldi）が起動中"));
        let edge = WriteResult::Edge {
            id: "x".into(),
            file: f.into(),
            folder: String::new(),
            steps: 1,
        };
        assert_eq!(result_line(&edge, ""), None);
    }
}
