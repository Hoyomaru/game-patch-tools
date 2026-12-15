# Ludifolio：Rust の整理・GPUI の画面・CI の刷新（設計）

2026-12-13 に決めたこと。ここに書いた順に、PR を分けて進めた。

**全部の段を終えた（段 8 まで）。** この文書は記録として残す。「今の形」の節は移す前の形、CI の節は移したあとの形。

## 決めたこと

- 画面を GPUI（と gpui-component）に移すかは **小さな試作（スパイク）で決める**。試作は Workspace にした直後（段 2）に作る
- 試作で合格しなければ **B 案**：画面は今の Web（Edge のアプリ窓）のまま。Workspace 化・Linux で回す CI・Pester から Rust のテストへの引っ越しだけをする
- **2026-12-13：試作は合格（Go）。画面を GPUI に移す**（段 7・8 も行う。結果は下の「試作（段 2）の結果」）
- GPUI にしたあとの動きの変更（ブックマークを戻す処理を別プロセスでなく中で行う、Edge が終わっていれば直接書き換える など）は、移し終わってから別に決める。移す途中は、動きを今と同じにする（2026-12-14：戻す処理を中で行うことに決めた。[restore-in-process-design.md](restore-in-process-design.md)）
- ローカルの HTTP サーバー（axum）はなくさない。最後は `POST /api/as-results` と `POST /api/show` だけにする（下の「HTTP を残すわけ」）
- 今までのデータ（下の「変えてはいけないもの」）は、そのまま読み書きできるようにする

## 今の形（2026-12-13 に調べたこと）

- サーバー（`server/src/`。段 1 で `server/crates/bin/src/` に移した。32 モジュール、Rust のテスト 108 件）。HTTP の道順は 56 本、裏の処理の後始末は 11 種類
- `windows`・`windows-sys` を直接使い、`cfg(windows)` での分けは 0。Windows に頼る所：
  - `winsys.rs`：Mutex、プロセス（Toolhelp・作られた時刻・セッション・窓のあるプロセス・止める）、8.3 の短い名前を長くする、`MoveFileExW`（置き換えない名前の変更）、`MultiByteToWideChar`（CP932・OEM）、`CompareStringEx`（国の設定の並び）、`FindFirstFileExW`（短い名前にも当たる）、ごみ箱、ドライブの種類、ファイルの実体の印、ShellExecute(Ex)、MessageBox
  - `shell.rs`（COM）：選ぶ窓（IFileOpenDialog）、ショートカット（IShellLinkW）、デスクトップの場所、知らせの窓
  - ほかに `std::os::windows`（MetadataExt・CommandExt）、`ureq` の `native-tls-no-default`・`win-system-proxy`、環境変数（`SystemRoot`・`ProgramFiles*`・`LOCALAPPDATA`・`SystemDrive`）、`tar.exe`・7-Zip・NanaZip・`powershell.exe`（作り物の起動）
- テスト：Pester 約 154 件（HTTP と別プロセスの約 136 件、owned-start 11 件、owned-repo 7 件）、node 8 ファイル
- サーバーの引数に `-NoUI` はない（画面を開かないのは `-NoBrowser`）。`-NoUI` は `-Restore` のときだけ

### 拡張機能とのつながり

1. Ludifolio → Edge：`msedge.exe` で URL を開く
   - `https://www.anime-sharing.com/search/#apf-owned=…&apf-return=<port>.<合言葉>`
   - `…#apf-auto=…`
   - `https://www.dlsite.com/maniax/#gpt-bookmarks=<JSON>`
   - どれも後ろに `&gpt-ext=<拡張機能の版>`
2. 拡張機能 → Ludifolio：`POST http://127.0.0.1:<port>/api/as-results` だけ（合言葉つき。`background.js` が行き先を確かめる）
3. ブックマークを書き換えたかは、サーバーが Bookmarks の更新日時の変化で確かめる
4. サーバーが `<置き場>/edge-extension/manifest.json` の版を読む

### HTTP を残すわけ

