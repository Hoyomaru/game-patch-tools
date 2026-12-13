// 遊んだ時間（owned-library.ps1 の「5. 遊んだ時間」）。ライブラリの「起動」で起動したゲームが終わるまでを数える
// （サーバーの輪の中で PlayPollSeconds ごとに確かめる）。「遊んでいる」とみなすのは、次のどれかが動いている間:
//   ・起動したプロセス
//   ・起動から 60 秒以内に生まれたその子・孫（Game.exe → nw.exe のように、ランチャーがすぐ終わるゲーム）
//   ・作品のフォルダの中の exe（親が分からなくても）
// 60 秒を過ぎて生まれたフォルダの外の子（ゲームから開いたブラウザなど）は数えない。番号の使い回しは、作られた時刻で見分ける

use crate::library::{self, Notes};
use crate::pathsep::SEP;
use crate::rename::strip_prefix_ci;
use crate::winsys::ProcInfo;
use chrono::{DateTime, Local, TimeDelta};
use std::collections::HashMap;
use std::path::Path;

/// 起動からこの秒数までに生まれた子・孫を追う
pub const HANDOFF_SECONDS: i64 = 60;
/// 確かめる間がこれを超えたら（スリープなど）、その間は数えない
pub const MAX_GAP_SECONDS: f64 = 60.0;
/// 続けてこの回数見つからなければ終わり
pub const END_MISSES: u32 = 2;
/// これだけたまったら、遊んでいる途中でも記録に書く
pub const FLUSH_SECONDS: f64 = 60.0;

/// 追っているプロセス
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub created: Option<DateTime<Local>>,
    /// この時刻までに生まれた子を追う
    pub until: DateTime<Local>,
}

/// 数えている途中の 1 作品
#[derive(Debug, Clone)]
pub struct PlaySession {
    pub key: String,
    /// 作品のフォルダ（末尾の \ は外す）
    pub path: String,
    pub last_check: DateTime<Local>,
    pub last_seen: DateTime<Local>,
    /// まだ記録に書いていない秒数
    pub pending: f64,
    /// この起動で回数を足したか
    pub counted: bool,
    pub misses: u32,
    pub known: HashMap<u32, Known>,
}

/// 作品の鍵 → 数えている途中のもの（鍵は作品の鍵そのもの。RJ番号は大文字、パスは小文字なので、そのまま比べる）
pub type Sessions = HashMap<String, PlaySession>;

/// 作られた時刻が同じか（どちらか分からなければ同じとみなす。取り方で 1 秒未満ずれることがある）
fn same_created(a: Option<DateTime<Local>>, b: Option<DateTime<Local>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).num_milliseconds().abs() < 1000,
        _ => true,
    }
}

/// 起動したものを数え始める。同じ作品を数えている途中なら、新しく数え始めず、そのプロセスも見る。
/// process_id が 0（起動したプロセスが分からない）なら、作品のフォルダの中の exe だけで見る
pub fn add_session(s: &mut Sessions, key: &str, path: &str, process_id: u32, created: Option<DateTime<Local>>, now: DateTime<Local>) {
    let ses = s.entry(key.to_string()).or_insert_with(|| PlaySession {
        key: key.to_string(),
        path: path.trim_end_matches(SEP).to_string(),
        last_check: now,
        last_seen: now,
        pending: 0.0,
        counted: false,
        misses: 0,
        known: HashMap::new(),
    });
    if process_id != 0 {
        ses.known.insert(
            process_id,
            Known {
                created,
                until: now + TimeDelta::seconds(HANDOFF_SECONDS),
            },
        );
    }
}

/// 遊んでいるか。起動から 60 秒以内に生まれた子・孫を known に足していく
pub fn is_alive(ses: &mut PlaySession, procs: &[ProcInfo]) -> bool {
    let mut added = true;
    while added {
        added = false;
        for p in procs {
            if ses.known.contains_key(&p.id) {
                continue;
            }
            let Some(parent) = ses.known.get(&p.parent_id) else { continue };
            let Some(created) = p.created else { continue };
            // 親より前に作られた（番号の使い回し）
            if parent.created.is_some_and(|pc| created < pc - TimeDelta::seconds(1)) {
                continue;
            }
            if created > parent.until {
                continue;
            }
            let until = parent.until;
            ses.known.insert(
                p.id,
                Known {
                    created: Some(created),
                    until,
                },
            );
            added = true;
        }
    }
    let prefix = format!("{}\\", ses.path);
    procs.iter().any(|p| {
        ses.known.get(&p.id).is_some_and(|k| same_created(k.created, p.created))
            || (!p.path.is_empty() && strip_prefix_ci(&p.path, &prefix).is_some())
    })
}

