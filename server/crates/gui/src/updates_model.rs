// 「更新」の画面の中身（描かない計算。web/lib/format.js の更新の所と同じ）。テストはこのファイルの下

use crate::library_model::{date, fold, text, ver_text};
use chrono::NaiveDateTime;
use serde_json::Value;

/// GET /api/updates の 1 行：持っている作品のうち、AS に手元より新しい版があるもの
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub code: String,
    pub title: String,
    pub name: String,
    pub path: String,
    pub is_archive: bool,
    pub folder_ver: String,
    pub local_ver: String,
    pub latest: String,
    pub url: String,
    /// フォルダ名の版を AS の最新にした（直した）
    pub fixed: bool,
    /// 名前を戻すための記録（なければ空）
    pub undo_log: String,
    /// フォルダ名に入れる版の案（AS の最新から）
    pub suggested: String,
}

impl Row {
    pub fn from_value(v: &Value) -> Row {
        Row {
            code: text(&v["code"]),
            title: text(&v["title"]),
            name: text(&v["name"]),
            path: text(&v["path"]),
            is_archive: v["isArchive"].as_bool().unwrap_or(false),
            folder_ver: text(&v["folderVer"]),
            local_ver: text(&v["localVer"]),
            latest: text(&v["latest"]),
            url: text(&v["url"]),
            fixed: v["fixed"].as_bool().unwrap_or(false),
            undo_log: text(&v["undoLog"]),
            suggested: text(&v["suggested"]),
        }
    }

    /// 出す名前（作品名がなければフォルダ名）
    pub fn label(&self) -> &str {
        if self.title.is_empty() { &self.name } else { &self.title }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Data {
    pub received_at: Option<NaiveDateTime>,
    pub owned_count: i64,
    pub missing_dirs: Vec<String>,
    pub unreadable_dirs: Vec<String>,
    pub has_results: bool,
    pub rows: Vec<Row>,
    /// AS で調べている途中（結果が届くのを待つ）
    pub checking: bool,
    pub done: bool,
    pub done_at: Option<NaiveDateTime>,
}

impl Data {
    pub fn from_value(v: &Value) -> Data {
        let strings = |x: &Value| -> Vec<String> {
            x.as_array()
                .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect())
                .unwrap_or_default()
        };
        Data {
            received_at: date(&v["receivedAt"]),
            owned_count: v["ownedCount"].as_i64().unwrap_or(0),
            missing_dirs: strings(&v["missingDirs"]),
            unreadable_dirs: strings(&v["unreadableDirs"]),
            has_results: v["hasResults"].as_bool().unwrap_or(false),
            rows: v["rows"]
                .as_array()
                .map(|a| a.iter().map(Row::from_value).collect())
                .unwrap_or_default(),
            checking: v["checking"].as_bool().unwrap_or(false),
            done: v["done"].as_bool().unwrap_or(false),
            done_at: date(&v["doneAt"]),
        }
    }

    /// まだ直していない（新しい版がある）作品の数
    pub fn todo(&self) -> usize {
        self.rows.iter().filter(|r| !r.fixed).count()
    }
}

/// 画面に何を出すか（web の updatesView）
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    /// AS の結果がまだない
    Start,
    /// 結果はあるが、持っている作品をまだ集めていない（TSV を先に読み込んだなど）
    NeedOwned,
    /// 新しい版がある作品はない
    Nothing,
    List,
}

pub fn view(d: &Data) -> View {
    if !d.has_results {
        View::Start
    } else if d.owned_count == 0 {
        View::NeedOwned
    } else if d.rows.is_empty() {
        View::Nothing
    } else {
        View::List
    }
}

/// 「手元 → AS の最新」。分からない方は —
pub fn version_arrow(local: &str, latest: &str) -> String {
    let t = |v: &str| {
        let s = ver_text(v);
        if s.is_empty() { "—".to_string() } else { s }
    };
    format!("{} → {}", t(local), t(latest))
}