- MV3 の拡張機能はファイルを書けない。AS の結果を受ける口が要る
- Native Messaging にすると、レジストリへの登録・拡張機能の ID の固定・動いているアプリへの中継（名前付きパイプ）が要り、Windows に頼る所が増える。拡張機能も同時に変えることになる
- 2 つ目の起動が、動いている窓を前に出す合図にも同じ口を使える（`owned-web.lock` の port と合言葉）

## 変えてはいけないもの

- ファイル：`owned-gui-settings.json`（知らない項目も残す・鍵の大文字小文字を区別しない・BOM と UTF-16 も読む）、`owned-links.json`、`as-results.json`、`owned-library.json`、`owned-library-notes.json`、`covers/`（`index.json` と jpg・png・webp）、`bookmark-backups/`（名前の頭のブラウザで戻し先を確かめる）、`rename-logs/`、`save-backups/`、`owned-web.lock`、`owned-first-run.done`、`owned-web-error.log`・`.1.log`、`*.broken-*`
- Mutex の名前：`Local\owned-web-<小文字の絶対パスの MD5>`、`Local\owned-links-<hash>`
- PowerShell 5.1 と同じ答え：`dotnet_tables`・`html_entities`、`ps_compact_json` の形、偶数への丸め、`CompareStringEx` の並び、`*.exe` が `x.exe_old` に当たること
- 画面を閉じても、遊んでいるゲームがあれば終わらない。終了のときは AS の途中の結果を書き（遊んだ時間は段 8 のあとで記録しないことにした）、裏の処理の区切りまで（最大 `QuitWaitSeconds`）待つ
- AS・DLsite のページは Edge で開く（拡張機能が Edge にあるため。決まったブラウザで開くのでは足りない）
- 配るのは `Ludifolio.exe` 1 つ。窓を持たない（PE のサブシステムが GUI）。ZIP には `edge-extension/` も入れる

## 移したあとの形

Workspace の根は `server/` のまま（`server\target\release\ludifolio-bin.exe` の場所を変えない）。

```
server/Cargo.toml   [workspace]
server/crates/
  core/      判定などの中身（title patterns values dotnet_tables html_entities wishlist owned identify
             rename dedupe library playtime covers stores bookmark_file settings jobs fsx updates）。Linux でテストする。
             settings・library・updates の道順と check は app へ（段 4 では bin に置いたまま）
  platform/  OS の部品（windows/ と portable/。段 3 で作った。trait ではなく、同じ名前と形の関数を cfg で切り替える）
  net/       ureq（Windows は native-tls と Windows のプロキシ、ほかは rustls）
  app/       App の状態と操作（今の道順の中身）・後始末・終わり方
  http/      axum（移る途中は全部、最後は as-results と show だけ）
  gui/       GPUI の画面（段 2 で合格したときだけ）
  bin/       ludifolio-bin(.exe)：-Restore / -NoBrowser / 画面
```

