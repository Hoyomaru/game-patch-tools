// データの置き場の引っ越しと、ファイルの名前の変更。起動のときに、二重起動を防ぐ印を持ってから行う（bin の main.rs）。
// 1. v4.0.0 でデータのファイル名から頭の「owned-」などを外した。data\ の中に前の名前のファイルがあれば、新しい名前に変える（rename_old_names）
// 2. もっと前は exe の横（リポジトリの根・ZIP を展開したフォルダ）に直接置いていた。-DataDir を付けていないときは、
//    残っている物を data\ へ移す（新しい名前にして。move_old_data）
// どちらも消さずに名前を変えて移すだけ（同じドライブの中なので、一瞬で終わり、中身は変わらない）。
// 新しい名前の物がもうあれば上書きせず、前の名前のまま残す。

use crate::fsx;
use std::fs;
use std::path::Path;

/// 置き場の名前（exe の横のフォルダ）
pub const DATA_DIR_NAME: &str = "data";

/// v4.0.0 で名前を変えたファイル（前の名前・新しい名前）
pub const RENAMED: &[(&str, &str)] = &[
    ("owned-gui-settings.json", "settings.json"),
    ("owned-links.json", "links.json"),
    ("owned-library.json", "library.json"),
    ("owned-library-notes.json", "library-notes.json"),
    ("owned-first-run.done", "first-run.done"),
    ("owned-web-error.log", "error.log"),
    ("owned-web-error.1.log", "error.1.log"),
];

/// 前の版（v3 まで）の起動中の印の名前。新しい名前は ludifolio.lock（Paths::lock）。
/// 移さない（前の版が動いているかを見るのに使い、動いていなければ main.rs が消す）
pub const OLD_LOCK: &str = "owned-web.lock";

/// exe の横に置いていた物のうち、名前を変えていない物（ファイルとフォルダ）。RENAMED の物と、
/// 読めなかったときの写し（〜.broken-<日時>.json。名前はそのまま）も移す
pub const OLD_ITEMS: &[&str] = &[
    "as-results.json",
    "dlsite-search-cache.json",
    "restore-status.json",
    "restore-status.json.cancel",
    "bookmark-backups",
    "rename-logs",
    "save-backups",
    "covers",
];

/// 移した結果
#[derive(Debug, Default, PartialEq)]
pub struct Moved {
    /// 移した物（前の名前）
    pub moved: Vec<String>,
    /// 新しい名前の物がもうあったので、前の名前のまま残した物（上書きしない）
    pub kept: Vec<String>,
}

/// 名前を変えて移す。to_dir はなければ作る（移す物がなければ作らない）。移せなかった物は failed に足す
fn move_items(from_dir: &Path, to_dir: &Path, items: &[(String, String)], failed: &mut Vec<String>) -> Result<Moved, String> {
    let mut out = Moved::default();
    for (from_name, to_name) in items {
        let from = from_dir.join(from_name);
        if fs::symlink_metadata(&from).is_err() {
            continue;
        }
        let to = to_dir.join(to_name);
        if fs::symlink_metadata(&to).is_ok() {
            out.kept.push(from_name.clone());
            continue;
        }
        if let Err(e) = fs::create_dir_all(to_dir) {
            return Err(format!("置き場（{}）を作れません: {}", to_dir.display(), fsx::error_text(&e)));
        }
        match fs::rename(&from, &to) {
            Ok(()) => out.moved.push(from_name.clone()),
            Err(e) => failed.push(format!("{from_name}（{}）", fsx::error_text(&e))),
        }
    }
    Ok(out)
}