/// 版を直すボタンの文言
pub fn fix_label(suggested: &str) -> String {
    if suggested.is_empty() {
        "版を入れる…".into()
    } else {
        format!("版を {suggested} に")
    }
}

/// 作品名・RJ 番号・フォルダ名に、絞り込みの言葉を含む行（rows の番号）。直した行は後ろへ（それぞれの中の順は保つ）
pub fn shown_rows(rows: &[Row], filter: &str) -> Vec<usize> {
    let q = fold(filter.trim());
    let hit = |r: &Row| q.is_empty() || [&r.title, &r.code, &r.name].iter().any(|v| fold(v).contains(&q));
    let mut out: Vec<usize> = (0..rows.len()).filter(|&i| !rows[i].fixed && hit(&rows[i])).collect();
    out.extend((0..rows.len()).filter(|&i| rows[i].fixed && hit(&rows[i])));
    out
}

/// 飛ばしたゲームフォルダの知らせ（見つからない・開けない）。どちらもなければ空。
/// missing_tail は「見つからない」の文のあとに足す言葉（照らし合わせでは「持っていない」になったことを書く）
pub fn skipped_dirs_text(missing: &[String], unreadable: &[String], missing_tail: &str) -> String {
    const MAX: usize = 10;
    let mut lines = Vec::new();
    if !missing.is_empty() {
        lines.push(format!(
            "見つからないゲームフォルダ {} か所を飛ばしました。ドライブがつながっているか確かめてください{missing_tail}。",
            missing.len()
        ));
        lines.extend(missing.iter().cloned());
    }
    if !unreadable.is_empty() {
        lines.push(format!(
            "開けないフォルダ {} か所を飛ばしました（権限がない・パスが長すぎる など）。この中の作品は判定できていません。",
            unreadable.len()
        ));
        lines.extend(unreadable.iter().take(MAX).cloned());
        if unreadable.len() > MAX {
            lines.push(format!("ほか {} か所", unreadable.len() - MAX));
        }
    }
    lines.join("\n")
}

/// 古い版の扱い
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Old {
    /// ごみ箱へ送る（セーブは退避してから、新しい版へ写す）
    Recycle,
    /// 残す（新しい版へセーブを写すだけ）
    Keep,
}

impl Old {
    pub fn value(self) -> &'static str {
        match self {
            Old::Recycle => "recycle",
            Old::Keep => "keep",
        }
    }
}

/// 新しい版の取り込み：下見（POST /api/updates/new-version/preview の答え）と選んだ扱いから、何が起きるかの行
pub fn import_plan_lines(p: &Value, old: Old, archive_recycle: bool) -> Vec<String> {
    let source = text(&p["sourceName"]);
    let new_name = text(&p["newName"]);
    let old_name = text(&p["oldName"]);
    let is_archive = p["sourceIsArchive"].as_bool().unwrap_or(false);
    let mut lines = vec![if is_archive {
        format!("{source} を古い版の横に展開して、名前を「{new_name}」にします。")
    } else {
        format!("{source} を古い版の横へ移して、名前を「{new_name}」にします。")
    }];
    let sv = &p["oldSaves"];
    if !sv.is_object() {
        lines.push("古い版にセーブはありません。".into());
    } else if sv["tooBig"].as_bool().unwrap_or(false) {
        lines.push(format!(
            "古い版のセーブらしいものが多すぎるので、写しません{}",
            if old == Old::Recycle {
                "（古い版も消しません）。"
            } else {
                "。"
            }
        ));
    } else {
        let n = sv["count"].as_i64().unwrap_or(0);
        lines.push(match old {
            Old::Recycle => format!("古い版のセーブ {n} 件を save-backups へ退避し、新しい版にセーブがなければ写します。"),
            Old::Keep => format!("古い版のセーブ {n} 件を、新しい版にセーブがなければ写します。"),
        });
    }
    lines.push(match old {
        Old::Keep => format!("古い版「{old_name}」は残します。"),
        Old::Recycle if p["oldCanRecycle"].as_bool().unwrap_or(false) => {
            format!("古い版「{old_name}」はごみ箱へ送ります（ごみ箱から戻せます）。")
        }
        Old::Recycle => format!("古い版「{old_name}」はごみ箱が使えない場所にあるので、消すと元に戻せません。"),
    });
    if archive_recycle && is_archive {
        lines.push(if p["sourceCanRecycle"].as_bool().unwrap_or(false) {
            format!("うまくいったら、{source} をごみ箱へ送ります。")
        } else {
            format!("{source} はごみ箱が使えない場所なので、残します。")
        });
    }
    lines
}

