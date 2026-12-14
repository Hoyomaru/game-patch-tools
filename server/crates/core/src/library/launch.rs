// ライブラリの起動（ゲームの exe を探す・起動するものを決める）。owned-library.ps1 から。

use crate::dedupe::game_root;
use crate::pathsep::SEP;
use crate::patterns;
use crate::rename::parent;
use crate::title::{ci_eq, ci_is_match};
use fancy_regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

// ---------- 3. 起動 ----------

/// ゲームではない exe（アンインストーラー・インストーラー・クラッシュの報告・ランタイムの入れ物など）。大文字小文字を区別しない
static NOT_GAME_EXE_RE: LazyLock<Regex> = LazyLock::new(|| {
    assert!(
        !patterns::NOT_GAME_EXE
            .as_bytes()
            .windows(2)
            .any(|w| w[0] == b'\\' && w[1].is_ascii_uppercase())
    );
    Regex::new(&patterns::NOT_GAME_EXE.to_lowercase()).unwrap()
});

/// 作品のフォルダで、ゲームの本体（game_root）の直下にある起動できる exe。path からの相対パスを名前順で返す。アーカイブ・ないパスは空
pub fn game_exes(path: &str) -> Vec<String> {
    if path.is_empty() || !Path::new(path).is_dir() {
        return Vec::new();
    }
    let root = game_root(path);
    let base = path.trim_end_matches(SEP);
    let rt = root.trim_end_matches(SEP);
    let prefix = match rt.get(base.len() + 1..) {
        Some(rest) if rt.len() > base.len() => format!("{rest}{SEP}"),
        _ => String::new(),
    };
    let mut names: Vec<String> = platform::sys::find_names(&root, "*.exe", false)
        .into_iter()
        .filter(|n| !ci_is_match(&NOT_GAME_EXE_RE, n))
        .collect();
    // Sort-Object（国の設定の並び。大文字小文字を区別しない）
    names.sort_by(|a, b| platform::sys::compare_culture_ignore_case(a, b));
    names.into_iter().map(|n| format!("{prefix}{n}")).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct LaunchTarget {
    /// 起動するファイル（決まらなければ None）
    pub file: Option<String>,
    pub dir: String,
    pub rel: String,
    /// 決まらないときの一覧
    pub choose: Vec<String>,
}

/// 起動するものを決める。exe（画面で選んだもの）→ saved（覚えたもの。もうなければ使わない）→ 1 つだけならそれ。
/// 決まらなければ choose に一覧を入れて返す。一覧にない exe・exe がないときは Err
pub fn resolve_launch_target(path: &str, exe: &str, saved: &str) -> Result<LaunchTarget, String> {
    let list = game_exes(path);
    if list.is_empty() {
        return Err("起動できる exe が見つかりません。フォルダを開いて確かめてください。".into());
    }
    let pick = if !exe.is_empty() {
        Some(
            list.iter()
                .find(|x| ci_eq(x, exe))
                .ok_or("起動できる exe の一覧にないものです。集め直してから選んでください。")?
                .clone(),
        )
    } else if let Some(s) = list.iter().find(|x| !saved.is_empty() && ci_eq(x, saved)) {
        Some(s.clone())
    } else if list.len() == 1 {
        Some(list[0].clone())
    } else {
        None
    };
    let Some(pick) = pick else {
        return Ok(LaunchTarget {
            file: None,
            dir: String::new(),
            rel: String::new(),
            choose: list,
        });
    };
    let file = format!("{}{SEP}{pick}", path.trim_end_matches(SEP));
    Ok(LaunchTarget {
        dir: parent(&file),
        file: Some(file),
        rel: pick,
        choose: Vec::new(),
    })
}
