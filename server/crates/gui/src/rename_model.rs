// 「フォルダ名」の画面の中身（描かない計算。web/pages/rename.js と web/lib/format.js の同じ所）。テストはこのファイルの下

use crate::api::encode;
use crate::library_model::{date, fold, text};
use chrono::NaiveDateTime;
use serde_json::Value;
use std::collections::BTreeSet;

/// 番号の選び肢（GET /api/rename の choices）
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub code: String,
    pub label: String,
}

/// 自分で調べるための手がかり（フォルダ名・ゲームの中の作品名・exe の名前）
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Word {
    pub kind: String,
    pub text: String,
    /// 検索に使う言葉
    pub term: String,
}

/// GET /api/rename の 1 行：名前を変えるフォルダ・ファイル
#[derive(Clone, Debug, Default)]
pub struct Row {
    /// サーバーの一覧の番号（/api/rename/{id}/code に使う）
    pub id: i64,
    pub old_name: String,
    pub path: String,
    pub code: String,
    pub code_label: String,
    pub choices: Vec<Choice>,
    pub new_name: String,
    pub clue_text: String,
    pub how: String,
    /// ok・nocode・multi・notitle・exists・dupcode・pending・skip
    pub state: String,
    pub state_text: String,
    /// 最初からチェックを付ける（手がかりが確か）
    pub auto: bool,
    pub can_edit_code: bool,
    pub words: Vec<Word>,
}

impl Row {
    pub fn from_value(v: &Value) -> Row {
        let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        Row {
            id: v["id"].as_i64().unwrap_or(-1),
            old_name: text(&v["oldName"]),
            path: text(&v["path"]),
            code: text(&v["code"]),
            code_label: text(&v["codeLabel"]),
            // 同じ作品が 2 つの検索の言葉で見つかると、同じ番号が 2 回来るので 1 つにする
            choices: list("choices").iter().fold(Vec::new(), |mut acc: Vec<Choice>, c| {
                let code = text(&c["code"]);
                if !acc.iter().any(|x| x.code.eq_ignore_ascii_case(&code)) {
                    acc.push(Choice {
                        code,
                        label: text(&c["label"]),
                    });
                }
                acc
            }),
            new_name: text(&v["newName"]),
            clue_text: text(&v["clueText"]),
            how: text(&v["how"]),
            state: text(&v["state"]),
            state_text: text(&v["stateText"]),
            auto: v["auto"].as_bool().unwrap_or(false),
            can_edit_code: v["canEditCode"].as_bool().unwrap_or(false),
            words: list("words")
                .iter()
                .map(|w| Word {
                    kind: text(&w["kind"]),
                    text: text(&w["text"]),
                    term: text(&w["term"]),
                })
                .collect(),
        }
    }

    pub fn is_ok(&self) -> bool {
        self.state == "ok"
    }

    /// 番号を選び肢から選べるか（候補が 2 つ以上か、番号が決まっていなくて候補があるとき）
    pub fn can_pick(&self) -> bool {
        self.can_edit_code && (self.choices.len() > 1 || (self.code.is_empty() && !self.choices.is_empty()))
    }

    /// 番号の欄に出す文字
    pub fn code_text(&self) -> String {
        if !self.code_label.is_empty() {
            return self.code_label.clone();
        }
        self.choices.first().map(|c| c.label.clone()).unwrap_or_else(|| "—".into())
    }

    /// 番号を入れる欄に最初に入れておく文字（自分で入れた作品名は入れない）
    pub fn code_input(&self) -> &str {
        if self.code.to_ascii_lowercase().starts_with("manual:") {
            ""
        } else {
            &self.code
        }
    }
}

/// 名前を変えた記録
#[derive(Clone, Debug, Default)]
pub struct Log {
    pub name: String,
    pub path: String,
    pub at: Option<NaiveDateTime>,
    /// 戻せるもの
    pub count: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Data {
    /// 対象を集めたか（起動してからまだなら false）
    pub collected: bool,
    /// 一覧の世代（古い一覧のまま操作されないよう送り返す）
    pub generation: String,
    pub rows: Vec<Row>,
    pub logs: Vec<Log>,
}

impl Data {
    pub fn from_value(v: &Value) -> Data {
        let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        Data {
            collected: v["collected"].as_bool().unwrap_or(false),
            generation: text(&v["gen"]),
            rows: list("rows").iter().map(Row::from_value).collect(),
            logs: list("logs")
                .iter()
                .map(|l| Log {
                    name: text(&l["name"]),
                    path: text(&l["path"]),
                    at: date(&l["at"]),
                    count: l["count"].as_i64().unwrap_or(0),
                })
                .collect(),
        }
    }

