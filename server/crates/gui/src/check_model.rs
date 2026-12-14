// 「照らし合わせ」の画面の中身（描かない計算。web/lib/format.js の照らし合わせの所と同じ）。テストはこのファイルの下

#[cfg(test)]
use crate::library_model::{date, text};
use crate::library_model::{date_of, fold};
use chrono::NaiveDateTime;
use owned_app::check::{CheckRowView, CheckView};
#[cfg(test)]
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// 行の AS の欄（AS の結果があるとき）
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AsCell {
    pub found: bool,
    /// 見つからなかったときの種類（「見つからない」など）
    pub kind: String,
    pub version: String,
    pub url: String,
}

/// GET /api/check の 1 行：気になるリストの 1 作品
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub code: String,
    pub title: String,
    pub url: String,
    /// owned・maybe・notowned
    pub status: String,
    pub score: f64,
    pub how: String,
    /// 手元の候補と合っていると確かめた
    pub confirmed: bool,
    pub match_name: String,
    pub match_path: String,
    pub near: String,
    pub near_path: String,
    pub as_cell: Option<AsCell>,
    /// 最初から「消す」にチェックを付ける（持っている）
    pub default_delete: bool,
}

impl Row {
    pub fn from_view(v: &CheckRowView) -> Row {
        Row {
            code: v.code.clone(),
            title: v.title.clone(),
            url: v.url.clone(),
            status: v.status.clone(),
            score: v.score,
            how: v.how.clone(),
            confirmed: v.confirmed,
            match_name: v.match_name.clone(),
            match_path: v.match_path.clone(),
            near: v.near.clone(),
            near_path: v.near_path.clone(),
            as_cell: v.as_cell.as_ref().map(|a| AsCell {
                found: a.found,
                kind: a.kind.clone(),
                version: a.version.clone(),
                url: a.url.clone(),
            }),
            default_delete: v.default_delete,
        }
    }

    #[cfg(test)]
    pub fn from_value(v: &Value) -> Row {
        let a = &v["as"];
        Row {
            code: text(&v["code"]),
            title: text(&v["title"]),
            url: text(&v["url"]),
            status: text(&v["status"]),
            score: v["score"].as_f64().unwrap_or(0.),
            how: text(&v["how"]),
            confirmed: v["confirmed"].as_bool().unwrap_or(false),
            match_name: text(&v["match"]),
            match_path: text(&v["matchPath"]),
            near: text(&v["near"]),
            near_path: text(&v["nearPath"]),
            as_cell: a.is_object().then(|| AsCell {
                found: a["found"].as_bool().unwrap_or(false),
                kind: text(&a["kind"]),
                version: text(&a["version"]),
                url: text(&a["url"]),
            }),
            default_delete: v["defaultDelete"].as_bool().unwrap_or(false),
        }
    }

    /// 手元の候補の場所（合っている候補か、いちばん近い候補）。なければ空
    pub fn path(&self) -> &str {
        if self.match_path.is_empty() {
            &self.near_path
        } else {
            &self.match_path
        }
    }

    /// 手元の候補があるか（「似かた」を出すか）
    pub fn has_cand(&self) -> bool {
        !self.match_name.is_empty() || !self.near.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    /// 照らし合わせたか（起動してからまだなら false）
    pub ran: bool,
    pub ran_at: Option<NaiveDateTime>,
    pub wish_count: i64,
    pub cand_count: i64,
    pub rows: Vec<Row>,
    pub bookmark_folder: String,
    pub game_dir_count: i64,
    pub threshold: f64,
    pub can_delete: bool,
    pub delete_note: String,
    pub extension_version: String,
}

impl Data {
    pub fn from_view(v: &CheckView) -> Data {
        Data {
            ran: v.ran,
            ran_at: date_of(&v.ran_at),
            wish_count: v.wish_count as i64,
            cand_count: v.cand_count as i64,
            rows: v.rows.iter().map(Row::from_view).collect(),
            bookmark_folder: v.bookmark_folder.clone(),
            game_dir_count: v.game_dir_count as i64,
            threshold: v.threshold,
            can_delete: v.can_delete,
            delete_note: v.delete_note.clone(),
            extension_version: v.extension_version.clone().unwrap_or_default(),
        }
    }

