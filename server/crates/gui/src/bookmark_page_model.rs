// 「ブックマーク」の画面の、読み取りと表示の形を作る関数（画面に頼らない。テストする）。
// web/pages/bookmarks.js と同じ中身

use crate::bookmark_ops::file_label;
use crate::library_model::{date, text, when_text};
use chrono::NaiveDateTime;
use owned_app::bookmark_tools::{BackupsView, BulkPreview, Restored};
use serde_json::Value;

/// バックアップ 1 つ
#[derive(Clone, Debug, PartialEq)]
pub struct Backup {
    pub name: String,
    pub at: Option<NaiveDateTime>,
}

/// Edge のブックマークを戻す別プロセスの状態
#[derive(Clone, Debug, PartialEq)]
pub struct Restore {
    pub state: String,
    pub at: Option<NaiveDateTime>,
    pub source: String,
    pub before: String,
    pub message: String,
}

/// GET /api/backups の中身
#[derive(Debug, PartialEq)]
pub struct Backups {
    pub items: Vec<Backup>,
    /// 書き込み先・戻し先にできるブックマークのファイル
    pub targets: Vec<String>,
    pub restore: Option<Restore>,
    /// 戻す処理の状態をそのまま（待っている間、変わったかを比べる）
    pub restore_raw: Value,
}

impl Restore {
    /// 戻す処理の状態（restore-status.json の中身。別プロセスが書くので JSON のまま受ける）
    fn from_value(r: &Value) -> Option<Restore> {
        r.is_object().then(|| Restore {
            state: text(&r["state"]),
            at: date(&r["at"]),
            source: text(&r["source"]),
            before: text(&r["before"]),
            message: text(&r["message"]),
        })
    }
}

impl Backups {
    pub fn from_view(v: &BackupsView) -> Backups {
        Backups {
            items: v
                .items
                .iter()
                .map(|b| Backup {
                    name: b.name.clone(),
                    at: date(&Value::String(b.at.clone())),
                })
                .collect(),
            targets: v.targets.clone(),
            restore: Restore::from_value(&v.restore),
            restore_raw: v.restore.clone(),
        }
    }

