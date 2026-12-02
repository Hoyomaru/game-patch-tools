# 所持チェック Web の画面 段階 4（WinForms 版を外す） Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** WinForms 版（owned-gui.ps1）を外し、`所持チェック.bat` で Web の画面が開くようにする。その前に、Web の画面でできなかった「Edge のブックマークをバックアップから戻す」をできるようにし、起動の失敗が見えるようにする。

**Architecture:** Edge のブックマークを戻すときは、サーバーが別の PowerShell（`owned-restore.ps1`、窓なし）を起動して終わる。その別プロセスが Edge（msedge）が全部終わるのを待ち（既定 10 分）、戻す前の分をバックアップしてからコピーし、結果を `restore-status.json` に書いて、知らせの窓を出す。サーバーは状態を `GET /api/backups` の `restore` で返し、待っている間は `POST /api/backups/restore-cancel` でやめられる。起動の失敗は `trap` で拾い、`owned-web-error.log` に書いて知らせの窓を出す。

**Tech Stack:** PowerShell 5.1（HttpListener・WinForms の MessageBox だけ）、ES modules（ビルドなし）、Pester 3.4、node --test。

**Spec:** `docs/superpowers/specs/2026-12-02-owned-web-ui-design.md`（段階 4：「全部移ったら、WinForms 版（owned-gui.ps1）と、それだけが使う部分を外す。所持チェック.bat を新しい画面に向ける」）

## Global Constraints

- .ps1 は UTF-8（BOM 付き）・CRLF。CI が全部の .ps1 の BOM と構文（Windows PowerShell 5.1）を調べる
- 設定ファイル名 `owned-gui-settings.json` は変えない（今の設定をそのまま使う）
- テストの作品名・パスは架空のものだけ
- 画面の言葉はやさしい日本語（「〜します」「〜してください」）。専門用語を避ける
- `check-owned.ps1`（コマンド版）は残す

## Review Focus

1. Edge がずっと裏で動き続ける（スタートアップ ブースト等）→ 10 分で「戻していません」と知らせ、ファイルは変えない（Task 1 のテスト「時間切れ」）
2. 待っている間にもう一度「戻す」を押す → 2 つ目の別プロセスを起動せず断る（Task 2 のテスト）
3. 待っている間に「やめる」→ 別プロセスを止め、ファイルは変えない（Task 2 のテスト）
4. 別プロセスが途中で落ちた（状態が waiting のまま、pid がもういない）→ 画面には「途中で止まりました」と出し、次の「戻す」は受ける（Task 2 のテスト）
5. 起動できない（port が全部ふさがっている等）→ 窓なし起動でも、ログと知らせが出る（Task 3 のテスト）

---

### Task 1: 戻す別プロセス（owned-restore.ps1）

**Files:**
- Create: `owned-restore.ps1`
- Test: `tests/owned-restore.Tests.ps1`

**Interfaces:**
- Produces: `owned-restore.ps1 -Source <backup> -Target <Bookmarks> -BackupDir <dir> -StatusPath <json> [-WaitProcess msedge] [-TimeoutSeconds 600] [-NoUI]`
  - 状態ファイル（UTF-8 JSON）: `{ state: 'waiting'|'done'|'timeout'|'failed'|'cancelled', pid, source, target, before, at, message }`。起動したら `waiting`（pid 付き）を書き、終わりに上書きする
  - `-WaitProcess ''` なら待たずにすぐ戻す（テスト・サーバーの `-SkipBrowserCheck` 用）
  - 待ち方：1 秒ごとに `Get-Process -Name $WaitProcess`。いなくなったら 2 秒おいてもう一度確かめ、いなければ戻す
  - 戻す：dot-source した owned-core.ps1 の `Backup-BookmarksFile $Target $BackupDir 'before-restore'` のあと `Copy-Item -Force`
  - `-NoUI` でなければ、終わりに MessageBox（done：「Edge のブックマークを戻しました。Edge を起動して確かめてください。」、timeout：「10 分たっても Edge が終わらなかったので、戻していません。」、failed：理由）

- [ ] Step 1: テストを書く（`Describe 'Edge のブックマークを戻す別プロセス'`）
  - `It '待つものがなければすぐ戻し、戻す前の分も残す'`：`-WaitProcess ''` で実行 → 状態 `done`、Target がバックアップと同じ中身、`Bookmarks-before-restore-*` が 1 つ、状態の `before` がその名前
  - `It '待つプロセスが終わらなければ時間切れで、ファイルは変えない'`：`ping -n 30 127.0.0.1` を窓なしで起動し、`-WaitProcess PING -TimeoutSeconds 2` → 状態 `timeout`、Target は元のまま
  - `It '待つプロセスが終わったら戻す'`：`ping -n 3` を起動し `-WaitProcess PING -TimeoutSeconds 20` → 状態 `done`
  - `It 'バックアップがなければ failed で理由'`
- [ ] Step 2: 動かして失敗を見る：`powershell -NoProfile -Command "Invoke-Pester -Script tests/owned-restore.Tests.ps1"` → スクリプトがないので FAIL
- [ ] Step 3: `owned-restore.ps1` を書く
- [ ] Step 4: 通るのを見る
- [ ] Step 5: Commit「Edge のブックマークを、Edge が終わるのを待って戻す別プロセス」

### Task 2: サーバーと画面から Edge のブックマークを戻す

**Files:**
- Modify: `owned-web-tools.ps1`（`/api/backups`・`/api/backups/restore`、新しく `/api/backups/restore-cancel`）
- Modify: `web/pages/bookmarks.js`
- Test: `tests/owned-web-server.Tests.ps1`（段階 3 の「Edge のブックマークは、この画面では戻せない」テストを置き換える）

