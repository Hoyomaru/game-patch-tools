# 所持チェックの Web の画面 段階 2（照らし合わせ・ブックマークを消す・持っていない作品を AS で検索） Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** WinForms 版の「① ② ③ チェック開始」と「④ チェックした作品をブックマークから消す」「持っていない作品を AS で検索」「右クリックで対応を覚える」を、Web の画面の「照らし合わせ」に移す。

**Architecture:** 段階 1 のサーバー（`owned-web.ps1`・`owned-web-routes.ps1`・`owned-jobs.ps1`）に道順を足す。照らし合わせは裏の処理で行い、結果と手元の候補はサーバーのメモリに持つ（起動し直したら照らし合わせ直す）。消す操作は、Edge のブックマークは拡張機能（今の `New-BookmarkOpUrls` の URL を Edge で開き、ページの「実行する」）、それ以外で同期がオフのものはファイルを直接書き換える（今の `Remove-BookmarksByCode`）。

**Tech Stack:** 段階 1 と同じ（PowerShell 5.1・HttpListener・runspace・素の HTML/CSS/JS・Pester 3.4・node --test）

**Spec:** `docs/superpowers/specs/2026-12-02-owned-web-ui-design.md`（「照らし合わせ」「ブックマークの書き換え」）。段階 1 の計画 `docs/superpowers/plans/2026-12-02-owned-web-ui-stage1.md` の Global Constraints をそのまま引き継ぐ

## Global Constraints

- 段階 1 の Global Constraints すべて
- 消す前に、毎回ブックマークのバックアップを取る（今の `Backup-BookmarksFile`・`Remove-BookmarksByCode` のとおり）
- Edge のブックマークは、同期のオン・オフにかかわらず拡張機能で書き換える。Edge 以外で同期がオンのものは書き換えずに知らせる。Edge 以外で同期がオフのものは、そのブラウザが起動していなければ直接書き換える
- 「たぶん持っている」を消すときは、その候補で合っていると覚える（`Set-OwnedLink … $true`）
- 確認はページの中の確認の欄で、何を・どこから・バックアップを取ることを書く（メッセージボックスは使わない）
- 消すのは、① で選んだブックマークのフォルダの中だけ（選んでいなければ全体）
- 結果のレポート（`owned-report.html`）は作らない（画面が代わりになる）
- 段階 2 のあいだも `所持チェック.bat` は WinForms 版のまま

## Review Focus

1. 照らし合わせのあと、ゲームフォルダの名前が変わった（更新の画面で版を直した）→ 消したあとの照らし合わせ直しは前回の候補を使うので、版を直したら候補を捨てる。Task 1 にテスト
2. 消す途中で拡張機能の「実行する」を押さなかった・Edge が書き出さなかった → 「変わっていません」と出し、照らし合わせ直しても消したことにならない。Task 2 にテスト
3. 気になるリストにエクスポートしたファイル（Session Buddy など）しかない → 消せないことを、理由つきで知らせる。Task 2 にテスト
4. 表示の絞り込みで見えていない作品にチェックが付いている → 確認の欄に「表示していない N 作品を含む」と出す。Task 4 で確かめる
5. 照らし合わせの途中で「やめる」→ 結果は前のまま。Task 1 にテスト

---

### Task 1: 照らし合わせの API

**Files:**
- Modify: `owned-web-routes.ps1`
- Test: `tests/owned-web-server.Tests.ps1`（架空の `Bookmarks` と架空のゲームフォルダを一時フォルダに作る）

