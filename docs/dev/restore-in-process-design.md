# Edge のブックマークを戻す処理を、同じプロセスの中にする（設計）

2026-12-14 に決めたこと。GPUI の後片付け（A）の 1 つ目。次の A②（HTTP を 3 本だけにし、`-TestApi` をなくす）の前にする。

## なぜ変えるか

- 今は、Edge のブックマークを戻すとき、Ludifolio が自分の exe を `-Restore` 付きで起動し、その別プロセスが Edge の終わるのを待って戻す（`server/crates/bin/src/restore.rs`。前の `owned-restore.ps1`）
- 別プロセスにしたのは、前の画面が Edge のアプリ窓だったから。Edge を全部閉じると画面も閉じ、合図が途絶えてサーバーも終わるので、サーバーの外で待つ必要があった
- 画面は GPUI の窓になり、Edge を閉じても Ludifolio は動き続ける。別プロセスにしておく理由がなくなった
- 別プロセスのために、次のものが要っている。中でやれば、どれも要らなくなる
  - 状態のファイル `restore-status.json` と、「やめる」の印 `restore-status.json.cancel`
  - 状態の pid が使い回されていないかの確かめ（作られた時刻を比べる）、起動した直後（`starting`）の 30 秒の扱い
  - 画面が状態を JSON のまま読む所（`BackupsView` の `restore: Value`）と、変わるまで読み直す所（`bookmark_page.rs` の `_poll`）
  - exe を起動しないと確かめられないテスト（`server/crates/bin/tests/restore.rs`）。これが A② で `-TestApi` を残すわけの 1 つ

## 決めたこと

1. **裏の処理（`app.jobs`）にする。** 戻す操作は `JobId<Restored>` を返し、画面は `job::start_with` で受ける（AGENTS.md の「裏の処理を足すとき」のとおり）
   - Edge でないブックマーク（Chrome など）も同じ形にする。すぐ終わる処理になるだけで、画面の受け方を 1 つにできる
   - 待っている間の様子は、ほかの処理と同じ進み具合の帯に出す（「Edge が全部終わるのを待っています（あと 9 分）」）。「やめる」もその帯のものを使う。ブックマークの画面の「戻すのをやめる」の欄はなくす
   - 裏の処理は 1 つずつしか動かない。待っている間（最大 10 分）は、ほかの処理（集める・照らし合わせ・まとめて追加など）を始めると「ほかの処理が動いています」と断られる。戻すのを待つ間にほかの処理をすることは少なく、ブックマークを書き換える処理と重ならないほうが安全なので、これでよいとする
2. **待ち方は今と同じにする。** 中身は `restore.rs` の `Restorer` をそのまま移す
   - 待つのはこの Windows のサインインの `msedge` だけ。いなくなったら 2 秒おいてもう一度確かめる
   - 窓が全部閉じたのに裏で Edge が動き続けて 20 秒たったら、1 回だけ「裏の Edge を終わらせて戻しますか？」と聞く（今と同じ知らせの窓。聞いている間にやめた・窓を開いたら終わらせない）
   - 10 分たっても終わらなければ戻さずに終わる
   - 戻す直前にも「やめる」を確かめる。戻し始めたら止めない（書きかけで止めない）
3. **終わったら、今と同じく知らせの窓を出す**（戻した・時間切れ・失敗）。Edge を閉じたあと、Ludifolio の窓を見ていないことが多いため。やめたときは出さない。画面を開かないテスト（`-NoBrowser`）では出さない（今の `-NoUI` に当たる）
4. **Ludifolio の窓を閉じたら、戻すのをやめる。** 待っている間に窓を閉じようとしたら、「Edge のブックマークを戻すのを待っています。閉じると戻しません。」と確かめる（「閉じる」「閉じない」）
   - 「閉じる」なら、今の終わり方（`watch.rs` の `quit_step` が `request_stop` で「やめる」を頼み、区切りまで待つ）で、戻さずに終わる
   - 今は Ludifolio を閉じても別プロセスが残って戻すが、それはなくなる。CHANGELOG に書く