**Interfaces:**
- Consumes: Task 1 の `owned-restore.ps1` と状態ファイル
- Produces:
  - `$RestoreStatusPath = Join-Path $DataDir 'restore-status.json'`
  - `POST /api/backups/restore`（Edge の Bookmarks・同期オフ）→ `{ kind: 'edgeWaiting', file, timeoutMinutes: 10 }`。`Start-Process powershell.exe -WindowStyle Hidden` で別プロセスを起動（`-WaitProcess` は `$SkipBrowserCheck` なら `''`、そうでなければ `msedge`）。起動前に状態ファイルへ `waiting` を書く
  - 状態が `waiting` で pid が生きていれば、2 つ目は 400「Edge のブックマークを戻す準備をしています…」
  - `GET /api/backups` に `restore`：状態ファイルの中身（なければ null）。`waiting` で pid がいなければ `state='failed'`・`message='戻す処理が途中で止まりました。'` として返す
  - `POST /api/backups/restore-cancel` → `waiting` で pid が生きていれば `Stop-Process`、状態を `cancelled` に。`{ ok: true }`
  - 画面：`edgeWaiting` を受けたら、バックアップの欄に「待っています」の欄（Edge を全部閉じると戻すこと、この画面も閉じること、タスクトレイ・スタートアップ ブーストのこと、10 分でやめること、「やめる」ボタン）。`restore` が done/timeout/failed/cancelled なら、その結果を 1 行出す（at の日時つき）

- [ ] Step 1: テストを書く（Describe 'バックアップから戻す：Edge' を、Edge 形のパス `$data\Microsoft\Edge\User Data\Default\Bookmarks` で、`-SkipBrowserCheck` のサーバーに）
  - `It 'Edge のブックマークは、別プロセスで戻し、状態が done になる'`：restore → `kind='edgeWaiting'`、`GET /api/backups` の `restore.state` が 10 秒以内に `done`、Target がバックアップと同じ
  - `It '待っている途中なら 2 つ目は断る'`：状態ファイルに `waiting` と、いま生きている pid（`ping -n 30` のもの）を書いてから restore → 400
  - `It 'やめると、待っている別プロセスを止めて cancelled'`：上の状態で restore-cancel → ping のプロセスが終わり、`restore.state='cancelled'`
  - `It '別プロセスがいなくなっていたら failed と出し、次の戻すは受ける'`：`waiting` と存在しない pid → `restore.state='failed'`、restore が `edgeWaiting`
- [ ] Step 2: 失敗を見る
- [ ] Step 3: サーバーを書く
- [ ] Step 4: 通るのを見る
- [ ] Step 5: 画面（bookmarks.js）を書き、架空のデータで画面から押して確かめる
- [ ] Step 6: Commit「Edge のブックマークも Web の画面から戻せるようにする」

### Task 3: 起動の失敗を見えるようにする・画面の読み込みの失敗を出す

**Files:**
- Modify: `owned-web.ps1`（先頭近くに `trap`）
- Modify: `web/app.js`（`route()` の失敗を画面に出す）
- Test: `tests/owned-web-server.Tests.ps1`

**Interfaces:**
- Produces: 起動の失敗は `<DataDir>\owned-web-error.log`（日時と文言を追記）に書き、`-NoBrowser` でなければ MessageBox「所持チェックを起動できませんでした。…（ログ：owned-web-error.log）」。終了コード 1

- [ ] Step 1: テストを書く：`It 'port がふさがっていれば、ログに理由を書いて 1 で終わる'`：テスト側で HttpListener を `http://127.0.0.1:18760/` で開き、`-Port 18760 -NoBrowser` でサーバーを起動 → 終了コード 1、`owned-web-error.log` に「port」
- [ ] Step 2: 失敗を見る（ログができない）
- [ ] Step 3: `trap` を書く。`route()` は try/catch で、失敗したら `#page` に「この画面を開けませんでした：理由」を出す
- [ ] Step 4: 通るのを見る
- [ ] Step 5: Commit「起動できなかったときにログと知らせを出す」

### Task 4: WinForms 版を外す

**Files:**
- Delete: `owned-gui.ps1`、`所持チェック（新しい画面）.bat`
- Modify: `所持チェック.bat`（`owned-web.ps1` を起動）、`owned-core.ps1`（GUI だけが使う `Clear-OwnedLink` を消す）、`owned-web.ps1`・`owned-web-routes.ps1`・`web/pages/settings.js`・`web/app.js`・`check-owned.ps1` の文言とコメント（「新しい画面.bat」「WinForms 版」「owned-gui」）、`README.md`
- Test: `tests/owned-launcher.Tests.ps1`

- [ ] Step 1: テストを書く
  - `It '所持チェック.bat は owned-web.ps1 を起動する'`
  - `It 'owned-gui.ps1 を参照するファイルがない'`：docs 以外の *.ps1・*.bat・*.js・*.md・*.html に `owned-gui.ps1` と `新しい画面）.bat` がない
- [ ] Step 2: 失敗を見る
- [ ] Step 3: 消す・向け直す・文言を直す。README は「使い方」を Web の画面の説明に書き直す（①〜④ のボタンの説明、ダイアログの説明、「新しい画面（試し中）」の節をなくし、画面ごとの節にする。拡張機能の入れ方、同期がオンの Edge、Edge を戻すときのことを入れる）
- [ ] Step 4: Pester と node のテストが全部通るのを見る
- [ ] Step 5: Commit「WinForms 版を外し、所持チェック.bat で Web の画面を開く」