- `windows`・`windows-sys` は `[target.'cfg(windows)'.dependencies]` に移す
- Linux 用の代わり（portable）はテストのためのもの。答えが Windows と変わりうるもの（並び・短い名前・文字コード・ごみ箱）は、Windows でだけ確かめるテストに分ける
- GPUI の画面は、最初は `server::dispatch` を同じプロセスの中で呼ぶ（JSON のまま。HTTP は通さない）。あとで型のある操作に置き換える
  - 進み具合：全部の画面を置き換えた（画面から道順を呼ぶ `Api::call` と、道順で裏の処理を始める `job::start` は消した。Edge のブックマークを戻す別プロセスの状態（`BackupsView` の `restore`。別プロセスが `restore-status.json` に書く）は JSON のままだったが、あとで戻す処理を裏の処理（`JobId<Restored>`）にしてなくした（[restore-in-process-design.md](restore-in-process-design.md)）。裏の処理の結果（`JobView` の `result`）も最初は JSON のままだったが、あとで型を付けた：処理を始める操作は `JobId<R>` を返し、画面は `job::start_with` で R（`Collected`・`CoverResult`・`AsHandoff`・`Imported`・`Checked`・`BulkPreview`・`RenameCollected`・`RenameSearched`・`TitlesFetched`・`DedupeCollected`・`DedupeDeleted`）として読む。`result` は HTTP のため JSON で持ち、後始末は R を `into_value` で JSON にする。名前がちがえば、画面は黙って 0 にせず「読めませんでした」と出す）。型のある操作は `server::run`（`dispatch` と同じ守り：1 つずつ順に動かす・終わった処理の後始末・終わる途中は変える操作を断る・バグを記録に書く）で呼ぶ。HTTP の道順は、はじめは JSON を読んで同じ関数を呼んでいたが、あとで拡張機能と 2 つ目の起動が使う 3 本のほかはなくした（テストも型のある操作で確かめる。[http-three-paths-design.md](http-three-paths-design.md)）。済み：設定（設定・ブラウザのブックマーク・ブックマークのフォルダ）、新しい版の知らせ、選ぶ窓、ライブラリ（一覧は `LibraryView`、起動は `Launch`）、フォルダを開く、裏の処理の様子とやめる（`JobView`。始めるのは各画面の型のある操作で、`job::start_with` に渡す）、更新（一覧は `UpdatesView`、下見は `NamePreview`・`NewVersionPreview`、取り込みは `NewVersion`＋`ImportChoice`、戻すは `Undone`）、セーブの退避先を開く、照らし合わせ（一覧は `CheckView`、ブックマークを書き換えた結果は `WriteResult`、拡張機能の手順は `op_open`・`op_done`）、ブックマーク（`BackupsView`・`BulkAdd`・`MovePreview`・`Restored`）、フォルダ名（`RenameView`・`CodeSet`・`Applied`）、重なった作品（`DedupeView`・`DedupeDelete`）、合図（`Pong`）
- 選ぶ窓・知らせの窓・ショートカットは今の COM のものを使う（rfd にしない）
- `web/` を消すときは、`find_app_root` の目印（今は `web/index.html`）を変える

## 段（PR ごと）

どの段も、組み立てとテストが通り、今までどおり使える状態で終える。