/// PlayPollSeconds ごとに呼ぶ。動いていれば前に確かめてからの秒数を足す（60 秒を超える間は足さない）。
/// 続けて 2 回見つからなければ終わり。戻り値: 終わったもの（sessions から外す）
pub fn update_sessions(s: &mut Sessions, procs: &[ProcInfo], now: DateTime<Local>) -> Vec<PlaySession> {
    let mut ended = Vec::new();
    let keys: Vec<String> = s.keys().cloned().collect();
    for key in keys {
        let Some(ses) = s.get_mut(&key) else { continue };
        let gap = (now - ses.last_check).num_milliseconds() as f64 / 1000.0;
        if is_alive(ses, procs) {
            if gap > 0.0 && gap <= MAX_GAP_SECONDS {
                ses.pending += gap;
            }
            ses.last_seen = now;
            ses.misses = 0;
            ses.last_check = now;
        } else {
            ses.misses += 1;
            ses.last_check = now;
            if ses.misses >= END_MISSES
                && let Some(done) = s.remove(&key)
            {
                ended.push(done);
            }
        }
    }
    ended
}

/// 数えた分（1 秒単位）を作品の記録に足す。最後に遊んだ日時は最後に動いているのを見た時刻。
/// 回数は、その起動で初めて足すときに 1 つ増やす（1 秒に満たないものは足さない）。戻り値: 足したか
pub fn add_play(notes: &mut Notes, ses: &mut PlaySession) -> bool {
    let secs = ses.pending.floor() as i64;
    if secs <= 0 {
        return false;
    }
    let mut n = notes.get(&ses.key).cloned().unwrap_or_default();
    n.play_seconds += secs;
    n.last_played = ses.last_seen.format("%Y-%m-%dT%H:%M:%S").to_string();
    if !ses.counted {
        n.play_count += 1;
        ses.counted = true;
    }
    notes.set(&ses.key, n);
    ses.pending -= secs as f64;
    true
}

/// サーバーの輪から呼ぶ 1 回分。procs で確かめ、終わったもの・1 分たまったものを記録に書く。
/// final_（終了のとき）は、そこまで数えて全部書き、数えるのをやめる。
/// 書けなければ、数えた分を戻して Err（次の区切りで書き直す）。戻り値: 終わったもの
pub fn step(
    s: &mut Sessions,
    notes_path: &Path,
    procs: &[ProcInfo],
    now: DateTime<Local>,
    final_: bool,
) -> Result<Vec<PlaySession>, String> {
    let mut ended = update_sessions(s, procs, now);
    if final_ {
        ended.extend(s.drain().map(|(_, v)| v));
    }
    // 書くもの：終わったものと、1 分たまったもの（1 秒以上あるものだけ）
    let flush_keys: Vec<String> = s.values().filter(|x| x.pending >= FLUSH_SECONDS).map(|x| x.key.clone()).collect();
    let any = ended.iter().any(|x| x.pending >= 1.0) || !flush_keys.is_empty();
    if !any {
        return Ok(ended);
    }
    let before_ended: Vec<(f64, bool)> = ended.iter().map(|x| (x.pending, x.counted)).collect();
    let before_live: Vec<(String, f64, bool)> = flush_keys.iter().map(|k| (k.clone(), s[k].pending, s[k].counted)).collect();
    let mut notes = library::read_notes(notes_path);
    for e in ended.iter_mut().filter(|x| x.pending >= 1.0) {
        add_play(&mut notes, e);
    }
    for k in &flush_keys {
        if let Some(x) = s.get_mut(k) {
            add_play(&mut notes, x);
        }
    }
    if let Err(e) = library::save_notes(notes_path, &notes) {
        for (x, (p, c)) in ended.iter_mut().zip(before_ended) {
            x.pending = p;
            x.counted = c;
        }
        for (k, p, c) in before_live {
            if let Some(x) = s.get_mut(&k) {
                x.pending = p;
                x.counted = c;
            }
        }
        // 終わったものは、次の区切りで書けるよう数えている一覧に戻す（終了のときは戻さない）
        if !final_ {
            for x in &ended {
                if x.pending >= 1.0 && !s.contains_key(&x.key) {
                    s.insert(x.key.clone(), x.clone());
                }
            }
        }
        return Err(crate::fsx::error_text(&e));
    }
    Ok(ended)
}