**Interfaces:**
- Produces:
  - `POST /api/check/run` `{ reuse?: bool }` → job `check`。設定の気になるリスト・フォルダ・ゲームフォルダ・深さ・厳しさで `Read-Wishlist`・`Get-GameCandidates`（`reuse` で前回の候補があれば使う）・`Compare-Owned`。終わったら（JobFinisher）結果と候補をサーバーのメモリに置き、`{ wishCount, candCount, missingDirs }` を返す。気になるリストに作品がなければ失敗（「気になるリストの中に DLsite の作品URL（RJ番号入り）が見つかりませんでした。」＋フォルダを選んでいればそのフォルダ名）
  - `GET /api/check` → `{ ran: bool, ranAt, wishCount, candCount, missingDirs, rows: [ { code, title, url, status('owned'|'maybe'|'notowned'), score, how, confirmed, match, matchPath, near, nearPath, as: { found, version, url } | null, defaultDelete } ], bookmarkFolder, canDelete, deleteNote }`。`as` は `as-results.json` の結果に、その作品があれば。`defaultDelete` は `status -eq 'owned'`。`canDelete` は気になるリストに Bookmarks ファイルがあるか、`deleteNote` はないときの理由
  - `POST /api/check/link` `{ code, same: bool }` → その行の候補（`matchPath`、なければ `nearPath`）で `Set-OwnedLink`、保存して、前回の候補で照らし合わせ直した `GET /api/check` と同じ形を返す（同期で済ませる：候補はメモリにあるので速い）
  - 更新の画面の `POST /api/updates/rename`・`/undo` が成功したら、照らし合わせの候補をメモリから捨てる
- [ ] テスト：run → 架空の作品が owned / maybe / notowned に分かれる。reuse で同じ結果。link same → その作品が owned・confirmed。やめると前の結果のまま。版を直したあと reuse しても新しい名前で照らし合わせる
- [ ] 実装 → PASS → コミット `Web の画面：照らし合わせの API`

### Task 2: ブックマークを消す API

**Files:**
- Modify: `owned-web-routes.ps1`、`owned-web.ps1`（`-NoBrowser` のときは Edge を開かず URL だけ返す。テスト用の `-SkipBrowserCheck` でブラウザの起動確認を飛ばす）
- Test: `tests/owned-web-server.Tests.ps1`

**Interfaces:**
- Produces:
  - `POST /api/check/delete` `{ codes: [...] }` → 「たぶん」で `matchPath` があるものは合っていると覚える。気になるリストの Bookmarks ファイルごとに：
    - Edge（`Get-EdgeProfileDir` が空でない）→ 拡張機能の操作を作る：`{ kind: 'edge', id, file, folder, steps: N }`（`New-BookmarkOpUrls 'delete'`、`Backup-BookmarksFile` を 1 回）。設定の `ExtensionReady` が false なら `{ kind: 'needExtension', extensionDir }` を返して何もしない
    - Edge 以外で同期がオン → `{ kind: 'skipped', file, reason: <今の $SyncedOtherBrowserMsg> }`
    - Edge 以外で同期がオフ → `Get-RunningBrowser` が空なら `Remove-BookmarksByCode` で消して `{ kind: 'done', file, removed: N, backup }`、起動中なら `{ kind: 'browserRunning', file, browsers: [...] }`
  - 戻り値 `{ results: [...] }`
  - `POST /api/bookmark-ops/{id}/open` `{ step }` → そのステップの直前のファイルの更新日時を覚え、Edge で開く（`--profile-directory`）。`{ url }`
  - `POST /api/bookmark-ops/{id}/done` `{ step }` → `Wait-FileChanged`（最大 10 秒）。`{ changed: bool }`
  - `POST /api/settings` の `extensionReady` を受けるようにする（拡張機能を入れたと答えたとき）
- [ ] テスト：Edge 以外・同期オフの架空の Bookmarks から、選んだ RJ 番号だけが消え、バックアップができる。Edge の場所の架空の Bookmarks（`…\Microsoft\Edge\User Data\Default\Bookmarks` の形のパスを一時フォルダに作る）で、`ExtensionReady` が false なら needExtension、true なら edge の操作ができ、open が `#gpt-bookmarks=` の URL を返し、ファイルが変わらなければ done は changed false。エクスポートしたファイルだけのとき、`canDelete` が false で理由がある。「たぶん」を消すと owned-links.json に覚える
- [ ] 実装 → PASS → コミット `Web の画面：ブックマークを消す API（拡張機能・直接）`