| 段 | すること | 終わったとき |
|---|---|---|
| 0 | この設計書を置く（済み・#52） | — |
| 1 | Workspace の形にする（今のクレートを `crates/bin` へ。動きは変えない）（済み。依存の版は根の `[workspace.dependencies]` にまとめた） | 今の CI がそのまま通る |
| 2 | 試作（`crates/spike-gpui`。ふだんの members に入れない）。下の合格ラインを確かめ、結果をこの設計書に書く（済み・#54。合格で GPUI に進む） | GPUI に進むか B 案かが決まる |
| 3 | `platform` を切り出す（cfg と trait、target ごとの依存、ureq の TLS を分ける）（済み。winsys.rs と shell.rs の OS の所を `crates/platform` の `sys`・`ui` に移した。trait は `MetadataAttrs`・`HideWindow` の 2 つだけで、ほかは同じ名前と形の関数。Ubuntu の `linux` ジョブで、Workspace 全体の clippy と platform のテストを回す） | Windows の動きは同じ |
| 4 | `core`・`net` を切り出し、Ubuntu のジョブ `core` を足す（最初は必須にしない）（済み。check.rs は全部が道順なので bin に残し、identify は中身なので core に入れた。settings・library・updates は App を使う所だけ bin の同じ名前のファイルに残し、`pub use ludifolio_core::…::*` で今までどおり呼べるようにした。クレートの名前は標準の `core` と重ならないよう `ludifolio_core`。`ApiError` と乱数（`ids`）も core に移した。Ubuntu では別のジョブにせず、`linux` ジョブで core と net のテストも回す。Windows の答えに頼るテスト 10 件（パスの区切り `\`・大文字小文字を区別しないファイルシステム・ごみ箱・`CompareStringEx` の並び）は、Linux では理由つきで ignore にした） | Linux で中身のテストが通る |
| 5 | `app` と `http` を分ける（済み。bin のモジュールを `crates/app`（クレート名 `ludifolio_app`）に移し、axum の受け口と headers.rs を `crates/http`（`ludifolio_http`。axum が使う `http` と名前が重ならないように）に移した。待ち受けの間の見張り（合図が途絶えたら終わる・終わる前に書く・区切りまで待つ）は app の `watch.rs` にし、http はそれを 200 ミリ秒ごとに呼ぶだけ。bin は起動と `-Restore`（restore.rs）だけ） | — |
| 6 | Pester を Rust のテストへ移す（ファイルごとに PR。各 PR に 1 対 1 の対応表）。shard を減らし、ルールセットの必須チェックを直す（済み。#58 からの 9 本。最後の PR で Pester の 4 つのジョブを `pester` 1 つにし、ルールセットの必須のチェックを `js`・`build`・`rust`・`pester` にした。Linux では Windows の答えに頼るテスト（パスの区切り `\`・名前付き Mutex・プロセスの見張りなど）を理由つきで ignore にした。そのあと、サーバーのパスの区切りを OS に合わせた（`ludifolio_core::pathsep::SEP`。Windows は今までどおり `\`）。ほかの OS の起動の Mutex は一時フォルダのファイルの鍵にした（Rust 1.89 から。最低の版を 1.89 に上げた）。これで Linux でも HTTP と exe のテストの多くが回る。残る ignore はごみ箱・遊んでいる作り物の見張りなど。移した先：owned-repo を `crates/core/tests/repo_files.rs` へ（Linux でも回る）。owned-web-server を、exe を動かすもの（起動・二重起動・終了・起動し直し・本物の HTTP の頭）は `crates/bin/tests/server.rs` へ、HTTP の振る舞いだけのもの（設定・照らし合わせなど）は `crates/app/tests/server_api.rs` へ分けて移した。bookmarks を `crates/app/tests/bookmark_api.rs` へ（名前に Bookmarks を使うと、Windows の git では .gitignore の `Bookmarks*` に当たる。Edge のブックマークを別プロセスで戻すものは exe そのものを動かすので、owned-restore と一緒に `crates/bin/tests/restore.rs` へ。bin のテストは cargo が組み立てた exe を起動し、HTTP は std の TcpStream で送る）、library を `crates/app/tests/library.rs` へ、import を `import.rs` へ、folders を `folders.rs` へ、playtime を `playtime.rs` へ（遊んだ時間・終わり方は、exe と同じ見張りをテストの中のスレッドで回す `Srv::start_watching`）。exe を起動せず、App を作って `dispatch` を直接呼ぶ。Describe 1 つを `#[test]` 1 つにし、It は `// It:` の区切りで順に書く。共通の部品は `crates/app/tests/common/mod.rs`） | Pester は owned-start と PS の構文だけ |
| 7 | （GPUI のとき）画面を 1 つずつ：設定 → ライブラリ → 更新 → 照らし合わせ → フォルダ名 → 重なった作品 → ブックマーク。Web 版も使えるまま（進み具合：`crates/gui` を作り、設定を移した（段 7-1）。ライブラリを移した（段 7-2。一覧は見えている所だけを描く `uniform_list` で、300 件ずつの「もっと見る」はなし。行の高さをそろえるため、印・メモの欄と exe の選ぶ欄は一覧の上に出す。まだ移していない画面へのリンクは、Web 版を `#token=…&go=/画面` で開く）。更新を移した（段 7-3。AS のページは Edge で開き（AS Patch Finder は Edge の拡張機能）、TSV は選ぶ窓で選ぶ。一覧は全部描く。裏の処理の進み具合と「やめる」は `job.rs` にまとめ、ライブラリと使い分ける。メニューで開くたびに読み直す）。照らし合わせを移した（段 7-4。ブックマークを書き換える流れ（拡張機能の入れ方・Edge で「実行する」までの手順）は `bookmark_ops.rs` にまとめ、ブックマークの画面でも使う。確かめる欄と書き換えの途中の欄は、画面の下の「消す」の帯の所に出す。持っていない作品を AS で検索するときは、作品名をいつもクリップボードに入れ、AS は Edge で開く。一覧は Web 版と同じく 300 件ずつ）。フォルダ名を移した（段 7-5。番号の候補は、行の「選ぶ・入れる…」で開く欄にボタンで並べる。検索するか・作品名を取るか・名前を変えるか・戻すかを確かめる欄は、画面の下に出す。集めたらすぐ一覧を出してから確かめる）。重なった作品を移した（段 7-6。セーブをどうするか・ごみ箱が使えないものも消すかを確かめる欄は、画面の下の「消す」の帯の所に出す。ライブラリ・更新から番号付きで開くと、その組だけを出す。メニューから開くと全部を出す）。ブックマークを移した（段 7-7。これで Web 版の画面を全部移した。書き込み先・戻し先はボタンで選び、「ファイルから読み込む」は Windows の選ぶ窓で選ぶ。確かめる欄と書き換えの途中の欄は画面の下に出す）。GPUI は組み立てが重いので、exe の機能 `gui` にして、ふだんの組み立て・テスト（`default-members`）には入れない。`--features gui` の exe を `-Gui` で起動すると GPUI の窓が開く。待ち受けは別のスレッドでそのまま動き、窓は 5 秒ごとに `/api/ping` を送る。窓を閉じると合図が止まり、Web 版の窓を閉じたときと同じく終わる。CI は Windows の `gui` ジョブ（必須でない・キャッシュを分ける）。Linux の clippy では `ludifolio-gui` を外す） | 両方使える |
| 8 | （GPUI のとき）GPUI を標準にし、HTTP を as-results と show だけにし、`web/` を消す。README・ZIP・node のテストを直す。PR は 3 つ：8-1 GPUI を標準に → 8-2 HTTP をしぼる → 8-3 `web/` を消す。HTTP に残すのは as-results（拡張機能が使う）・show・ping（`-NoBrowser` のテストが使う）の 3 本（拡張機能の `/api/product/maniax/fetchRevision` は DLsite の URL で、Ludifolio のものではなかった）（進み具合：GPUI を標準にした（段 8-1。exe の機能 `gui` と `-Gui` をなくし、`ludifolio-gui` は bin の Windows だけの依存にした。`default-members` もなくした。引数なしで GPUI の窓を開き、閉じたらすぐ終わる（「終了」と同じ。処理の途中なら区切りまで待ち、遊んでいる途中のものはそこまで記録する）。2 つ目の起動は、動いているほうに `POST /api/show` を送り（先に `AllowSetForegroundWindow`）、窓が前に出る。「Web 版を開く」はなくした。CI の `gui` ジョブはなくし、必須の `build`・`rust` で GPUI も組み立てる）。HTTP をしぼった（段 8-2。http の受け口で、3 本のほかは 404 にする。exe を起動するテスト（`crates/bin/tests`。バックアップから戻すのは exe が自分を `-Restore` で起動するので、app のテストへは移せない）は、テスト用の引数 `-TestApi` で全部の道順を HTTP で受けて、今までどおり回す。`-TestApi` なしで 3 本だけ受けることもテストする。あとで戻す処理を同じプロセスの中にし（[restore-in-process-design.md](restore-in-process-design.md)）、`-TestApi` とテストのためだけの道順をなくした（[http-three-paths-design.md](http-three-paths-design.md)）。画面のファイル・表紙を返す所は、`web/` と一緒に段 8-3 で消す）。`web/` を消した（段 8-3。dispatch の画面のファイル・表紙を返す所（`static_file`・304 の判定・種類）と、node の Web 版のテスト（`tests/web-*.test.js`）を消した。表紙は GPUI が `resolve_cover_file` で置き場のファイルにたどる。合言葉は `/api/` の外にも要る。exe は `edge-extension/manifest.json` を目印に置き場を探す。ZIP は `git archive` なので、`web/` は自然に入らなくなる）） | 終わり |