5. **「前回の戻し」の一行はなくす。** 結果は、終わったときの知らせの窓と、ブックマークの画面の知らせに出す。裏の処理の結果は 10 分で消え、Ludifolio を閉じると残らないが、それでよいとする
6. **`-Restore` と状態のファイルはなくす**
   - exe の引数 `-Restore` とその引数（`-Source`・`-Target`・`-BackupDir`・`-StatusPath`・`-WaitProcess`・`-TimeoutSeconds`・`-EndBackgroundAfterSeconds`・`-NoUI`・`-YesToEndBackground`）は消す。起動するのは Ludifolio 自身だけだったので、ほかに困る人はいない
   - `restore-status.json`・`.cancel` は読まない・書かない。前の版が残したものは、起動したときに消す（前の版の別プロセスが待っている途中に新しい版を起動した、というまれな場合も、別プロセスは自分で書き直すだけで困らない）
   - `gpui-migration-design.md` の「変えてはいけないもの」から 2 つを外す

## 形

### app（`server/crates/app/src/`）

- `bin/src/restore.rs` の待つ所を `app/src/edge_restore.rs`（新しく作る）に移す。`std::process::exit` や引数を読む所はなくし、次の形にする

```rust
/// Edge が終わるのを待つやり方（テストでは待つプロセスの名前・時間・答えを変える）
pub struct EdgeWait {
    pub process: String,              // 今は "msedge"（-SkipBrowserCheck なら空＝待たない）
    pub timeout: Duration,            // 10 分
    pub end_background_after: Duration, // 20 秒
    pub ask_end_background: Box<dyn Fn() -> bool + Send>, // 「裏の Edge を終わらせますか？」の答え
    pub notify: bool,                 // 終わったら知らせの窓を出すか
}

/// 待ってから戻す。やめたら Err(JobError::Cancelled)
pub fn wait_and_restore(ctx: &JobCtx, src: &Path, target: &Path, backup_dir: &Path, w: &EdgeWait)
    -> Result<Restored, JobError>;
```

- `bookmark_tools.rs`
  - `restore(app, name, target)` は、今の確かめ（名前・ブックマークのファイルか・ブラウザが合うか・同期）をしてから `app.jobs.start_for::<Restored>("restore", …)` で始め、`JobId<Restored>` を返す。確かめで断るものは今と同じく `ApiError::User` ですぐ返す
  - `Restored` は次の形にする（`JobResult` を付ける）。`EdgeWaiting` はなくす（待っている様子は進み具合に出る）

```rust
pub enum Restored {
    /// 戻した（before：戻す前の分のバックアップの名前）
    Done { file: String, before: String },
    /// ブラウザが起動中なので戻さなかった（Edge でないとき）
    BrowserRunning { file: String, browsers: Vec<String> },
    /// minutes 分たっても Edge が終わらなかったので戻さなかった
    TimedOut { file: String, minutes: u64 },
}
```

  - 消すもの：`status_path`・`cancel_path`・`read_status`・`write_status`・`set_field`・`helper_name`・`helper_process`・`restore_starting`・`restore_status`・`start_restore_helper`・`restore_cancel`（「やめる」は裏の処理の `job_cancel`）、`BackupsView` の `restore`、道順 `POST /api/backups/restore-cancel`
  - 道順 `POST /api/backups/restore` は、A② で消すまでは `{ "id": … }` を返す形にする（ほかの裏の処理と同じ）
- 起動のときに `restore-status.json`・`.cancel` を消す所を足す（`relocate.rs` の近く）

### gui（`server/crates/gui/src/`）

- `bookmark_page.rs`：「戻す」は `job::start_with(self, move |api| api.restore(&name, &target), "戻しています…", …)` にし、終わったら `m::restore_result(&r)` を知らせに出す。`_poll`・`restore_state`・`cancel_restore` をなくす
- `bookmark_page_model.rs`：`Restore`・`restore_raw`・`restore_state_text` をなくす。`restore_result` は新しい `Restored` に合わせる。「やめた」は `job.rs` の決まった文（`CANCELLED`）のまま
- `lib.rs`：窓を閉じるとき（`on_window_should_close`）、戻す処理が待っている間なら確かめる。どの処理が動いているかは `app.jobs.current()` の `kind == "restore"` で見る
- `api.rs`：`restore` を `JobId<Restored>` を返す形にし、`restore_cancel` を消す

### bin（`server/crates/bin/src/`）

- `restore.rs` と、`main.rs` の `-Restore` の分かれ道を消す。bin は起動（引数・置き場・二重起動の防止・待ち受ける port）だけになる

## テストの行き先