    pub fn ok_count(&self) -> usize {
        self.rows.iter().filter(|r| r.is_ok()).count()
    }

    pub fn row(&self, id: i64) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }
}

/// 並べる順：変えられる → RJ番号が決まっていない → ほか。同じなら今の名前の順（rows の位置を返す）
pub fn sorted(rows: &[Row]) -> Vec<usize> {
    let order = |s: &str| match s {
        "ok" => 0,
        "nocode" => 1,
        _ => 2,
    };
    let mut ix: Vec<usize> = (0..rows.len()).collect();
    ix.sort_by_cached_key(|&i| (order(&rows[i].state), fold(&rows[i].old_name)));
    ix
}

/// 名前を変える行のチェック。reset なら手がかりが確かな行だけ、そうでなければ前のチェックのうち、まだ変えられる行
pub fn choose(rows: &[Row], prev: &BTreeSet<i64>, reset: bool) -> BTreeSet<i64> {
    rows.iter()
        .filter(|r| r.is_ok() && if reset { r.auto } else { prev.contains(&r.id) })
        .map(|r| r.id)
        .collect()
}

/// 表に出す行：最初の limit 行。入力を開いている行は、残りの中にあっても出す。（出す行, 残りの数）
pub fn shown(order: &[usize], rows: &[Row], limit: usize, editing: Option<i64>) -> (Vec<usize>, usize) {
    let mut out: Vec<usize> = order.iter().copied().take(limit).collect();
    let mut rest = order.len().saturating_sub(out.len());
    if let Some(id) = editing
        && !out.iter().any(|&i| rows[i].id == id)
        && let Some(&i) = order.iter().find(|&&i| rows[i].id == id)
    {
        out.push(i);
        rest -= 1;
    }
    (out, rest)
}

/// 言葉を DLsite と Google で検索する URL（web の searchUrls）
pub fn search_urls(term: &str) -> Option<(String, String)> {
    let t = term.trim();
    if t.is_empty() {
        return None;
    }
    let q = encode(t);
    Some((
        format!("https://www.dlsite.com/maniax/fsr/=/language/jp/keyword/{}/", q.replace("%20", "+")),
        format!("https://www.google.com/search?q={q}"),
    ))
}

/// 名前を変えた結果の文（POST /api/rename/apply の答え）。（文, うまくいかなかったものがあるか）
pub fn apply_lines(r: &Value) -> (String, bool) {
    let log = text(&r["log"]);
    let log_name = log.rsplit(['\\', '/']).next().unwrap_or("");
    let mut lines = vec![format!(
        "{} 件の名前を変えました。{}",
        r["done"].as_i64().unwrap_or(0),
        if log.is_empty() {
            String::new()
        } else {
            format!("（記録：{log_name}。下の「戻す」で戻せます）")
        }
    )];
    let failed = r["failed"].as_array().cloned().unwrap_or_default();
    for f in failed.iter().take(10) {
        lines.push(format!("・{} → {}", text(&f["oldName"]), text(&f["reason"])));
    }
    if failed.len() > 10 {
        lines.push(format!("…ほか {} 件", failed.len() - 10));
    }
    (lines.join("\n"), !failed.is_empty())
}