B 案のときは 3〜6 だけをして、7・8 はしない。

### 試作（段 2）の合格ライン

- IME（Microsoft IME と Google 日本語入力）：変換中の表示・確定・Esc で取り消し・フォーカスを移したあとに変換中の文字が残らない・候補の窓が入力欄のそばに出る
- 日本語の字体（Yu Gothic UI・Meiryo）で、記号や難しい漢字が抜けない
- 1,000 行の表がなめらかにスクロールする。`covers/` の表紙 500 枚（jpg・png・webp）を出せる
- Windows で組み立てて起動でき、窓を持たない exe のまま
- Hyper-V の VM とリモートデスクトップで動き、CPU の使い方が許せる（GPU がないと WARP になり重い）
- exe の大きさと、CI でまっさらから組み立てる時間を計り、許せる

### 試作（段 2）の結果

試作は `server/crates/spike-gpui`（自分だけの Workspace。サーバーの組み立てと `Cargo.lock` には混ざらない。段 8 の後に、計る CI の `spike-gpui.yml` といっしょに消した。git の履歴にある）。gpui-kit 0.13.0（gpui-pre 0.3.16 と gpui-component 0.13.0 をまとめたもの）を使った。
入力欄 2 つ・字体の見本・1,000 行の一覧・表紙の格子を 1 つの窓に入れ、`--bench <json>` を付けると一覧と表紙を自動でスクロールして計る。
手元の PC（20 コア、GPU あり）で 2026-12-13 に計った。表紙は作り物 500 枚（jpg 200・png 150・webp 150、560x420）。