exe を起動しなくてよくなるので、`server/crates/app/tests/` に移す（`bookmark_api.rs` か、新しい `edge_restore.rs`）。待つプロセスの作り物は今と同じ `FakeWait`（PING.EXE を毎回ちがう名前で写す）を使い、`EdgeWait` の `process` にその名前を入れる。`FakeWait` は `bin/tests/common` から `app/tests/common` に移す（今使っているのは `bin/tests/restore.rs` だけ）。Windows だけで回すものは今と同じく `cfg(windows)`。

| 今のテスト（`bin/tests/restore.rs`・`bin/src/restore.rs`） | 移した先 |
|---|---|
| 待つものがなければすぐ戻し、戻す前の分も残す | そのまま移す |
| 待つプロセスが終わらなければ時間切れで、ファイルは変えない | そのまま（`TimedOut`） |
| 待つプロセスが終わったら戻す | そのまま |
| バックアップがなければ failed で理由 | そのまま（裏の処理が Failed で理由） |
| 窓のないプロセスが裏で動き続けるなら、聞いて（はい）終わらせてから戻す | そのまま（`ask_end_background` が true を返す） |
| 「やめる」の印があれば、状態が上書きされていても戻さず cancelled | 「待っている間にやめたら、戻さずに Cancelled」に置き換える（印はなくなる） |
| 待っている間に「やめる」の印ができたら、自分で終わり、戻さない | 同上 |
| 起動する前に「やめる」が押されていたら、何もしない | 「始めた直後にやめても戻さない」に置き換える |
| サーバーから：Edge のブックマークを戻し、状態が done になる | 型のある操作（`server::run` で `restore` を呼び、`JobId<Restored>` の結果を待つ）で確かめる |
| サーバーから：待っている途中なら、2 つ目は断る | 「ほかの処理が動いています」で断る |
| サーバーから：やめると cancelled になり、ファイルは変えない | 裏の処理の `cancel` で確かめる |
| サーバーから：状態の pid の使い回し | なくす（pid を見なくなる） |
| サーバーから：起動した直後（starting）にやめる | なくす（starting がなくなる） |
| サーバーから：別プロセスがいなくなっていたら failed、次は受ける | なくす（別プロセスがなくなる） |
| 引数を読む（`parses_same_names_as_powershell_any_case`） | なくす（引数がなくなる） |
| （新しく）窓を閉じる・終了で戻すのをやめる | `quit_step` の `request_stop` で Cancelled になり、ファイルは変えない |
| （新しく）起動したとき、前の版の `restore-status.json`・`.cancel` を消す | 足す |

`app/tests/typed_ops.rs` の `restore`・`restore_cancel` の所と、`bookmark_api.rs` の `POST /api/backups/restore` の所（Chrome などに戻す）は、`JobId<Restored>` の形に直す。

## 直す文書

- `docs/bookmarks.md`：Edge に戻すときの説明（「この画面も閉じます」を消す・「戻すのをやめる」は進み具合の帯の「やめる」・Ludifolio を閉じるとやめる）
- `CHANGELOG.md` の「未リリース」：Ludifolio を閉じると戻すのをやめるようになった、待っている間はほかの処理を始められない、「前回の戻し」の一行をなくした
- `CONTRIBUTING.md` の「ファイル」の表：`bin/tests/` の説明から `-Restore` を外し、`app/tests/` に移した先を書く。この設計書を足す
- `AGENTS.md`：`bin/tests/` の説明（「`-Restore`」）
- `docs/dev/gpui-migration-design.md`：10 行目（中で行うのは別に決める）に、この設計書へのリンクを足す。「変えてはいけないもの」から `restore-status.json`・`.cancel` を外す

## 進め方

PR は 1 つ（設計書は別の PR で先に入れる）。動きを変えるのは Rust だけで、拡張機能は変えないので、拡張機能の版は上げない。

1. `app/src/edge_restore.rs` を作り、`restore.rs` の待つ所を移す（単体テストも）
2. `bookmark_tools.rs` の `restore` を裏の処理にし、状態のファイルの所を消す
3. 画面を `job::start_with` にし、窓を閉じるときの確かめを足す
4. bin の `-Restore` を消し、テストを `app/tests` に移す
5. 文書を直す

手で確かめること：本物の Edge で、戻す → Edge を全部閉じる → 戻って知らせが出る。スタートアップ ブーストを入れた Edge で、聞かれて「はい」で戻る。待っている間に「やめる」・Ludifolio の窓を閉じる。