/// 元の名前に戻した結果の文（POST /api/rename/undo の答え）。（文, 戻せなかったものがあるか）
pub fn undo_lines(r: &Value) -> (String, bool) {
    let mut lines = vec![format!("{} 件を元の名前に戻しました。", r["done"].as_i64().unwrap_or(0))];
    let skipped = r["skipped"].as_array().cloned().unwrap_or_default();
    for x in skipped.iter().take(10) {
        lines.push(format!("・{} → {}", text(&x["name"]), text(&x["reason"])));
    }
    (lines.join("\n"), !skipped.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{Data, apply_lines, choose, search_urls, shown, sorted, undo_lines};
    use serde_json::json;
    use std::collections::BTreeSet;

    fn data() -> Data {
        Data::from_value(&json!({
            "collected": true, "gen": "ab12",
            "rows": [
                { "id": 0, "oldName": "Zeta", "state": "pending", "code": "RJ01000003", "choices": [] },
                { "id": 1, "oldName": "beta", "state": "ok", "auto": true, "code": "RJ01000001", "codeLabel": "RJ01000001 架空の作品", "choices": [{ "code": "RJ01000001", "label": "RJ01000001 架空の作品" }] },
                { "id": 2, "oldName": "Alpha", "state": "ok", "auto": false, "canEditCode": true, "code": "RJ01000002",
                  "choices": [{ "code": "RJ01000002", "label": "a" }, { "code": "RJ01000009", "label": "b" }, { "code": "rj01000009", "label": "b" }] },
                { "id": 3, "oldName": "Gamma", "state": "nocode", "canEditCode": true, "code": "",
                  "choices": [{ "code": "RJ01000004", "label": "c" }],
                  "words": [{ "kind": "フォルダ名", "text": "Gamma", "term": "gamma" }] },
                { "id": 4, "oldName": "Manual", "state": "ok", "canEditCode": true, "code": "Manual:Steam 1|名前", "choices": [] }
            ],
            "logs": [{ "name": "rename-1.json", "path": "x/rename-1.json", "at": "2026-12-01T10:20:30", "count": 2 }]
        }))
    }

    #[test]
    fn reads_and_sorts() {
        let d = data();
        assert_eq!(d.generation, "ab12");
        assert_eq!(d.ok_count(), 3);
        assert_eq!(d.logs[0].count, 2);
        assert!(d.logs[0].at.is_some());
        // 変えられる（名前の順）→ 番号が決まっていない → ほか
        let names: Vec<&str> = sorted(&d.rows).into_iter().map(|i| d.rows[i].old_name.as_str()).collect();
        assert_eq!(names, ["Alpha", "beta", "Manual", "Gamma", "Zeta"]);
        assert!(!d.rows[1].can_pick());
        assert!(d.rows[2].can_pick());
        // 同じ番号は 1 つにする
        assert_eq!(d.rows[2].choices.len(), 2);
        assert!(d.rows[3].can_pick());
        assert_eq!(d.rows[3].code_text(), "c");
        assert_eq!(d.rows[0].code_text(), "—");
        assert_eq!(d.rows[4].code_input(), "");
        assert_eq!(d.rows[3].words[0].term, "gamma");
    }

    #[test]
    fn chooses_rows() {
        let d = data();
        assert_eq!(choose(&d.rows, &BTreeSet::new(), true), BTreeSet::from([1]));
        // 前のチェックのうち、まだ変えられる行だけ残す
        assert_eq!(choose(&d.rows, &BTreeSet::from([0, 2, 4, 7]), false), BTreeSet::from([2, 4]));
    }

    #[test]
    fn shows_editing_row_beyond_limit() {
        let d = data();
        let order = sorted(&d.rows);
        assert_eq!(shown(&order, &d.rows, 2, None), (vec![order[0], order[1]], 3));
        // 入力を開いている行（Zeta、いちばん下）は残りの中でも出す
        let (rows, rest) = shown(&order, &d.rows, 2, Some(0));
        assert_eq!(rows.len(), 3);
        assert_eq!(d.rows[rows[2]].old_name, "Zeta");
        assert_eq!(rest, 2);
        assert_eq!(shown(&order, &d.rows, 2, Some(1)).1, 3);
    }

    #[test]
    fn makes_search_urls() {
        let (dl, g) = search_urls(" 架空 ゲーム ").unwrap();
        assert_eq!(
            dl,
            "https://www.dlsite.com/maniax/fsr/=/language/jp/keyword/%E6%9E%B6%E7%A9%BA+%E3%82%B2%E3%83%BC%E3%83%A0/"
        );
        assert_eq!(
            g,
            "https://www.google.com/search?q=%E6%9E%B6%E7%A9%BA%20%E3%82%B2%E3%83%BC%E3%83%A0"
        );
        assert!(search_urls("  ").is_none());
    }

    #[test]
    fn result_lines() {
        let (t, warn) = apply_lines(&json!({ "done": 2, "log": "C:\\d\\rename-logs\\rename-1.json", "failed": [] }));
        assert_eq!(t, "2 件の名前を変えました。（記録：rename-1.json。下の「戻す」で戻せます）");
        assert!(!warn);
        let failed: Vec<_> = (0..12).map(|i| json!({ "oldName": format!("f{i}"), "reason": "使用中" })).collect();
        let (t, warn) = apply_lines(&json!({ "done": 0, "log": "", "failed": failed }));
        assert!(warn);
        assert!(t.starts_with("0 件の名前を変えました。\n・f0 → 使用中"));
        assert!(t.ends_with("…ほか 2 件"));
        let (t, warn) = undo_lines(&json!({ "done": 1, "skipped": [{ "name": "a", "reason": "ない" }] }));
        assert_eq!(t, "1 件を元の名前に戻しました。\n・a → ない");
        assert!(warn);
    }
}
