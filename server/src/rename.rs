// フォルダ・アーカイブの名前を変える・戻す（owned-rename.ps1 の ConvertTo-SafeFileName・Invoke-FolderRename・Rename-ItemCaseSafe・
// Undo-FolderRename・Update-LinkPaths・Save-LinkPathMoves）。
// 変える前に記録（rename-logs\rename-日時.json）に全件を書き、1 件変えるたびに done を書き足すので、途中で止まっても戻せる

use crate::fsx;
use crate::owned::{self, Links, leaf};
use crate::settings::read_json;
use crate::title::ci_eq;
use crate::values::{fold_ordinal, get_ci, items, ps_string, set_ci, truthy};
use crate::winsys;
use chrono::Local;
use regex::Regex;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static SPACES_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// Windows のファイル名に使えない文字を全角にし、改行・タブ・続く空白を空白 1 つにまとめ、末尾の点と空白を取る
pub fn safe_file_name(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| match c {
            '\\' => '＼',
            '/' => '／',
            ':' => '：',
            '*' => '＊',
            '?' => '？',
            '"' => '＂',
            '<' => '＜',
            '>' => '＞',
            '|' => '｜',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let t = SPACES_RE.replace_all(&t, " ");
    t.trim().trim_end_matches(|c: char| c.is_whitespace() || c == '.').to_string()
}

/// 親のフォルダ（Split-Path -Parent）
pub fn parent(p: &str) -> String {
    Path::new(p).parent().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Join-Path
pub fn join(dir: &str, name: &str) -> String {
    PathBuf::from(dir).join(name).to_string_lossy().into_owned()
}

/// s が prefix で始まれば（大文字小文字を区別しない。StartsWith(…, OrdinalIgnoreCase)）、残りを返す
pub fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let n = prefix.chars().count();
    let end = s.char_indices().nth(n).map_or(s.len(), |(i, _)| i);
    (s.chars().count() >= n && fold_ordinal(&s[..end]) == fold_ordinal(prefix)).then(|| &s[end..])
}

/// 名前を変える対象の 1 件
#[derive(Debug, Clone)]
pub struct RenameTarget {
    pub path: String,
    pub old_name: String,
    pub new_name: String,
    pub new_path: String,
}

#[derive(Debug, Default)]
pub struct RenameResult {
    /// 記録ファイル（変えるものがなければ空）
    pub log: String,
    /// 変えた数
    pub done: usize,
    /// 変えられなかったもの（元の名前, 理由）
    pub failed: Vec<(String, String)>,
    /// 変えたもの（古いパス, 新しいパス）
    pub moves: Vec<(String, String)>,
}

/// owned-links.json に覚えているパスのうち、old そのものと、その下にあるパスを new に書き換える（大文字小文字は区別しない）
pub fn update_link_paths(links: &mut Links, old: &str, new: &str) {
    let old = old.trim_end_matches('\\');
    let under = format!("{old}\\");
    let fix = |p: &mut String| {
        if ci_eq(p, old) {
            *p = new.to_string();
        } else if let Some(rest) = strip_prefix_ci(p, &under) {
            *p = format!("{new}\\{rest}");
        }
    };
    for (_, v) in links.same.iter_mut() {
        fix(v);
    }
    for (_, list) in links.diff.iter_mut() {
        list.iter_mut().for_each(fix);
    }
}

/// 名前を変えた分だけ、owned-links.json を読み直して直す（前に読んだ中身を丸ごと書き戻すと、その間に画面で覚えた対応が消えるため）
pub fn save_link_path_moves(links_path: Option<&Path>, moves: &[(String, String)]) -> std::io::Result<()> {
    let Some(lp) = links_path else { return Ok(()) };
    if moves.is_empty() {
        return Ok(());
    }
    owned::update_links(lp, |l| {
        for (o, n) in moves {
            update_link_paths(l, o, n);
        }
    })
    .map(|_| ())
}

fn write_log(path: &Path, entries: &[Value]) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(&json!({ "entries": entries })).map_err(std::io::Error::other)?;
    fsx::write_text_safely(path, &text)
}

/// 名前を変える。大文字・小文字だけ違う名前（V1.0A → v1.0a）は、そのままだと変えられないので、仮の名前を通す
pub fn rename_case_safe(path: &str, new_name: &str) -> Result<(), String> {
    let old = leaf(path).to_string();
    let dir = parent(path);
    let mv = |from: &str, to: &str| winsys::move_no_replace(Path::new(from), Path::new(to)).map_err(|e| fsx::error_text(&e));
    if ci_eq(new_name, &old) && new_name != old {
        let tmp = join(
            &dir,
            &format!("{new_name}.renaming-{}", crate::web::hex(&crate::web::random_bytes::<4>())),
        );
        mv(path, &tmp)?;
        if let Err(e) = mv(&tmp, &join(&dir, new_name)) {
            let _ = mv(&tmp, &join(&dir, &old));
            return Err(e);
        }
        Ok(())
    } else {
        mv(path, &join(&dir, new_name))
    }
}