/// 退避先の、終わりの 2 段（save-backups\作品）
fn tail2(dir: &str) -> String {
    let parts: Vec<&str> = dir.split(['\\', '/']).collect();
    parts[parts.len().saturating_sub(2)..].join("\\")
}

/// 新しい版の取り込み：終わったあとの知らせの行
pub fn import_result_lines(r: &Value) -> Vec<String> {
    let b = |k: &str| r[k].as_bool().unwrap_or(false);
    let old_text = if b("oldRemoved") {
        if b("oldRecycled") {
            "古い版はごみ箱へ送りました。"
        } else {
            "古い版は消しました。"
        }
    } else if r["oldMode"] == "keep" {
        "古い版は残してあります（いらなくなったら「重なった作品」で片付けられます）。"
    } else {
        ""
    };
    let mut lines = vec![format!("「{}」を取り込みました。{old_text}", text(&r["newName"]))];
    let copied = r["savesCopied"].as_i64().unwrap_or(0);
    if r["savesBackedUp"].as_i64().unwrap_or(0) > 0 {
        let mut line = format!("セーブ：古い版から退避しました（{}）。", tail2(&text(&r["saveBackupDir"])));
        if copied > 0 {
            line.push_str(&format!("{copied} 個のファイルを新しい版へ写しました。"));
        }
        lines.push(line);
    } else if copied > 0 {
        lines.push(format!("セーブ：{copied} 個のファイルを新しい版へ写しました。"));
    }
    if b("archiveRemoved") {
        lines.push("落としたアーカイブはごみ箱へ送りました。".into());
    }
    if let Some(notes) = r["notes"].as_array() {
        lines.extend(notes.iter().map(|n| format!("・{}", text(n))));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(code: &str, title: &str, fixed: bool) -> Row {
        Row {
            code: code.into(),
            title: title.into(),
            name: format!("{title} [{code}]"),
            fixed,
            ..Default::default()
        }
    }

    #[test]
    fn data_and_view() {
        let d = Data::from_value(&json!({
            "receivedAt": "2026-11-20T08:00:00", "ownedCount": 2, "hasResults": true, "checking": true,
            "rows": [{ "code": "RJ01000001", "title": "架空の作品", "fixed": false, "suggested": "v1.10" },
                     { "code": "RJ01000002", "title": "", "name": "フォルダ名", "fixed": true }],
        }));
        assert!(d.received_at.is_some() && d.checking && !d.done);
        assert_eq!((d.rows.len(), d.todo()), (2, 1));
        assert_eq!(d.rows[1].label(), "フォルダ名");
        assert_eq!(view(&d), View::List);
        assert_eq!(view(&Data::default()), View::Start);
        let mut d2 = Data {
            has_results: true,
            ..Default::default()
        };
        assert_eq!(view(&d2), View::NeedOwned);
        d2.owned_count = 3;
        assert_eq!(view(&d2), View::Nothing);
    }

    #[test]
    fn version_texts() {
        assert_eq!(version_arrow("1.02", "1.10"), "v1.02 → v1.10");
        assert_eq!(version_arrow("", "2026-11-20"), "— → 2026-11-20");
        assert_eq!(fix_label("v1.10"), "版を v1.10 に");
        assert_eq!(fix_label(""), "版を入れる…");
    }

    #[test]
    fn filter_and_fixed_last() {
        let rows = vec![
            row("RJ01000001", "Ａｌｐｈａの作品", true),
            row("RJ01000002", "べつの作品", false),
            row("RJ01000003", "alpha 2", false),
        ];
        assert_eq!(shown_rows(&rows, ""), vec![1, 2, 0]);
        assert_eq!(shown_rows(&rows, " ALPHA "), vec![2, 0]);
        assert_eq!(shown_rows(&rows, "rj01000002"), vec![1]);
        assert!(shown_rows(&rows, "ない言葉").is_empty());
    }

    #[test]
    fn skipped_dirs() {
        assert_eq!(skipped_dirs_text(&[], &[], ""), "");
        let bad: Vec<String> = (0..12).map(|i| format!("X:\\d{i}")).collect();
        let t = skipped_dirs_text(&["Y:\\games".into()], &bad, "（足す言葉）");
        assert!(t.starts_with("見つからないゲームフォルダ 1 か所"));
        assert!(t.contains("確かめてください（足す言葉）。"));
        assert!(t.contains("開けないフォルダ 12 か所") && t.ends_with("ほか 2 か所"));
        assert!(!t.contains("X:\\d10"));
    }

    #[test]
    fn import_plan() {
        let p = json!({
            "sourceName": "new.zip", "sourceIsArchive": true, "newName": "作品 v1.10", "oldName": "作品 v1.02",
            "oldSaves": { "count": 3 }, "oldCanRecycle": true, "sourceCanRecycle": false,
        });
        let l = import_plan_lines(&p, Old::Recycle, true);
        assert_eq!(l[0], "new.zip を古い版の横に展開して、名前を「作品 v1.10」にします。");
        assert!(l[1].contains("3 件を save-backups へ退避"));
        assert!(l[2].contains("ごみ箱へ送ります（ごみ箱から戻せます）"));
        assert_eq!(l[3], "new.zip はごみ箱が使えない場所なので、残します。");
        let l = import_plan_lines(
            &json!({ "sourceName": "dir", "oldName": "古", "oldSaves": { "tooBig": true } }),
            Old::Keep,
            true,
        );
        assert_eq!(l.len(), 3);
        assert!(l[0].contains("横へ移して"));
        assert_eq!(l[1], "古い版のセーブらしいものが多すぎるので、写しません。");
        assert_eq!(l[2], "古い版「古」は残します。");
        let l = import_plan_lines(&json!({ "oldName": "古", "oldCanRecycle": false }), Old::Recycle, false);
        assert_eq!(l[1], "古い版にセーブはありません。");
        assert!(l[2].contains("消すと元に戻せません"));
    }

    #[test]
    fn import_result() {
        let r = json!({
            "newName": "作品 v1.10", "oldRemoved": true, "oldRecycled": true, "savesBackedUp": 1,
            "saveBackupDir": "D:\\data\\save-backups\\作品_20261120", "savesCopied": 2, "archiveRemoved": true,
            "notes": ["メモ"],
        });
        assert_eq!(
            import_result_lines(&r),
            vec![
                "「作品 v1.10」を取り込みました。古い版はごみ箱へ送りました。",
                "セーブ：古い版から退避しました（save-backups\\作品_20261120）。2 個のファイルを新しい版へ写しました。",
                "落としたアーカイブはごみ箱へ送りました。",
                "・メモ",
            ]
        );
        let r = json!({ "newName": "n", "oldMode": "keep", "savesCopied": 1 });
        assert_eq!(
            import_result_lines(&r),
            vec![
                "「n」を取り込みました。古い版は残してあります（いらなくなったら「重なった作品」で片付けられます）。",
                "セーブ：1 個のファイルを新しい版へ写しました。",
            ]
        );
    }
}