    #[cfg(test)]
    pub fn from_value(v: &Value) -> Data {
        Data {
            ran: v["ran"].as_bool().unwrap_or(false),
            ran_at: date(&v["ranAt"]),
            wish_count: v["wishCount"].as_i64().unwrap_or(0),
            cand_count: v["candCount"].as_i64().unwrap_or(0),
            rows: v["rows"]
                .as_array()
                .map(|a| a.iter().map(Row::from_value).collect())
                .unwrap_or_default(),
            bookmark_folder: text(&v["bookmarkFolder"]),
            game_dir_count: v["gameDirCount"].as_i64().unwrap_or(0),
            threshold: v["threshold"].as_f64().unwrap_or(0.),
            can_delete: v["canDelete"].as_bool().unwrap_or(false),
            delete_note: text(&v["deleteNote"]),
            extension_version: text(&v["extensionVersion"]),
        }
    }

    /// AS の欄を出すか（どれかの行に AS の結果がある）
    pub fn has_as(&self) -> bool {
        self.rows.iter().any(|r| r.as_cell.is_some())
    }
}

/// 判定の並び（チップ・並べ替え）
pub const STATUSES: [&str; 3] = ["owned", "maybe", "notowned"];

pub fn status_label(status: &str) -> &str {
    match status {
        "owned" => "持っている",
        "maybe" => "たぶん持っている",
        "notowned" => "持っていない",
        other => other,
    }
}

/// 似かたの一言
pub fn score_word(score: f64, threshold: f64) -> &'static str {
    if score <= 0. {
        ""
    } else if score >= 0.999 {
        "一致"
    } else if score >= 0.85 {
        "高い"
    } else if score >= threshold {
        "中"
    } else {
        "低い"
    }
}

/// 判定ごとの数（STATUSES の順）
pub fn summary(rows: &[Row]) -> [usize; 3] {
    let mut n = [0; 3];
    for r in rows {
        if let Some(i) = STATUSES.iter().position(|s| *s == r.status) {
            n[i] += 1;
        }
    }
    n
}

/// 出す行（rows の番号）：判定（only）と言葉で絞り込み、判定の順・似かたの高い順に並べる
pub fn shown_rows(rows: &[Row], filter: &str, only: Option<&str>) -> Vec<usize> {
    let q = fold(filter.trim());
    let order = |s: &str| STATUSES.iter().position(|x| *x == s).unwrap_or(STATUSES.len());
    let mut out: Vec<usize> = (0..rows.len())
        .filter(|&i| only.is_none_or(|o| rows[i].status == o))
        .filter(|&i| q.is_empty() || [&rows[i].title, &rows[i].code].iter().any(|v| fold(v).contains(&q)))
        .collect();
    // 安定な並べ替え（同じなら元の順）
    out.sort_by(|&a, &b| {
        order(&rows[a].status)
            .cmp(&order(&rows[b].status))
            .then(rows[b].score.partial_cmp(&rows[a].score).unwrap_or(std::cmp::Ordering::Equal))
    });
    out
}

/// 照らし合わせ直したあとの「消す」のチェック。前の結果（prev）と判定が変わらない作品は前のチェックを残し、
/// ほかは最初の値（持っているなら付ける）。持っていない作品には付けない
pub fn keep_checks(rows: &[Row], prev: Option<&[Row]>, prev_del: &HashSet<String>) -> HashSet<String> {
    let before: Option<HashMap<&str, &str>> = prev.map(|p| p.iter().map(|r| (r.code.as_str(), r.status.as_str())).collect());
    rows.iter()
        .filter(|r| r.status != "notowned")
        .filter(|r| match &before {
            Some(b) if b.get(r.code.as_str()) == Some(&r.status.as_str()) => prev_del.contains(&r.code),
            _ => r.default_delete,
        })
        .map(|r| r.code.clone())
        .collect()
}

