// 「重なった作品」の画面の、読み取り・選び方・表示の形を作る関数（画面に頼らない。テストする）。
// web/pages/dedupe.js と web/lib/format.js の、この画面で使うものと同じ中身

use crate::library_model::{date, size_text, text};
use chrono::{Datelike, NaiveDateTime};
use owned_app::tools::{DedupeItemView, DedupeView};
use serde_json::Value;
use std::collections::BTreeSet;

/// 消すものの中の、セーブの数え
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saves {
    pub count: i64,
    pub latest: Option<NaiveDateTime>,
    /// 多すぎて消さないもの
    pub too_big: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// 「組-何番目」（POST /api/dedupe/delete の deletes に渡す）
    pub id: String,
    pub name: String,
    pub path: String,
    pub version: String,
    /// 大きさ（分からなければ -1）
    pub size: i64,
    pub can_recycle: bool,
    /// はじめから消すほうに選んであるか
    pub delete: bool,
    pub saves: Option<Saves>,
    /// 「番号が一致」「作品名が一致」
    pub how: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub key: String,
    pub items: Vec<Item>,
}

/// GET /api/dedupe の中身
#[derive(Debug, Default, PartialEq)]
pub struct Data {
    pub collected: bool,
    pub generation: String,
    pub groups: Vec<Group>,
}

impl Item {
    pub fn from_view(v: &DedupeItemView) -> Item {
        Item {
            id: v.id.clone(),
            name: v.name.clone(),
            path: v.path.clone(),
            version: v.version.clone(),
            size: v.size,
            can_recycle: v.can_recycle,
            delete: v.delete,
            saves: v.saves.as_ref().map(|s| Saves {
                count: s.count as i64,
                // 日時のわからないものは 0001 年で来る
                latest: date(&Value::String(s.latest.clone())).filter(|d| d.year() > 1900),
                too_big: s.too_big,
            }),
            how: v.how.to_string(),
        }
    }

    #[cfg(test)]
    pub fn from_value(v: &Value) -> Item {
        let s = &v["saves"];
        Item {
            id: text(&v["id"]),
            name: text(&v["name"]),
            path: text(&v["path"]),
            version: text(&v["version"]),
            size: v["size"].as_i64().unwrap_or(-1),
            can_recycle: v["canRecycle"].as_bool().unwrap_or(false),
            delete: v["delete"].as_bool().unwrap_or(false),
            saves: s.is_object().then(|| Saves {
                count: s["count"].as_i64().unwrap_or(0),
                // 日時のわからないものは 0001 年で来る
                latest: date(&s["latest"]).filter(|d| d.year() > 1900),
                too_big: s["tooBig"].as_bool().unwrap_or(false),
            }),
            how: text(&v["how"]),
        }
    }
}

impl Group {
    /// 組の見出し：先頭のものの名前（なければ組の鍵）
    pub fn title(&self) -> String {
        self.items
            .first()
            .map(|it| it.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| self.key.clone())
    }
}

impl Data {
    pub fn from_view(v: &DedupeView) -> Data {
        Data {
            collected: v.collected,
            generation: v.generation.clone(),
            groups: v
                .groups
                .iter()
                .map(|g| Group {
                    key: g.key.clone(),
                    items: g.items.iter().map(Item::from_view).collect(),
                })
                .collect(),
        }
    }