| 合格ライン | 結果 | 判定 |
|---|---|---|
| 字体（Yu Gothic UI・Meiryo） | 髙・﨑・𠮷・𩸽・鷗・①・ⅰ・㈱・㌔・〜・ゕ・🎮 などに欠けた字（□）はない。絵文字は色付き | 合格 |
| 1,000 行の一覧 | 1 行ずつ毎回描き直しても毎秒約 60 回（画面の更新に合わせた上限）。ただし、一覧を初めて流した直後に 1 回、115〜157 ms 止まった（初めて出す字を作る時間と思われる） | 合格（気をつける点あり） |
| 表紙 500 枚 | jpg・png・webp とも出た。流しても毎秒約 60 回、いちばん長い間は約 25 ms | 合格 |
| 起動 | 窓が出て最初に描くまで 0.34〜0.42 秒 | 合格 |
| 窓を持たない exe | `windows_subsystem = "windows"` で組み立て・起動できた | 合格 |
| CPU・メモリ | 何もしていないとき：1 コアの約 1%、63 MB。毎回描き直し続けるとき：1 コアの約 65% | 合格 |
| exe の大きさ | 26.9 MB（strip のみ、LTO なし）。今のサーバーは 6.3 MB（LTO あり） | 合格（この大きさでよい） |
| まっさらからの組み立て | 手元で約 3 分、CI（windows-latest、キャッシュなし）で 596 秒（約 10 分。exe は 25.6 MB、窓を持たない exe）。依存は約 500 クレート。今のサーバーは約 1 分 | 合格（CI はキャッシュが前提。下を見る） |
| IME（Microsoft IME・Google 日本語入力） | 下の手順で手で確かめ、問題なし | 合格 |
| Hyper-V の VM・リモートデスクトップ（WARP） | リモートデスクトップで、少し遅くなるが問題なし | 合格 |

判定：**合格（Go）**。気をつける点として、初めて出す字が多いときの一瞬の止まり、gpui-kit の版を上げると壊れやすいこと（`=0.13.0` で固定して、上げるときは別の PR にする）を段 7 で見る。CI では GPUI の組み立てがキャッシュなしだと約 10 分かかるので、段 7 で `gui` を CI に入れるときは rust-cache を必ず使い、release.yml（キャッシュなし・LTO あり）は 15 分以上かかるつもりでいる。

手で確かめた手順：