fn renamed_pairs() -> Vec<(String, String)> {
    RENAMED.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

/// data\ の中の前の名前のファイルを、新しい名前に変える。
/// 変えられなかった物があれば Err（変えられた物はそのまま。次の起動で残りを変える）
pub fn rename_old_names(data: &Path) -> Result<Moved, String> {
    let mut failed = Vec::new();
    let out = move_items(data, data, &renamed_pairs(), &mut failed)?;
    if failed.is_empty() {
        Ok(out)
    } else {
        Err(format!(
            "置き場（{}）のファイルを新しい名前に変えられませんでした: {}\n開いているファイルを閉じてから、もう一度開いてください（変えられた物はそのまま。残りは次に開いたときに変えます）",
            data.display(),
            failed.join("、")
        ))
    }
}

/// old（前の置き場）にある個人のデータを new（data\）へ移す（名前を変えた物は新しい名前にする）。
/// 移せなかった物があれば Err（移せた物はそのまま。次の起動で残りを移す）
pub fn move_old_data(old: &Path, new: &Path) -> Result<Moved, String> {
    let mut items = renamed_pairs();
    items.extend(OLD_ITEMS.iter().map(|s| (s.to_string(), s.to_string())));
    if let Ok(entries) = fs::read_dir(old) {
        let mut broken: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| fsx::is_broken_copy_name(n))
            .collect();
        broken.sort();
        items.extend(broken.into_iter().map(|n| (n.clone(), n)));
    }
    let mut failed = Vec::new();
    let out = move_items(old, new, &items, &mut failed)?;
    if failed.is_empty() {
        Ok(out)
    } else {
        Err(format!(
            "前の置き場（{}）のデータを {} へ移せませんでした: {}\n開いているファイルやフォルダを閉じてから、もう一度開いてください（移せた物はそのまま。残りは次に開いたときに移します）",
            old.display(),
            new.display(),
            failed.join("、")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    fn write(p: &Path, text: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    #[test]
    fn new_names_match_paths() {
        // RENAMED の新しい名前は、ふだん読み書きする名前と同じ
        let d = temp_dir("relocate-paths");
        let p = crate::server::Paths::new(d.clone(), d.clone());
        let used = [
            &p.settings,
            &p.links,
            &p.library,
            &p.library_notes,
            &d.join(crate::shell::FIRST_RUN_MARK),
            &d.join(fsx::LOG_NAME),
            &d.join(fsx::OLD_LOG_NAME),
        ];
        let names: Vec<String> = used.iter().map(|x| x.file_name().unwrap().to_string_lossy().into_owned()).collect();
        let want: Vec<&str> = RENAMED.iter().map(|(_, n)| *n).collect();
        assert_eq!(names, want);
        assert_eq!(p.lock.file_name().unwrap(), "ludifolio.lock");
    }

    #[test]
    fn renames_old_names_in_data() {
        let data = temp_dir("relocate-rename");
        write(&data.join("owned-gui-settings.json"), "{\"a\":1}");
        write(&data.join("owned-library-notes.json"), "メモ");
        write(&data.join("owned-web-error.log"), "記録");
        write(&data.join("as-results.json"), "結果");

        let r = rename_old_names(&data).unwrap();
        assert_eq!(
            r.moved,
            vec!["owned-gui-settings.json", "owned-library-notes.json", "owned-web-error.log"]
        );
        assert!(r.kept.is_empty());
        assert_eq!(fs::read_to_string(data.join("settings.json")).unwrap(), "{\"a\":1}");
        assert_eq!(fs::read_to_string(data.join("library-notes.json")).unwrap(), "メモ");
        assert_eq!(fs::read_to_string(data.join("error.log")).unwrap(), "記録");
        assert!(!data.join("owned-gui-settings.json").exists());
        // 名前を変えていない物はそのまま
        assert!(data.join("as-results.json").is_file());
        // 2 回目は変える物がない
        assert_eq!(rename_old_names(&data).unwrap(), Moved::default());
    }

    #[test]
    fn rename_keeps_old_file_when_new_one_exists() {
        let data = temp_dir("relocate-rename-keep");
        write(&data.join("owned-links.json"), "古い");
        write(&data.join("links.json"), "新しい");
        write(&data.join("owned-library.json"), "目録");

        let r = rename_old_names(&data).unwrap();
        assert_eq!(r.moved, vec!["owned-library.json"]);
        assert_eq!(r.kept, vec!["owned-links.json"]);
        assert_eq!(fs::read_to_string(data.join("links.json")).unwrap(), "新しい");
        assert_eq!(fs::read_to_string(data.join("owned-links.json")).unwrap(), "古い");
        assert_eq!(fs::read_to_string(data.join("library.json")).unwrap(), "目録");
    }

    #[test]
    fn rename_makes_no_data_dir_when_nothing_to_rename() {
        let root = temp_dir("relocate-rename-none");
        let data = root.join(DATA_DIR_NAME);
        assert_eq!(rename_old_names(&data).unwrap(), Moved::default());
        assert!(!data.exists());
    }

    #[test]
    fn moves_files_folders_and_broken_copies() {
        let root = temp_dir("relocate-move");
        let data = root.join(DATA_DIR_NAME);
        write(&root.join("owned-gui-settings.json"), "{\"a\":1}");
        write(&root.join("covers").join("index.json"), "{}");
        write(&root.join("bookmark-backups").join("Bookmarks-Edge-1"), "x");
        write(&root.join("owned-library.broken-20261201-120000-123.json"), "壊れた");
        // ソースや起動の物は動かさない
        write(&root.join("README.md"), "r");
        write(&root.join(OLD_LOCK), "{}");
        write(&root.join("Ludifolio.exe"), "e");

        let r = move_old_data(&root, &data).unwrap();
        assert_eq!(
            r.moved,
            vec![
                "owned-gui-settings.json",
                "bookmark-backups",
                "covers",
                "owned-library.broken-20261201-120000-123.json"
            ]
        );
        assert!(r.kept.is_empty());
        // 名前を変えた物は新しい名前で移す
        assert_eq!(fs::read_to_string(data.join("settings.json")).unwrap(), "{\"a\":1}");
        assert!(data.join("covers").join("index.json").is_file());
        assert!(data.join("bookmark-backups").join("Bookmarks-Edge-1").is_file());
        assert!(data.join("owned-library.broken-20261201-120000-123.json").is_file());
        assert!(!root.join("owned-gui-settings.json").exists());
        assert!(!root.join("covers").exists());
        for stay in ["README.md", OLD_LOCK, "Ludifolio.exe"] {
            assert!(root.join(stay).is_file(), "{stay} は残る");
        }
        // 2 回目は移す物がない
        assert_eq!(move_old_data(&root, &data).unwrap(), Moved::default());
    }

    #[test]
    fn keeps_old_copy_when_new_one_exists() {
        let root = temp_dir("relocate-keep");
        let data = root.join(DATA_DIR_NAME);
        write(&root.join("owned-links.json"), "古い");
        write(&data.join("links.json"), "新しい");
        write(&root.join("owned-library.json"), "目録");

        let r = move_old_data(&root, &data).unwrap();
        assert_eq!(r.moved, vec!["owned-library.json"]);
        assert_eq!(r.kept, vec!["owned-links.json"]);
        assert_eq!(fs::read_to_string(data.join("links.json")).unwrap(), "新しい");
        assert_eq!(fs::read_to_string(root.join("owned-links.json")).unwrap(), "古い");
        assert_eq!(fs::read_to_string(data.join("library.json")).unwrap(), "目録");
    }

    #[test]
    fn makes_no_data_dir_when_nothing_to_move() {
        let root = temp_dir("relocate-none");
        let data = root.join(DATA_DIR_NAME);
        assert_eq!(move_old_data(&root, &data).unwrap(), Moved::default());
        assert!(!data.exists());
    }

    #[cfg(windows)]
    #[test]
    fn reports_file_that_cannot_be_moved() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = temp_dir("relocate-busy");
        let data = root.join(DATA_DIR_NAME);
        write(&root.join("owned-library.json"), "目録");
        write(&root.join("owned-links.json"), "対応");
        // 消す・名前を変えるのを許さずに開いておく（ほかのプログラムが開いているのと同じ）
        let busy = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(root.join("owned-library.json"))
            .unwrap();

        let e = move_old_data(&root, &data).unwrap_err();
        assert!(e.contains("owned-library.json"), "{e}");
        // 移せた物は移す
        assert!(data.join("links.json").is_file());
        drop(busy);
        // 閉じたあとの起動で残りを移す
        assert_eq!(move_old_data(&root, &data).unwrap().moved, vec!["owned-library.json"]);
    }

    #[cfg(windows)]
    #[test]
    fn reports_file_that_cannot_be_renamed() {
        use std::os::windows::fs::OpenOptionsExt;
        let data = temp_dir("relocate-rename-busy");
        write(&data.join("owned-library.json"), "目録");
        write(&data.join("owned-links.json"), "対応");
        let busy = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(data.join("owned-library.json"))
            .unwrap();

        let e = rename_old_names(&data).unwrap_err();
        assert!(e.contains("owned-library.json"), "{e}");
        assert!(data.join("links.json").is_file());
        drop(busy);
        assert_eq!(rename_old_names(&data).unwrap().moved, vec!["owned-library.json"]);
    }
}