/// 名前を変える。変える前に記録ファイル（log_dir\rename-日時.json）に全件を書き、1 件ごとに done を書き足す。
/// owned-links.json があれば、先に同じ名前の .links.json に写してから書き換える。
/// 使用中などで変えられなかったものは飛ばして続ける
pub fn invoke_folder_rename(targets: &[RenameTarget], log_dir: &Path, links_path: Option<&Path>) -> std::io::Result<RenameResult> {
    // 入れ子になった別の作品があっても困らないよう、深い方から変える
    let mut todo: Vec<&RenameTarget> = targets.iter().collect();
    todo.sort_by_key(|t| std::cmp::Reverse(t.path.split('\\').count()));
    let mut out = RenameResult::default();
    if todo.is_empty() {
        return Ok(out);
    }
    std::fs::create_dir_all(log_dir)?;
    let log = log_dir.join(format!("rename-{}.json", Local::now().format("%Y%m%d-%H%M%S-%3f")));
    if let Some(lp) = links_path.filter(|p| p.exists()) {
        let _ = std::fs::copy(lp, log.with_extension("links.json"));
    }
    let mut entries: Vec<Value> = todo
        .iter()
        .map(|t| json!({ "old": t.path, "new": t.new_path, "done": false }))
        .collect();
    write_log(&log, &entries)?;
    for (i, t) in todo.iter().enumerate() {
        if let Err(e) = rename_case_safe(&t.path, &t.new_name) {
            out.failed.push((t.old_name.clone(), e));
            continue;
        }
        entries[i]["done"] = json!(true);
        out.done += 1;
        out.moves.push((t.path.clone(), t.new_path.clone()));
        if let Err(e) = write_log(&log, &entries) {
            out.failed.push((t.old_name.clone(), fsx::error_text(&e)));
        }
    }
    save_link_path_moves(links_path, &out.moves)?;
    out.log = log.to_string_lossy().into_owned();
    Ok(out)
}

#[derive(Debug, Default)]
pub struct UndoResult {
    pub done: usize,
    /// 戻せなかったもの（今の名前, 理由）
    pub skipped: Vec<(String, String)>,
    /// 戻したもの（今のパス, 戻したパス）
    pub moves: Vec<(String, String)>,
}

/// 記録ファイルの entries（読めなければ Err）
pub fn read_log_entries(log: &Path) -> Result<Vec<Value>, String> {
    let v = read_json(log)?;
    let entries = v.as_object().and_then(|o| get_ci(o, "entries")).cloned().unwrap_or(Value::Null);
    Ok(items(&entries).into_iter().cloned().collect())
}