    #[cfg(test)]
    pub fn from_value(v: &Value) -> Backups {
        let r = &v["restore"];
        Backups {
            items: v["items"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|b| Backup {
                            name: text(&b["name"]),
                            at: date(&b["at"]),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            targets: v["targets"]
                .as_array()
                .map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect())
                .unwrap_or_default(),
            restore: Restore::from_value(r),
            restore_raw: r.clone(),
        }
    }
}

impl Restore {
    /// 別プロセスが Edge の終わるのを待っているか
    pub fn waiting(&self) -> bool {
        self.state == "waiting" || self.state == "starting"
    }
}

/// 前回の Edge のブックマークの戻しの一言（文, 気をつけることか）。待っている間と、知らない状態は None
pub fn restore_state_text(r: &Restore, now: NaiveDateTime) -> Option<(String, bool)> {
    let word = match r.state.as_str() {
        "done" => "戻しました",
        "timeout" => "Edge が終わらなかったので、戻していません",
        "failed" => "戻せませんでした",
        "cancelled" => "やめたので、戻していません",
        _ => return None,
    };
    let mut s = format!(
        "前回の Edge のブックマークの戻し（{}、{}）：{word}。",
        when_text(r.at, now),
        r.source
    );
    if !r.before.is_empty() {
        s.push_str(&format!("戻す前の分は {} に残してあります。", r.before));
    }
    if r.state == "failed" {
        s.push_str(&r.message);
    }
    Some((s, r.state != "done"))
}

/// まとめて追加の下見（裏の処理の結果）から、確かめる欄の行。最後の行は「バックアップを取ります」
pub fn preview_lines(p: &BulkPreview) -> Vec<String> {
    let mut lines = Vec::new();
    if p.skipped_in_folder > 0 {
        lines.push(format!("フォルダにすでにある {} 作品は追加しません。", p.skipped_in_folder));
    }
    if p.owned > 0 {
        lines.push(format!("すでに持っている {} 作品は追加しません。", p.owned));
    }
    if p.no_title > 0 {
        lines.push(format!("作品名がわからない {} 作品は、RJ番号を名前にして追加します。", p.no_title));
    }
    if p.title_failed > 0 {
        lines.push(format!(
            "DLsite に接続できず、{} 作品の作品名を取れませんでした（{}）。",
            p.title_failed, p.title_error
        ));
    }
    let missing = p.missing_dirs.len();
    if missing > 0 {
        lines.push(format!(
            "見つからないゲームフォルダ {missing} か所は飛ばしました（その中の作品は「持っている」と判定されません）。"
        ));
    }
    lines.push("追加の前にバックアップを取ります。".into());
    lines
}

/// 追加するものがないときの知らせ
pub fn nothing_text(lines: &[String]) -> String {
    let mut all = vec!["追加するものはありません。".to_string()];
    all.extend(lines.iter().take(lines.len().saturating_sub(1)).cloned());
    all.join("\n")
}

/// Edge のブックマークのファイルか
pub fn is_edge(file: &str) -> bool {
    file.to_lowercase().contains("\\microsoft\\edge\\")
}

/// バックアップで戻す前に確かめる行
pub fn restore_lines(b: &Backup, file: &str, now: NaiveDateTime) -> Vec<String> {
    vec![
        format!("バックアップ：{}（{}）", b.name, when_text(b.at, now)),
        format!("戻し先：{}", file_label(file)),
        if is_edge(file) {
            "Edge のブックマークは、Edge を全部閉じたときに戻します。窓を全部閉じても Edge が裏で動き続けるときは、終わらせてよいか聞きます。今のブックマークも念のためバックアップしてから戻します。".into()
        } else {
            "今のブックマークも念のためバックアップしてから戻します。ブラウザは終了しておいてください。".into()
        },
    ]
}

/// 戻したあとの知らせ（文, 気をつけることか）
pub fn restore_result(r: &Restored) -> (String, bool) {
    match r {
        Restored::BrowserRunning { browsers, .. } => (
            format!(
                "ブラウザ（{}）が起動中なので戻していません。終了してから、もう一度押してください。",
                browsers.join(" / ")
            ),
            true,
        ),
        Restored::EdgeWaiting { timeout_minutes, .. } => (
            [
                "Edge を全部閉じると、ブックマークを戻します。".to_string(),
                "窓を全部閉じても Edge が裏で動き続けるとき（スタートアップ ブーストなど）は、少しして「裏の Edge を終わらせて戻しますか？」と聞きます。".into(),
                format!(
                    "{timeout_minutes} 分たっても Edge が終わらなければ、戻さずにやめます。戻し終わると知らせが出ます。"
                ),
            ]
            .join("\n"),
            false,
        ),
        Restored::Done { before, .. } => (
            format!("戻しました（戻す前の分は {before} に残してあります）。ブラウザを起動して確かめてください。"),
            false,
        ),
    }
}

/// 読み込んだファイルの中身を、入れた文の後ろに足す（間に改行を入れ、最後も改行で終える）
pub fn append_text(cur: &str, add: &str) -> String {
    let add = add.strip_prefix('\u{feff}').unwrap_or(add);
    let sep = if !cur.is_empty() && !cur.ends_with('\n') { "\n" } else { "" };
    format!("{cur}{sep}{add}\n")
}

#[cfg(test)]
mod tests {
    use super::{Backups, append_text, is_edge, nothing_text, preview_lines, restore_lines, restore_result, restore_state_text};
    use chrono::NaiveDateTime;
    use owned_app::bookmark_tools::{BackupView, BackupsView, BulkPreview, Restored};
    use serde_json::json;

    fn now() -> NaiveDateTime {
        NaiveDateTime::parse_from_str("2026-12-01T10:00:00", "%Y-%m-%dT%H:%M:%S").unwrap()
    }

    const EDGE: &str = "C:\\Users\\u\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Bookmarks";

    #[test]
    fn reads_backups() {
        let b = Backups::from_value(&json!({
            "items": [{ "name": "Bookmarks-Edge-20261201-090000.json", "at": "2026-12-01T09:00:00" }],
            "targets": [EDGE, "D:\\b.json"],
            "restore": { "state": "waiting", "at": "2026-12-01T09:30:00", "source": "Bookmarks-x", "before": "", "message": "" }
        }));
        assert_eq!(b.items.len(), 1);
        assert_eq!(b.targets.len(), 2);
        assert!(b.restore.as_ref().unwrap().waiting());
        assert!(restore_state_text(b.restore.as_ref().unwrap(), now()).is_none());
        let none = Backups::from_value(&json!({ "items": [], "targets": [], "restore": null }));
        assert!(none.restore.is_none());
    }