### Task 3: 「照らし合わせ」の画面

**Files:**
- Create: `web/pages/check.js`
- Modify: `web/app.js`（メニューに「照らし合わせ」）、`web/index.html`、`web/app.css`、`web/lib/format.js`（`statusLabel`・`scoreWord`・`checkSummary`）
- Test: `tests/web-format.test.js`

画面（設計書「照らし合わせ」のとおり）：
- 上：使っている設定の 1 行（ブックマークのフォルダ・ゲームフォルダの数・判定の厳しさ）と「設定で変える」、主ボタン「照らし合わせる」、前回の日時
- 判定ごとの数の札（持っている・たぶん・持っていない）。押すと絞り込む（もう一度で解除）。作品名・RJ 番号の絞り込みの欄
- 一覧：判定の札（色つき）、作品名（DLsite へのリンク）、RJ 番号、手元の候補の名前（「いちばん近い」は見出し「いちばん近い候補」の列にまとめる）、似かた（`scoreWord`：1.0 →「一致」、0.85 以上 →「高い」、厳しさ以上 →「中」、それ未満 →「低い」）、AS の欄（結果があるときだけ：見つかった・最新の版）、消すチェック（右端。持っていないは出さない）
- 行を押すと真下に詳しい欄：手元の候補の場所（全部）・フォルダを開く・AS のスレッド・「この候補で合っている」「別の作品」（`/api/check/link`）
- 「持っていない作品を AS で検索」：押した時点で「RJ番号<TAB>作品名」の行をクリップボードへ（失敗しても続ける）、`https://www.anime-sharing.com/search/#apf-auto=<RJ番号,…>` を新しいタブで開き、帯で「上に出る『開始』を押してください。作品名でも探すときは…」を出す
- `format.js` のテスト：`statusLabel('maybe') === 'たぶん持っている'`、`scoreWord(1, 0.6) === '一致'`、`scoreWord(0.9, 0.6) === '高い'`、`scoreWord(0.7, 0.6) === '中'`、`scoreWord(0.45, 0.6) === '低い'`、`checkSummary(rows)` が判定ごとの数
- [ ] テスト → 実装 → 架空のデータで目で確かめる → コミット `Web の画面：照らし合わせ`

### Task 4: 消す流れの画面

**Files:**
- Modify: `web/pages/check.js`、`web/app.css`

- チェックがあるときだけ、一覧の下に帯「チェックした N 作品をブックマークから消す」（表示していない作品を含むなら「（表示していない M 作品を含む）」）
- 押すと、ページの中の確認の欄：何作品・うち「たぶん」が何作品（合っていると覚える）・対象（フォルダ「…」の中だけ／ブックマーク全体）・消す前にバックアップを取る。「消す」「やめる」
- 結果ごとに：
  - needExtension：拡張機能の入れ方（edge://extensions → 開発者モード → 展開して読み込み → `extensionDir`）と「入れました」（`extensionReady: true` を保存して、もう一度消す）
  - edge：ステップごとに「Edge で DLsite のページを開きました（i / N）。右下に出る内容を確かめて『実行する』を押し、結果が出たら『済んだ』を押してください」と「済んだ」「やめる」。済んだ → done → 変わっていなければ「書き換わっていません。『実行する』を押していなければ何も変わっていません」
  - done／skipped／browserRunning：結果を帯で（browserRunning は「そのブラウザを終了してから、もう一度消してください」）
- 終わったら `/api/check/run { reuse: true }` で照らし合わせ直し、チェックは判定が変わらなかった作品だけ残す
- [ ] 架空のデータ（Edge 以外・同期オフ）で、消す → 照らし合わせ直し、まで目で確かめる。Edge の流れは needExtension と edge の表示まで → コミット `Web の画面：ブックマークを消す`

### Task 5: README・通しの確認・push

- [ ] README の「新しい画面」の節に照らし合わせを足す
- [ ] 全部のテスト、本物の設定で照らし合わせ（消さない）、まとめての確認（別の担当）、指摘の直し、main に push、CI