1. `cargo build --release --manifest-path server\crates\spike-gpui\Cargo.toml` で組み立て、`server\crates\spike-gpui\target\release\spike-gpui.exe --covers <表紙のフォルダ>` で開く
2. IME（Microsoft IME と Google 日本語入力のそれぞれ）：左の入力欄で「かくにん」と打って、変換中に下線が出る・候補の窓が入力欄のそばに出る・Enter で確定して「確定した文字」に出る。もう 1 回打って Esc で取り消せる。変換中のままメモの欄をクリックして、左の欄に変換中の文字が残らない
3. VM とリモートデスクトップ：同じ exe を開き、「自動スクロール」を押して、窓の下の「描き直し」の数とタスクマネージャーの CPU を見る

調べた時点で分かっていた危なさ：gpui-component は Zed の gpui ではなく派生版の gpui-pre を追う（版を上げると大きく壊れることがある）。Windows の IME で、フォーカスを外したときに取り消せない・候補の窓が重なる、という報告が残っている。画面の文字を自由に選んでコピーできない。読み上げの対応が弱い。

## テストの行き先

| 行き先 | 中身 |
|---|---|
| Linux（Rust） | core の単体テスト、Pester の HTTP の振る舞いの大半（作り物の DLsite と一時フォルダで、操作を直接呼ぶ）、owned-repo |
| Windows（Rust の結合テスト、`cfg(windows)`） | 二重起動・Mutex・port がふさがっている、`-Restore` の待つ・やめる・番号の使い回し、遊んだ時間（本物のプロセス）、CP932・OEM、並び、短い名前、ごみ箱、つなぎ（ジャンクション）、開けないフォルダ（icacls）、ショートカット、PE のサブシステム |
| Pester | なし（最後に残した owned-start は、git で入れた人の起動 `Ludifolio.bat`・`owned-start.ps1` ごと消した。最後の PowerShell の片付けも Node の `tools/clean.js` にし、`*.ps1` はもうない（`repo_files.rs` が見る）） |
| node（Linux） | 拡張機能のテストと Biome（そのまま。拡張機能のテストは、あとで WXT 移行の段 2 で Vitest にした）。`web/` のテストは段 8-3 で `web/` と一緒に消した |

## CI

移す前は、ジョブを `core`・`repo`・`win-build`・`win-test`・`gui-linux` に組み替える案だった。実際には、今までのジョブの名前のまま中身を移し、組み替えはしなかった（Windows のランナーも無料なので、組み替えても得るものが少ない）。今の形（`.github/workflows/ci.yml`）：

| ジョブ | ランナー | 中身 | 必須 |
|---|---|---|---|
| `changes` | ubuntu | 変わったのが文書だけかを見分ける（文書だけなら `build`・`linux` を飛ばし、`rust` は repo_files だけ） | — |
| `js` | ubuntu | 拡張機能のテスト（node）・Biome・構文 | ○ |
| `build` | windows | release（LTO なし）で組み立て（GPUI を含む）、PE のサブシステム、ライセンスの一覧（cargo about） | ○ |
| `rust` | windows | fmt・clippy・`cargo test`（サーバーのテストは全部ここ） | ○ |
| ~~`pester`~~ | — | なくした（owned-start の Pester 3.4 と `*.ps1` の BOM・構文を見ていた。起動 `owned-start.ps1` を消したので、BOM は `repo_files.rs`、構文は `rust` へ。そのあと片付けを Node の `tools/clean.js` にして、ps1 ごとなくした） | — |
| `linux` | ubuntu | gui を除く Workspace の clippy、platform・core・net のテスト、app の HTTP のテストと exe を起動するテスト（`CARGO_INCREMENTAL=0`）。Windows の答えに頼るテスト（ごみ箱・並び・プロセスの見張り・大文字小文字を区別しないファイルシステム）は理由つきで ignore | ○（あとから足した） |

- 配る exe は今と同じく `release.yml` で `profile.dist`（LTO・`codegen-units = 1`、キャッシュなし）
- CI では `debug = "line-tables-only"` でキャッシュを小さくする
- 必須チェックの名前が変わる段では、同じ PR でルールセットも直す