/// AS の欄の一言
pub fn as_text(a: &AsCell) -> String {
    if a.found {
        if a.version.is_empty() {
            "見つかった".into()
        } else {
            format!("見つかった {}", a.version)
        }
    } else {
        a.kind.clone()
    }
}

/// 「持っていない作品を AS で検索」でクリップボードに入れる文（1 行に「RJ番号<TAB>作品名」。作品名がなければ番号だけ）
pub fn not_owned_clip(rows: &[&Row]) -> String {
    rows.iter()
        .map(|r| {
            if r.title.is_empty() || r.title == "(タイトル不明)" {
                r.code.clone()
            } else {
                let t: String = r
                    .title
                    .split(['\t', '\r', '\n'])
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("{}\t{t}", r.code)
            }
        })
        .collect::<Vec<_>>()
        .join("\r\n")
}

/// 拡張機能の版として読めるか（1〜4 個の数を . でつないだもの）
fn is_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() <= 4 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// 持っていない作品を AS で順番に検索するページ。後ろの &gpt-ext=<版> は、拡張機能が自分の版と比べて古ければ知らせるためのもの
pub fn as_search_url(codes: &[&str], extension_version: &str) -> String {
    let ext = if is_version(extension_version) {
        format!("&gpt-ext={extension_version}")
    } else {
        String::new()
    };
    format!("https://www.anime-sharing.com/search/#apf-auto={}{ext}", codes.join(","))
}