    #[test]
    fn restore_states() {
        let b = Backups::from_value(&json!({ "restore": {
            "state": "failed", "at": "2026-12-01T09:30:00", "source": "Bookmarks-x", "before": "Bookmarks-y", "message": "止まりました。" } }));
        let (t, warn) = restore_state_text(b.restore.as_ref().unwrap(), now()).unwrap();
        assert!(warn);
        assert_eq!(
            t,
            "前回の Edge のブックマークの戻し（今日 9:30、Bookmarks-x）：戻せませんでした。戻す前の分は Bookmarks-y に残してあります。止まりました。"
        );
    }

    #[test]
    fn preview() {
        let lines = preview_lines(&BulkPreview {
            added: 3,
            owned: 2,
            no_title: 1,
            missing_dirs: vec!["E:\\x".into()],
            ..Default::default()
        });
        assert_eq!(
            lines,
            vec![
                "すでに持っている 2 作品は追加しません。",
                "作品名がわからない 1 作品は、RJ番号を名前にして追加します。",
                "見つからないゲームフォルダ 1 か所は飛ばしました（その中の作品は「持っている」と判定されません）。",
                "追加の前にバックアップを取ります。",
            ]
        );
        let lines = preview_lines(&BulkPreview {
            skipped_in_folder: 4,
            ..Default::default()
        });
        assert_eq!(
            nothing_text(&lines),
            "追加するものはありません。\nフォルダにすでにある 4 作品は追加しません。"
        );
    }

    #[test]
    fn restore_texts() {
        assert!(is_edge(EDGE));
        assert!(!is_edge("D:\\b.json"));
        let b = Backups::from_value(&json!({ "items": [{ "name": "Bookmarks-1.json", "at": "2026-11-30T08:00:00" }] }));
        let lines = restore_lines(&b.items[0], EDGE, now());
        assert_eq!(lines[0], "バックアップ：Bookmarks-1.json（昨日 8:00）");
        assert_eq!(lines[1], "戻し先：Edge（Default）");
        assert!(lines[2].starts_with("Edge のブックマークは"));
        let file = String::from("D:\\b.json");
        let (t, warn) = restore_result(&Restored::BrowserRunning {
            file: file.clone(),
            browsers: vec!["chrome".into()],
        });
        assert!(warn && t.contains("（chrome）"));
        let (t, warn) = restore_result(&Restored::EdgeWaiting {
            file: file.clone(),
            timeout_minutes: 30,
        });
        assert!(!warn && t.contains("30 分たっても"));
        let (t, _) = restore_result(&Restored::Done {
            file,
            before: "Bookmarks-2.json".into(),
        });
        assert!(t.starts_with("戻しました（戻す前の分は Bookmarks-2.json"));
    }

    /// 型から読んだものと、同じ中身を JSON（GET /api/backups の形）にして読んだものが同じ
    #[test]
    fn from_view_same_as_json() {
        let v = BackupsView {
            items: vec![BackupView {
                name: "Bookmarks-Edge-20261201-090000.json".into(),
                at: "2026-12-01T09:00:00".into(),
                browser: "Edge".into(),
                size: 120,
            }],
            targets: vec![EDGE.into()],
            dir: "X:\\data\\bookmark-backups".into(),
            restore: json!({ "state": "waiting", "at": "2026-12-01T09:30:00", "source": "Bookmarks-x", "before": "", "message": "" }),
        };
        let (a, b) = (Backups::from_view(&v), Backups::from_value(&serde_json::to_value(&v).unwrap()));
        assert_eq!(a, b);
        assert!(a.items[0].at.is_some() && a.restore.unwrap().waiting());
    }

    #[test]
    fn appends() {
        assert_eq!(append_text("", "\u{feff}a"), "a\n");
        assert_eq!(append_text("x", "a\n"), "x\na\n\n");
        assert_eq!(append_text("x\n", "a"), "x\na\n");
    }
}