/// 記録ファイルの done のものを逆の順に元の名前へ戻し、owned-links.json のパスも戻す。戻したものは done を外す（2 回戻しても困らない）。
/// 元の名前のものがもうある・新しい名前のものが見つからない（手で動かした）ものは飛ばす。
/// 入れ子（内側を変えたあとに外側を変えた）で外側を戻せなかったときは、内側を今の場所（外側の新しい名前の下）で見つけて戻す
pub fn undo_folder_rename(log: &Path, links_path: Option<&Path>) -> Result<UndoResult, String> {
    let mut entries = read_log_entries(log)?;
    let field = |e: &Value, name: &str| e.as_object().and_then(|o| get_ci(o, name)).cloned().unwrap_or(Value::Null);
    let mut out = UndoResult::default();
    // 戻せなかったもの（古いパス, 今のパス）。この下のパスは今のほうにある
    let mut still: Vec<(String, String)> = Vec::new();
    for i in (0..entries.len()).rev() {
        if !truthy(&field(&entries[i], "done")) {
            continue;
        }
        let old = ps_string(&field(&entries[i], "old"));
        let mut cur = ps_string(&field(&entries[i], "new"));
        for (o, c) in &still {
            if let Some(rest) = strip_prefix_ci(&cur, &format!("{o}\\")) {
                cur = format!("{c}\\{rest}");
            }
        }
        let old_leaf = leaf(&old).to_string();
        let back = join(&parent(&cur), &old_leaf);
        let name = leaf(&cur).to_string();
        if cur.is_empty() || !Path::new(&cur).exists() {
            out.skipped.push((name, "見つかりません（名前を変えたか、動かした）".into()));
            still.push((old, cur));
            continue;
        }
        // 大文字・小文字だけ違う名前なら、元の名前で見つかるのは自分自身なので、あるとみなさない
        if !ci_eq(&back, &cur) && Path::new(&back).exists() {
            out.skipped.push((name, format!("元の名前「{old_leaf}」のものがもうあります")));
            still.push((old, cur));
            continue;
        }
        match rename_case_safe(&cur, &old_leaf) {
            Ok(()) => {
                if let Some(o) = entries[i].as_object_mut() {
                    set_ci(o, "done", json!(false));
                }
                out.done += 1;
                out.moves.push((cur.clone(), back));
                if let Err(e) = write_log(log, &entries) {
                    out.skipped.push((name, fsx::error_text(&e)));
                    still.push((old, cur));
                }
            }
            Err(e) => {
                out.skipped.push((name, e));
                still.push((old, cur));
            }
        }
    }
    save_link_path_moves(links_path, &out.moves).map_err(|e| fsx::error_text(&e))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    #[test]
    fn safe_names() {
        assert_eq!(safe_file_name("a/b:c*?\"<>|"), "a／b：c＊？＂＜＞｜");
        assert_eq!(safe_file_name("  a\t\n b . . "), "a b");
        assert_eq!(safe_file_name("..."), "");
        assert_eq!(safe_file_name("x\u{7}y"), "x y");
    }

    #[test]
    fn prefix_and_link_paths() {
        assert_eq!(strip_prefix_ci(r"C:\Games\A\b", r"c:\games\a\"), Some("b"));
        assert_eq!(strip_prefix_ci(r"C:\G", r"C:\Games\"), None);
        let mut l = Links {
            same: vec![("RJ1".into(), r"C:\g\Old".into()), ("RJ2".into(), r"C:\g\old\in".into())],
            diff: vec![("RJ3".into(), vec![r"C:\g\OLD\x".into(), r"C:\g\other".into()])],
        };
        update_link_paths(&mut l, r"C:\g\old\", r"C:\g\new");
        assert_eq!(l.same[0].1, r"C:\g\new");
        assert_eq!(l.same[1].1, r"C:\g\new\in");
        assert_eq!(l.diff[0].1, vec![r"C:\g\new\x".to_string(), r"C:\g\other".to_string()]);
    }

    #[test]
    fn rename_and_undo() {
        let d = temp_dir("rename");
        let games = d.join("games");
        let a = games.join("作品 V1.0A");
        std::fs::create_dir_all(a.join("中")).unwrap();
        std::fs::write(games.join("別.zip"), "x").unwrap();
        let links = d.join("owned-links.json");
        let a_s = a.to_string_lossy().into_owned();
        owned::update_links(&links, |l| owned::set_link(l, "RJ01000001", &format!("{a_s}\\中"), true)).unwrap();
        let logs = d.join("rename-logs");
        let t = |p: &Path, new: &str| RenameTarget {
            path: p.to_string_lossy().into_owned(),
            old_name: leaf(&p.to_string_lossy()).to_string(),
            new_name: new.into(),
            new_path: p.with_file_name(new).to_string_lossy().into_owned(),
        };
        // 大文字・小文字だけ違う名前と、もうある名前
        let r = invoke_folder_rename(&[t(&a, "作品 v1.0a"), t(&games.join("別.zip"), "作品 v1.0a")], &logs, Some(&links)).unwrap();
        assert_eq!(r.done, 1);
        assert_eq!(r.failed.len(), 1);
        let names: Vec<String> = std::fs::read_dir(&games)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.contains(&"作品 v1.0a".to_string()), "{names:?}");
        assert!(Path::new(&r.log).with_extension("links.json").exists());
        let moved = owned::read_links(&links);
        assert_eq!(
            moved.same_get("RJ01000001"),
            Some(format!("{}\\中", games.join("作品 v1.0a").display()).as_str())
        );

        let u = undo_folder_rename(Path::new(&r.log), Some(&links)).unwrap();
        assert_eq!((u.done, u.skipped.len()), (1, 0));
        assert!(std::fs::read_dir(&games).unwrap().any(|e| e.unwrap().file_name() == "作品 V1.0A"));
        assert_eq!(
            owned::read_links(&links).same_get("RJ01000001"),
            Some(format!("{a_s}\\中").as_str())
        );
        // 2 回目は何もしない
        let u = undo_folder_rename(Path::new(&r.log), Some(&links)).unwrap();
        assert_eq!((u.done, u.skipped.len()), (0, 0));
        let _ = std::fs::remove_dir_all(&d);
    }
}