/// 消す前の確かめの文
pub fn delete_lines(folder: &str, maybe: usize, hidden: usize) -> Vec<String> {
    let mut out = vec![if folder.is_empty() {
        "対象：ブックマーク全体".to_string()
    } else {
        format!("対象：フォルダ「{folder}」の中だけ")
    }];
    if maybe > 0 {
        out.push(format!(
            "うち「たぶん持っている」が {maybe} 作品。この手元の候補で合っていると覚えます。"
        ));
    }
    if hidden > 0 {
        out.push(format!("うち、表示の絞り込みで今は表に出ていないものが {hidden} 作品"));
    }
    out.push("消す前にバックアップを取ります（「バックアップから戻す」で戻せます）。".into());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(code: &str, status: &str, score: f64) -> Row {
        Row {
            code: code.into(),
            title: format!("架空の作品 {code}"),
            status: status.into(),
            score,
            default_delete: status == "owned",
            ..Row::default()
        }
    }

    #[test]
    fn reads_rows() {
        let d = Data::from_value(&json!({
            "ran": true, "ranAt": "2026-12-01T10:20:30", "wishCount": 3, "candCount": 9, "threshold": 0.6,
            "rows": [
                { "code": "RJ01000001", "title": "架空の作品", "status": "maybe", "score": 0.7, "how": "名前",
                  "match": "", "matchPath": "", "near": "架空", "nearPath": "X:\\g\\架空", "as": null, "defaultDelete": false },
                { "code": "RJ01000002", "title": "", "status": "notowned", "score": 0,
                  "as": { "found": true, "kind": "", "version": "v1.1", "url": "https://example.invalid/t" } },
            ],
        }));
        assert!(d.ran && d.ran_at.is_some());
        assert_eq!(d.rows[0].path(), "X:\\g\\架空");
        assert!(d.rows[0].has_cand() && d.rows[0].as_cell.is_none());
        assert!(!d.rows[1].has_cand());
        assert!(d.has_as());
        assert_eq!(as_text(d.rows[1].as_cell.as_ref().unwrap()), "見つかった v1.1");
    }

    /// 型から読んだものと、同じ中身を JSON（GET /api/check の形）にして読んだものが同じ
    #[test]
    fn from_view_same_as_json() {
        let row = CheckRowView {
            code: "RJ01000001".into(),
            title: "架空の作品".into(),
            url: "https://example.invalid/w".into(),
            status: "maybe".into(),
            score: 0.75,
            how: "名前".into(),
            confirmed: false,
            match_name: String::new(),
            match_path: String::new(),
            near: "架空".into(),
            near_path: "X:\\g\\架空".into(),
            as_cell: Some(owned_app::updates::AsCellView {
                found: true,
                kind: String::new(),
                version: "v1.1".into(),
                url: String::new(),
            }),
            default_delete: false,
        };
        let v = CheckView {
            ran: true,
            ran_at: Some("2026-12-01T10:20:30".into()),
            wish_count: 3,
            cand_count: 9,
            missing_dirs: vec![],
            unreadable_dirs: vec![],
            rows: vec![
                row.clone(),
                CheckRowView {
                    status: "owned".into(),
                    score: 1.0,
                    as_cell: None,
                    default_delete: true,
                    ..row
                },
            ],
            bookmark_folder: "気になる".into(),
            game_dir_count: 2,
            threshold: 0.6,
            can_delete: true,
            delete_note: String::new(),
            extension_version: Some("3.1.0".into()),
        };
        let (a, b) = (Data::from_view(&v), Data::from_value(&serde_json::to_value(&v).unwrap()));
        assert_eq!(a, b);
        assert_eq!(a.rows[1].score, 1.0);
    }

    #[test]
    fn words() {
        assert_eq!(score_word(0., 0.6), "");
        assert_eq!(score_word(1., 0.6), "一致");
        assert_eq!(score_word(0.9, 0.6), "高い");
        assert_eq!(score_word(0.7, 0.6), "中");
        assert_eq!(score_word(0.5, 0.6), "低い");
        assert_eq!(status_label("maybe"), "たぶん持っている");
    }

    #[test]
    fn sorts_and_filters() {
        let rows = vec![
            row("RJ01000001", "notowned", 0.),
            row("RJ01000002", "owned", 0.9),
            row("RJ01000003", "maybe", 0.7),
            row("RJ01000004", "owned", 1.),
        ];
        assert_eq!(shown_rows(&rows, "", None), vec![3, 1, 2, 0]);
        assert_eq!(shown_rows(&rows, "", Some("owned")), vec![3, 1]);
        assert_eq!(shown_rows(&rows, "ｒｊ01000003", None), vec![2]);
        assert_eq!(summary(&rows), [2, 1, 1]);
    }

    #[test]
    fn keeps_checks_when_status_stays() {
        let prev = vec![row("RJ01000001", "owned", 1.), row("RJ01000002", "maybe", 0.7)];
        let del: HashSet<String> = HashSet::new();
        // 前は持っている作品のチェックを外していた → 残す。たぶん → 持っている に変わった作品は最初の値（付ける）
        let now = vec![
            row("RJ01000001", "owned", 1.),
            row("RJ01000002", "owned", 1.),
            row("RJ01000003", "notowned", 0.),
        ];
        let got = keep_checks(&now, Some(&prev), &del);
        assert_eq!(got, HashSet::from(["RJ01000002".to_string()]));
        // 前の結果がなければ、持っている作品に付ける
        let got = keep_checks(&now, None, &del);
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn as_search() {
        let mut a = row("RJ01000001", "notowned", 0.);
        a.title = "架空\tの作品".into();
        let mut b = row("RJ01000002", "notowned", 0.);
        b.title = "(タイトル不明)".into();
        assert_eq!(not_owned_clip(&[&a, &b]), "RJ01000001\t架空 の作品\r\nRJ01000002");
        assert_eq!(
            as_search_url(&["RJ01000001", "RJ01000002"], "1.4.2"),
            "https://www.anime-sharing.com/search/#apf-auto=RJ01000001,RJ01000002&gpt-ext=1.4.2"
        );
        assert_eq!(
            as_search_url(&["RJ01000001"], "x"),
            "https://www.anime-sharing.com/search/#apf-auto=RJ01000001"
        );
    }

    #[test]
    fn delete_text() {
        let l = delete_lines("気になる", 2, 1);
        assert_eq!(l[0], "対象：フォルダ「気になる」の中だけ");
        assert_eq!(l.len(), 4);
        assert_eq!(delete_lines("", 0, 0), vec!["対象：ブックマーク全体".to_string(), l[3].clone()]);
    }
}