    #[cfg(test)]
    pub fn from_value(v: &Value) -> Data {
        let groups = v["groups"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|g| Group {
                        key: text(&g["key"]),
                        items: g["items"]
                            .as_array()
                            .map(|x| x.iter().map(Item::from_value).collect())
                            .unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Data {
            collected: v["collected"].as_bool().unwrap_or(false),
            generation: text(&v["gen"]),
            groups,
        }
    }

    /// はじめから消すほうに選んであるもの
    pub fn initial_marked(&self) -> BTreeSet<String> {
        self.groups
            .iter()
            .flat_map(|g| g.items.iter())
            .filter(|it| it.delete)
            .map(|it| it.id.clone())
            .collect()
    }

    /// 消す対象：画面に出している組（最初の limit 組）のうち、チェックしたもの。
    /// 出していない組の、はじめから付いているチェックで消さないように
    pub fn selected(&self, limit: usize, marked: &BTreeSet<String>) -> Vec<&Item> {
        self.groups
            .iter()
            .take(limit)
            .flat_map(|g| g.items.iter())
            .filter(|it| marked.contains(&it.id))
            .collect()
    }
}

/// チェックを付けてよいか（組の中で 1 つは残す）
pub fn can_mark(g: &Group, marked: &BTreeSet<String>, id: &str) -> bool {
    marked.contains(id) || g.items.iter().any(|it| it.id != id && !marked.contains(&it.id))
}

/// 空く容量（大きさのわからないものは 0 と数える）
pub fn freed(items: &[&Item]) -> i64 {
    items.iter().map(|it| it.size.max(0)).sum()
}

/// 「セーブ」の欄：「3 件・11/30」（今年でなければ「2025/2/1」）。多すぎるものは消さないことを書く。なければ空
pub fn save_cell(s: Option<&Saves>, now: NaiveDateTime) -> String {
    let Some(s) = s else { return String::new() };
    if s.too_big {
        return "多すぎます（消しません）".into();
    }
    match s.latest {
        None => format!("{} 件", s.count),
        Some(d) if d.year() == now.year() => format!("{} 件・{}", s.count, d.format("%-m/%-d")),
        Some(d) => format!("{} 件・{}", s.count, d.format("%Y/%-m/%-d")),
    }
}

/// 消すときに確かめる文（見出し, 行, セーブのあるものがあるか）
pub fn delete_ask(sel: &[&Item]) -> (String, Vec<String>, bool) {
    let hard = sel.iter().filter(|it| !it.can_recycle).count();
    let with_saves = sel.iter().filter(|it| it.saves.as_ref().is_some_and(|s| !s.too_big)).count();
    let too_big = sel.iter().filter(|it| it.saves.as_ref().is_some_and(|s| s.too_big)).count();
    let mut lines = vec![format!(
        "ごみ箱へ送るもの {} 件。ゲームを起動中のものは消せません。閉じてから進めてください。",
        sel.len() - hard
    )];
    if with_saves > 0 {
        lines.push(format!(
            "セーブのあるもの {with_saves} 件：消す前に、セーブを save-backups へ退避します。「写してから消す」では、残すほうにセーブがなければ、一番新しいセーブを残すほうへ写します。"
        ));
    }
    if too_big > 0 {
        lines.push(format!(
            "セーブが多すぎるもの {too_big} 件は消しません（中を確かめてから、手で消してください）。"
        ));
    }
    lines.push("消した記録を残します（ごみ箱へ送ったものは、ごみ箱から戻せます）。".into());
    let title = format!("{} 件を消します（空く容量 {}）", sel.len(), size_text(freed(sel)));
    (title, lines, with_saves > 0)
}

/// ごみ箱が使えないものの並び（10 件まで。残りは「…ほか N 件」）
pub fn hard_lines(sel: &[&Item]) -> Vec<String> {
    let hard: Vec<&&Item> = sel.iter().filter(|it| !it.can_recycle).collect();
    let mut lines: Vec<String> = hard.iter().take(10).map(|it| format!("・{}", it.path)).collect();
    if hard.len() > 10 {
        lines.push(format!("…ほか {} 件", hard.len() - 10));
    }
    lines
}

/// 消したあとの知らせ（文, 気をつけることがあるか）
pub fn result_text(r: &Value) -> (String, bool) {
    let log = text(&r["log"]);
    let mut first = format!(
        "{} 件を消しました（空いた容量 {}）。",
        r["done"].as_i64().unwrap_or(0),
        size_text(r["freed"].as_i64().unwrap_or(0))
    );
    if !log.is_empty() {
        first.push_str(&format!("記録：{}", log.rsplit(['\\', '/']).next().unwrap_or(&log)));
    }
    let mut lines = vec![first];
    let failed = r["failed"].as_array().cloned().unwrap_or_default();
    for f in failed.iter().take(10) {
        lines.push(format!("・{} → {}", text(&f["name"]), text(&f["reason"])));
    }
    let backed = r["savesBackedUp"].as_i64().unwrap_or(0);
    if backed > 0 {
        let dir = text(&r["saveBackupDir"]);
        let parts: Vec<&str> = dir.split(['\\', '/']).collect();
        let tail = parts[parts.len().saturating_sub(2)..].join("\\");
        let mut line = format!("セーブ：{backed} 件のフォルダから退避しました（{tail}）。");
        let copied = r["savesCopied"].as_i64().unwrap_or(0);
        if copied > 0 {
            line.push_str(&format!("{copied} 個のファイルを残すほうへ写しました。"));
        }
        lines.push(line);
    }
    let notes = r["saveNotes"].as_array().cloned().unwrap_or_default();
    for n in &notes {
        lines.push(format!("・{}", text(n)));
    }
    (lines.join("\n"), !failed.is_empty() || !notes.is_empty())
}

/// パスを（上のフォルダ, 名前）に分ける
pub fn split_path(path: &str) -> (String, String) {
    let p = path.trim_end_matches(['\\', '/']);
    match p.rfind(['\\', '/']) {
        Some(i) => (p[..i].to_string(), p[i + 1..].to_string()),
        None => (String::new(), p.to_string()),
    }
}

/// 画面の道順の ?code=… を読む（%xx をもどす。壊れていれば空）
pub fn route_code(route: &str) -> String {
    let Some(q) = route.split_once('?').map(|x| x.1) else {
        return String::new();
    };
    for part in q.split('&') {
        if let Some(v) = part.strip_prefix("code=") {
            return percent_decode(v).unwrap_or_default();
        }
    }
    String::new()
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::{Data, can_mark, delete_ask, freed, hard_lines, result_text, route_code, save_cell, split_path};
    use chrono::NaiveDateTime;
    use serde_json::json;
    use std::collections::BTreeSet;

    fn now() -> NaiveDateTime {
        NaiveDateTime::parse_from_str("2026-12-01T10:00:00", "%Y-%m-%dT%H:%M:%S").unwrap()
    }

    fn sample() -> Data {
        Data::from_value(&json!({
            "collected": true, "gen": "g1",
            "groups": [
                { "id": 0, "key": "RJ01000001", "how": "code", "items": [
                    { "id": "0-0", "name": "架空の作品 v1.1", "path": "D:\\g\\架空の作品 v1.1", "version": "1.1", "size": 2048,
                      "canRecycle": true, "delete": false, "saves": null, "how": "番号が一致" },
                    { "id": "0-1", "name": "架空の作品 v1.0", "path": "D:\\g\\架空の作品 v1.0", "version": "1.0", "size": 1024,
                      "canRecycle": false, "delete": true,
                      "saves": { "count": 3, "bytes": 10, "latest": "2026-11-30T08:00:00", "tooBig": false }, "how": "番号が一致" }
                ]},
                { "id": 1, "key": "別の作品", "how": "title", "items": [
                    { "id": "1-0", "name": "", "path": "D:\\g\\a", "size": -1, "canRecycle": true, "delete": true,
                      "saves": { "count": 1, "latest": "0001-01-01T00:00:00", "tooBig": true } },
                    { "id": "1-1", "name": "", "path": "D:\\g\\b", "size": 10, "canRecycle": true, "delete": false }
                ]}
            ]
        }))
    }

    /// 型から読んだものと、同じ中身を JSON（GET /api/dedupe の形）にして読んだものが同じ
    #[test]
    fn from_view_same_as_json() {
        use owned_app::tools::{DedupeGroupView, DedupeItemView, DedupeSavesView, DedupeView};
        let item = DedupeItemView {
            id: "0-0".into(),
            name: "架空の作品 v1.1".into(),
            path: "D:\\g\\架空の作品 v1.1".into(),
            version: "1.1".into(),
            size: 2048,
            can_recycle: true,
            delete: false,
            is_archive: false,
            saves: None,
            how: "番号が一致",
        };
        let v = DedupeView {
            collected: true,
            generation: "g1".into(),
            groups: vec![DedupeGroupView {
                id: 0,
                key: "RJ01000001".into(),
                how: "code".into(),
                items: vec![
                    item.clone(),
                    DedupeItemView {
                        id: "0-1".into(),
                        size: -1,
                        delete: true,
                        saves: Some(DedupeSavesView {
                            count: 3,
                            bytes: 10,
                            latest: "2026-11-30T08:00:00".into(),
                            too_big: false,
                        }),
                        ..item.clone()
                    },
                    DedupeItemView {
                        id: "0-2".into(),
                        saves: Some(DedupeSavesView {
                            count: 1,
                            bytes: 1,
                            latest: "0001-01-01T00:00:00".into(),
                            too_big: true,
                        }),
                        ..item
                    },
                ],
            }],
        };
        let (a, b) = (Data::from_view(&v), Data::from_value(&serde_json::to_value(&v).unwrap()));
        assert_eq!(a, b);
        assert!(a.groups[0].items[1].saves.as_ref().unwrap().latest.is_some());
        assert!(a.groups[0].items[2].saves.as_ref().unwrap().latest.is_none());
    }

    #[test]
    fn reads_and_marks() {
        let d = sample();
        assert!(d.collected);
        assert_eq!(d.generation, "g1");
        assert_eq!(d.groups.len(), 2);
        assert_eq!(d.groups[0].title(), "架空の作品 v1.1");
        assert_eq!(d.groups[1].title(), "別の作品");
        let m = d.initial_marked();
        assert_eq!(m.iter().cloned().collect::<Vec<_>>(), vec!["0-1", "1-0"]);
        // 画面に出している組だけ
        assert_eq!(d.selected(1, &m).len(), 1);
        assert_eq!(d.selected(100, &m).len(), 2);
        assert!(d.groups[1].items[0].saves.as_ref().unwrap().latest.is_none());
    }

    #[test]
    fn keeps_one_in_group() {
        let d = sample();
        let m: BTreeSet<String> = ["0-1".to_string()].into();
        assert!(!can_mark(&d.groups[0], &m, "0-0"));
        assert!(can_mark(&d.groups[0], &m, "0-1"));
        assert!(can_mark(&d.groups[1], &m, "1-0"));
    }

    #[test]
    fn save_cells() {
        let d = sample();
        assert_eq!(save_cell(d.groups[0].items[0].saves.as_ref(), now()), "");
        assert_eq!(save_cell(d.groups[0].items[1].saves.as_ref(), now()), "3 件・11/30");
        assert_eq!(save_cell(d.groups[1].items[0].saves.as_ref(), now()), "多すぎます（消しません）");
        let later = NaiveDateTime::parse_from_str("2027-01-02T00:00:00", "%Y-%m-%dT%H:%M:%S").unwrap();
        assert_eq!(save_cell(d.groups[0].items[1].saves.as_ref(), later), "3 件・2026/11/30");
    }

    #[test]
    fn asks_before_delete() {
        let d = sample();
        let m = d.initial_marked();
        let sel = d.selected(100, &m);
        assert_eq!(freed(&sel), 1024);
        let (title, lines, saves) = delete_ask(&sel);
        assert_eq!(title, "2 件を消します（空く容量 1 KB）");
        assert!(saves);
        assert!(lines[0].starts_with("ごみ箱へ送るもの 1 件"));
        assert!(lines.iter().any(|l| l.starts_with("セーブが多すぎるもの 1 件")));
        assert_eq!(hard_lines(&sel), vec!["・D:\\g\\架空の作品 v1.0"]);
    }

    #[test]
    fn result_lines() {
        let (t, warn) = result_text(&json!({
            "done": 1, "freed": 1048576, "log": "D:\\data\\rename-logs\\dedupe_1.json", "failed": [],
            "savesBackedUp": 1, "savesCopied": 2, "saveBackupDir": "D:\\data\\save-backups\\作品_1", "saveNotes": []
        }));
        assert!(!warn);
        assert_eq!(
            t,
            "1 件を消しました（空いた容量 1 MB）。記録：dedupe_1.json\nセーブ：1 件のフォルダから退避しました（save-backups\\作品_1）。2 個のファイルを残すほうへ写しました。"
        );
        let (t, warn) = result_text(&json!({ "done": 0, "freed": 0, "log": "", "failed": [{ "name": "a", "reason": "使用中" }] }));
        assert!(warn);
        assert_eq!(t, "0 件を消しました（空いた容量 0 KB）。\n・a → 使用中");
    }

    #[test]
    fn splits_path() {
        assert_eq!(split_path("D:\\g\\作品 v1.0"), ("D:\\g".to_string(), "作品 v1.0".to_string()));
        assert_eq!(split_path("D:\\g\\a.zip\\"), ("D:\\g".to_string(), "a.zip".to_string()));
        assert_eq!(split_path("a"), (String::new(), "a".to_string()));
    }

    #[test]
    fn reads_route_code() {
        assert_eq!(route_code("dedupe?code=RJ01000001"), "RJ01000001");
        assert_eq!(route_code("dedupe?x=1&code=%E4%BD%9C"), "作");
        assert_eq!(route_code("dedupe"), "");
        assert_eq!(route_code("dedupe?code=%E4"), "");
    }
}