/// 遊んでいる作品のフォルダ（同じか、その中か、それを含む）に触る操作を断る（owned-web-routes.ps1 の Assert-NotPlaying）。
/// what は「〜してください」の部分
pub fn assert_not_playing(s: &Sessions, paths: &[String], what: &str) -> Result<(), String> {
    use crate::rename::same_or_under;
    for ses in s.values() {
        if ses.path.is_empty() {
            continue;
        }
        for p in paths.iter().filter(|p| !p.is_empty()) {
            if same_or_under(&ses.path, p) || same_or_under(p, &ses.path) {
                let leaf = p.trim_end_matches(SEP).rsplit(SEP).next().unwrap_or(p);
                return Err(format!("「{leaf}」を遊んでいる途中です。ゲームを終えてから{what}。"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;
    use chrono::TimeZone;

    fn t0() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap()
    }

    fn at(s: i64) -> DateTime<Local> {
        t0() + TimeDelta::seconds(s)
    }

    fn proc(id: u32, parent: u32, path: &str, created: i64) -> ProcInfo {
        ProcInfo {
            id,
            parent_id: parent,
            path: path.into(),
            created: Some(at(created)),
        }
    }

    const WORK: &str = r"C:\ゲーム\作品";

    fn new_sessions(pid: u32) -> Sessions {
        let mut s = Sessions::new();
        add_session(&mut s, "RJ01000001", &format!("{WORK}\\"), pid, Some(at(0)), at(0));
        s
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "パスの区切りが \\ の Windows の形で作っている")]
    fn launcher_and_children() {
        // 起動したものが動いている間は数え続ける
        let mut s = new_sessions(100);
        let launcher = proc(100, 1, r"C:\x\launcher.exe", 0);
        assert!(update_sessions(&mut s, std::slice::from_ref(&launcher), at(5)).is_empty());
        assert!(update_sessions(&mut s, &[launcher], at(10)).is_empty());
        assert_eq!(s["RJ01000001"].pending, 10.0);
        // ランチャーが終わっても、60 秒以内に生まれた子・孫が動いていれば続く
        let mut s = new_sessions(100);
        let child = proc(101, 100, r"C:\x\nw.exe", 2);
        let grand = proc(102, 101, r"C:\x\nw2.exe", 4);
        update_sessions(&mut s, &[child], at(5));
        update_sessions(&mut s, std::slice::from_ref(&grand), at(10));
        assert!(update_sessions(&mut s, &[grand], at(15)).is_empty());
        assert_eq!(s["RJ01000001"].pending, 15.0);
        // 作品のフォルダの中の exe（親が分からなくても）
        let mut s = new_sessions(0);
        let inside = proc(200, 9, &format!("{WORK}\\Game.exe"), -100);
        update_sessions(&mut s, std::slice::from_ref(&inside), at(5));
        update_sessions(&mut s, &[inside], at(10));
        assert_eq!(s["RJ01000001"].pending, 10.0);
        // 関係ないものは数えない
        let mut s = new_sessions(0);
        update_sessions(&mut s, &[proc(300, 9, r"C:\ほか\作品2\Game.exe", 0)], at(5));
        assert_eq!(s["RJ01000001"].pending, 0.0);
    }

    #[test]
    fn late_children_and_reused_ids() {
        // 60 秒を過ぎて生まれたフォルダの外の子（ブラウザ）は数えない
        let mut s = new_sessions(100);
        let game = proc(100, 1, r"C:\x\game.exe", 0);
        let browser = proc(150, 100, r"C:\x\msedge.exe", 120);
        update_sessions(&mut s, &[game], at(5));
        assert!(update_sessions(&mut s, std::slice::from_ref(&browser), at(125)).is_empty());
        assert_eq!(update_sessions(&mut s, &[browser], at(130)).len(), 1);
        // 番号の使い回し（同じ番号でも作られた時刻が違う）は別のもの。親より前に作られた子も追わない
        let mut s = new_sessions(100);
        let reused = proc(100, 1, r"C:\x\other.exe", 30);
        let old_child = proc(160, 100, r"C:\x\old.exe", -10);
        update_sessions(&mut s, &[reused.clone(), old_child.clone()], at(5));
        assert_eq!(update_sessions(&mut s, &[reused, old_child], at(10)).len(), 1);
    }

    #[test]
    fn ends_after_two_misses_and_skips_long_gaps() {
        let mut s = new_sessions(100);
        let g = proc(100, 1, r"C:\x\g.exe", 0);
        update_sessions(&mut s, std::slice::from_ref(&g), at(5));
        assert!(update_sessions(&mut s, &[], at(10)).is_empty());
        let ended = update_sessions(&mut s, &[], at(15));
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].pending, 5.0);
        assert!(s.is_empty());
        // スリープなどで間が 60 秒を超えたら、その間は数えない
        let mut s = new_sessions(100);
        update_sessions(&mut s, std::slice::from_ref(&g), at(5));
        update_sessions(&mut s, std::slice::from_ref(&g), at(3605));
        update_sessions(&mut s, &[g], at(3610));
        assert_eq!(s["RJ01000001"].pending, 10.0);
    }

    #[test]
    fn step_writes_notes() {
        let d = temp_dir("playtime-step");
        let p = d.join("owned-library-notes.json");
        let g = proc(100, 1, r"C:\x\g.exe", 0);
        // 1 分たまるまでは書かない
        let mut s = new_sessions(100);
        for i in (5..=55).step_by(5) {
            step(&mut s, &p, std::slice::from_ref(&g), at(i), false).unwrap();
        }
        assert!(!p.exists());
        step(&mut s, &p, std::slice::from_ref(&g), at(60), false).unwrap();
        let n = library::read_notes(&p);
        assert_eq!(
            (n.get("RJ01000001").unwrap().play_seconds, n.get("RJ01000001").unwrap().play_count),
            (60, 1)
        );
        // 終わったら書く。回数は 1 回の起動で 1 つ
        step(&mut s, &p, &[], at(65), false).unwrap();
        let ended = step(&mut s, &p, &[], at(70), false).unwrap();
        assert_eq!(ended.len(), 1);
        let n = library::read_notes(&p);
        let one = n.get("RJ01000001").unwrap();
        assert_eq!((one.play_seconds, one.play_count), (60, 1));
        assert_eq!(one.last_played, "2026-12-01T10:01:00");
        // 終了のときは、そこまで書いてやめる
        let mut s = new_sessions(100);
        step(&mut s, &p, std::slice::from_ref(&g), at(5), false).unwrap();
        step(&mut s, &p, std::slice::from_ref(&g), at(8), true).unwrap();
        assert!(s.is_empty());
        let one = library::read_notes(&p).get("RJ01000001").cloned().unwrap();
        assert_eq!((one.play_seconds, one.play_count), (68, 2));
        // 書けなければ戻して Err（次に書き直す）
        // 置き場がファイル（フォルダを作れない）
        std::fs::write(d.join("ファイル"), "x").unwrap();
        let bad = d.join("ファイル").join("owned-library-notes.json");
        let mut s = new_sessions(100);
        step(&mut s, &bad, std::slice::from_ref(&g), at(30), false).unwrap();
        assert!(step(&mut s, &bad, &[g], at(60), false).is_err());
        assert_eq!(s["RJ01000001"].pending, 60.0);
        assert!(!s["RJ01000001"].counted);
    }

    #[test]
    #[cfg_attr(not(windows), ignore = "パスの区切りが \\ の Windows の形で作っている")]
    fn not_playing_guard() {
        let s = new_sessions(0);
        assert!(assert_not_playing(&s, &[r"C:\ゲーム\作品2".into()], "消してください").is_ok());
        let e = assert_not_playing(&s, &[r"C:\ゲーム\作品\www".into()], "消してください").unwrap_err();
        assert_eq!(e, "「www」を遊んでいる途中です。ゲームを終えてから消してください。");
        assert!(assert_not_playing(&s, &[r"C:\ゲーム".into()], "x").is_err());
    }
}
