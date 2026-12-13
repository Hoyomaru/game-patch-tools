// データの置き場の引っ越し。前は exe の横（リポジトリの根・ZIP を展開したフォルダ）に直接置いていた個人のデータを、
// その中の data\ にまとめる。起動のときに、-DataDir を付けていないときだけ行う（bin の main.rs）。
// 消さずに名前を変えて移すだけ（同じドライブの中なので、一瞬で終わり、中身は変わらない）。

use crate::fsx;
use std::fs;
use std::path::Path;

/// 置き場の名前（exe の横のフォルダ）
pub const DATA_DIR_NAME: &str = "data";

/// 前の置き場に置いていた物（ファイルとフォルダ）。読めなかったときの写し（〜.broken-<日時>.json）はこのほかに名前で探す。
/// 起動中の印（owned-web.lock）は入れない（前の版が動いているかを見るのに使い、動いていなければ main.rs が消す）
pub const OLD_ITEMS: &[&str] = &[
    "owned-gui-settings.json",
    "owned-links.json",
    "owned-library.json",
    "owned-library-notes.json",
    "as-results.json",
    "dlsite-search-cache.json",
    "owned-first-run.done",
    "owned-web-error.log",
    "owned-web-error.1.log",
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
    /// 移した名前
    pub moved: Vec<String>,
    /// 新しい置き場にもう同じ名前があったので、前の置き場に残した名前（上書きしない）
    pub kept: Vec<String>,
}

/// old（前の置き場）にある個人のデータを new（data\）へ移す。new はなければ作る（移す物がなければ作らない）。
/// 移せなかった物があれば Err（移せた物はそのまま。次の起動で残りを移す）
pub fn move_old_data(old: &Path, new: &Path) -> Result<Moved, String> {
    let mut names: Vec<String> = OLD_ITEMS.iter().map(|s| s.to_string()).collect();
    if let Ok(entries) = fs::read_dir(old) {
        let mut broken: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| fsx::is_broken_copy_name(n))
            .collect();
        broken.sort();
        names.extend(broken);
    }
    let mut out = Moved::default();
    let mut failed: Vec<String> = Vec::new();
    for name in names {
        let from = old.join(&name);
        if fs::symlink_metadata(&from).is_err() {
            continue;
        }
        let to = new.join(&name);
        if fs::symlink_metadata(&to).is_ok() {
            out.kept.push(name);
            continue;
        }
        if let Err(e) = fs::create_dir_all(new) {
            return Err(format!("置き場（{}）を作れません: {}", new.display(), fsx::error_text(&e)));
        }
        match fs::rename(&from, &to) {
            Ok(()) => out.moved.push(name),
            Err(e) => failed.push(format!("{name}（{}）", fsx::error_text(&e))),
        }
    }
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
    fn moves_files_folders_and_broken_copies() {
        let root = temp_dir("relocate-move");
        let data = root.join(DATA_DIR_NAME);
        write(&root.join("owned-gui-settings.json"), "{\"a\":1}");
        write(&root.join("covers").join("index.json"), "{}");
        write(&root.join("bookmark-backups").join("Bookmarks-Edge-1"), "x");
        write(&root.join("owned-library.broken-20261201-120000-123.json"), "壊れた");
        // ソースや起動の物は動かさない
        write(&root.join("README.md"), "r");
        write(&root.join("owned-web.lock"), "{}");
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
        assert_eq!(fs::read_to_string(data.join("owned-gui-settings.json")).unwrap(), "{\"a\":1}");
        assert!(data.join("covers").join("index.json").is_file());
        assert!(data.join("bookmark-backups").join("Bookmarks-Edge-1").is_file());
        assert!(data.join("owned-library.broken-20261201-120000-123.json").is_file());
        assert!(!root.join("owned-gui-settings.json").exists());
        assert!(!root.join("covers").exists());
        for stay in ["README.md", "owned-web.lock", "Ludifolio.exe"] {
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
        write(&data.join("owned-links.json"), "新しい");
        write(&root.join("owned-library.json"), "目録");

        let r = move_old_data(&root, &data).unwrap();
        assert_eq!(r.moved, vec!["owned-library.json"]);
        assert_eq!(r.kept, vec!["owned-links.json"]);
        assert_eq!(fs::read_to_string(data.join("owned-links.json")).unwrap(), "新しい");
        assert_eq!(fs::read_to_string(root.join("owned-links.json")).unwrap(), "古い");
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
        assert!(data.join("owned-links.json").is_file());
        drop(busy);
        // 閉じたあとの起動で残りを移す
        assert_eq!(move_old_data(&root, &data).unwrap().moved, vec!["owned-library.json"]);
    }
}
