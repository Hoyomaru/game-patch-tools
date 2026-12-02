# 所持チェックの Web の画面 段階 1（サーバー・更新・設定・AS からの受け渡し） Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 所持チェックを、127.0.0.1 で動く PowerShell のサーバーと Edge で開く画面に移す最初の段階。「更新」と「設定」の 2 画面と、AS Patch Finder が結果を直接渡す仕組みを作る。

**Architecture:** `owned-web.ps1` が `HttpListener` で `web/` の静的ファイルと `/api` の JSON を返す。長い処理は `owned-jobs.ps1` の runspace で 1 つずつ回し、画面は進み具合を聞く。判定・処理は今の `owned-*.ps1` を dot-source して使う。純粋な判定（合言葉・Host・Origin・パス・状態ファイル）は `owned-web-core.ps1` に置き、Pester で確かめる。

**Tech Stack:** Windows PowerShell 5.1・`System.Net.HttpListener`・runspace・素の HTML/CSS/JS（ES モジュール、ビルドなし）・Tampermonkey ユーザースクリプト・Pester 3.4・`node --test`

**Spec:** `docs/superpowers/specs/2026-12-02-owned-web-ui-design.md`

## Global Constraints

- 実行は Windows PowerShell 5.1、追加のインストールなし。使うときに Node は要らない
- `.ps1` はすべて UTF-8（BOM 付き）・CRLF（CI が BOM を確かめる）。`.js`・`.html`・`.css` は UTF-8（BOM なし）
- 待ち受けは `http://127.0.0.1:<port>/` だけ。`Host` が `127.0.0.1:<port>` 以外の要求は断る
- `/api` はすべて起動ごとの合言葉（見出し `X-Owned-Token`）が要る。画面からの要求は `Origin` が `http://127.0.0.1:<port>` のものだけ受ける。AS Patch Finder からの `POST /api/as-results` は `Origin` を見ず、合言葉で受ける
- 画面のファイルは `web/` の中だけを返す
- 知らせ・確認はページの中。メッセージボックスは使わない（例外：サーバー側のフォルダ・ファイルを選ぶ窓）
- 設定は今の `owned-gui-settings.json`（`Sources`・`GameDirs`・`Depth`・`Threshold`・`BookmarkFolder`・`ExtensionReady`）を WinForms 版と共用。知らない項目は消さない
- 前回の AS の結果などは `as-results.json`（新しい、`.gitignore` に足す）
- ネットに送るものを増やさない。AS の検索ページに渡すのは今までどおり `#` より後ろ
- 文言は平易な日本語。作品名・パスはこの PC の中だけ。テストの作品名は架空
- 段階 1 のあいだ `所持チェック.bat` は WinForms 版のまま。新しい画面は `所持チェック（新しい画面）.bat`
- 段階 1 では、更新の詳しい欄の「古いほうを片付ける…」「新しいほうの名前をそろえる…」は出さない（段階 3 で足す）

## Review Focus

1. ゲームフォルダのドライブ（Z: など）がつながっていないまま「AS で更新を調べる」→ 止まらず、見つからないフォルダを画面の帯で知らせ、見つかった分で続ける（全部ないときは理由つきで失敗）。Task 6 にテスト
2. サーバーを起動し直したあとに AS Patch Finder から結果が届く（今回の起動では持っている作品を集めていない）→ `as-results.json` に残した持っている作品の一覧で一覧を作る。一覧もなければ結果だけ残し「手元を調べる」を促す。Task 6 にテスト
3. 版を直すとき、新しい名前のフォルダがもうある・元のフォルダがない → 変えずに、その行の中に理由を出す。Task 6 にテスト
4. 2 つ目を起動した → 2 つ目は待ち受けず、動いている方の画面を開いて終わる。Task 4 にテスト
5. AS Patch Finder が古い合言葉（サーバーを起動し直した前のもの）で送る → 403。AS Patch Finder は結果をパネルに残し「所持チェックに届きませんでした」と出す。Task 4・Task 10 にテスト

---

## ファイルの分け方

| ファイル | 役目 |
|---|---|
| `owned-core.ps1`（変更） | `ConvertFrom-ASRows` を足し、`Read-ASResults` はそれを使う |
| `owned-web-core.ps1`（新規） | 画面のない判定：合言葉、要求の確かめ、`web/` の中のパス、状態ファイル、パスがゲームフォルダの中か、更新の行を JSON 用に |
| `owned-jobs.ps1`（新規） | runspace で 1 つずつ回す裏の処理と、進み具合・やめる |
| `owned-web.ps1`（新規） | サーバー本体：待ち受け、道順（route）、二重起動の防止、合図、Edge を開く |
| `所持チェック（新しい画面）.bat`（新規） | 起動 |
| `web/index.html`・`web/app.css`・`web/app.js`（新規） | 骨組み・色（明るい／暗い）・API・メニュー・知らせ・進み具合・合図 |
| `web/lib/format.js`（新規） | 表示の形を作る純粋な関数（node でテスト） |
| `web/pages/updates.js`・`web/pages/settings.js`（新規） | 画面 |
| `as-patch-finder.user.js`（変更） | `apf-return` を読み、結果を送る |
| `tests/owned-asresults.Tests.ps1`・`tests/owned-web-core.Tests.ps1`・`tests/owned-jobs.Tests.ps1`・`tests/owned-web-server.Tests.ps1`（新規）、`tests/web-format.test.js`（新規）、`tests/as-patch-finder.test.js`（変更） | テスト |
| `.github/workflows/ci.yml`・`README.md`・`.gitignore`（変更） | |

---

### Task 1: AS の結果を「行の並び」からも作れるようにする

**Files:**
- Modify: `owned-core.ps1:338-368`
- Test: `tests/owned-asresults.Tests.ps1`

**Interfaces:**
- Produces: `ConvertFrom-ASRows([string[]]$Head, $Rows) -> hashtable`（`$Rows` は文字列の配列の配列。戻り値は今の `Read-ASResults` と同じ形：作品コード → `Found/Kind/Version/Url/Title/Mark/Cmp/LocalVer/Patch/Count`）。`Read-ASResults([string]$Path)` は変わらず、中で `ConvertFrom-ASRows` を呼ぶ

- [ ] **Step 1: 失敗するテストを書く**（`owned-updates.Tests.ps1` の `$TsvHead`・`New-TsvLine` と同じ形の行を使う）

```powershell
Describe 'ConvertFrom-ASRows' {
  It 'TSV ファイルから読んだものと同じ結果になる' {
    $p = Join-Path $TestDrive 'as.tsv'; Write-Tsv $p @((New-TsvLine 'RJ01234567' 'v1.10' 'v1.02' '新しい版あり'))
    $rows = @(,@((New-TsvLine 'RJ01234567' 'v1.10' 'v1.02' '新しい版あり') -split "`t"))
    $a = Read-ASResults $p; $b = ConvertFrom-ASRows ($TsvHead -split "`t") $rows
    ($b['RJ01234567'] | ConvertTo-Json) | Should Be ($a['RJ01234567'] | ConvertTo-Json)
  }
  It '必要な列がなければ止まる' { { ConvertFrom-ASRows @('作品コード') @() } | Should Throw '「種類」の列がありません' }
  It '見出しの BOM を外す' { (ConvertFrom-ASRows (@([char]0xFEFF + '作品コード') + ($TsvHead -split "`t" | Select-Object -Skip 1)) @()).Count | Should Be 0 }
}
```

- [ ] **Step 2: 失敗を確かめる**　`powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-asresults.Tests.ps1 -EnableExit"` → `ConvertFrom-ASRows` が見つからずに失敗
- [ ] **Step 3: 実装**　`Read-ASResults` の見出しの読み取りと行のループを `ConvertFrom-ASRows` に移し、`Read-ASResults` は空ファイルの確かめと行の分割だけにする
- [ ] **Step 4: 通るのを確かめる**　上のコマンドと `tests/owned-updates.Tests.ps1` → 全部 PASS
- [ ] **Step 5: コミット**　`AS の結果を行の並びからも作れるようにする（Web の画面で受け取るため）`

---

### Task 2: 画面のない判定（`owned-web-core.ps1`）

**Files:**
- Create: `owned-web-core.ps1`
- Test: `tests/owned-web-core.Tests.ps1`

**Interfaces:**
- Produces:
  - `New-WebToken() -> string`（32 バイトの乱数を URL で使える 16 進に）
  - `Test-WebRequest([string]$HostHeader, [string]$Origin, [string]$Token, [string]$Path, [string]$Method, [int]$Port, [string]$Expected) -> pscustomobject @{ Ok=[bool]; Status=[int]; Reason=[string] }`
  - `Resolve-WebFile([string]$WebRoot, [string]$UrlPath) -> string or $null`（`/` は `index.html`。`web/` の外・ないファイルは `$null`）
  - `Get-WebContentType([string]$Path) -> string`
  - `Read-WebState([string]$Path) -> pscustomobject` / `Save-WebState([string]$Path, $State)`（`as-results.json`。形：`@{ ReceivedAt; Head; Rows; Owned; OwnedAt; MissingDirs }`。ないとき・壊れているときは空の形を返し、壊れていれば `Save-BrokenCopy` で横に残す）
  - `Test-PathUnderDirs([string]$Path, [string[]]$Dirs) -> bool`（大文字小文字を区別しない。`..` を解いてから比べる）
  - `ConvertTo-UpdateDto($Row) -> hashtable`（`Get-UpdateRows` の 1 行を JSON 用に：`code,title,name,path,isArchive,localVer,folderVer,latest,url,fixed,suggested`。`suggested` は `ConvertTo-FolderVersionText $Row.Latest`）

- [ ] **Step 1: 失敗するテストを書く**

```powershell
Describe 'Test-WebRequest' {
  $t = 'abc123'
  It '画面からの API は Host・Origin・合言葉がそろえば通す' { (Test-WebRequest '127.0.0.1:8731' 'http://127.0.0.1:8731' $t '/api/state' 'GET' 8731 $t).Ok | Should Be $true }
  It 'Host が違えば 403（DNS rebinding）' { (Test-WebRequest 'evil.example:8731' '' $t '/api/state' 'GET' 8731 $t).Status | Should Be 403 }
  It 'localhost の Host も断る' { (Test-WebRequest 'localhost:8731' '' $t '/' 'GET' 8731 $t).Ok | Should Be $false }
  It '合言葉がない・違う API は 403' { (Test-WebRequest '127.0.0.1:8731' 'http://127.0.0.1:8731' 'zzz' '/api/state' 'GET' 8731 $t).Status | Should Be 403 }
  It 'ほかのサイトの Origin の API は 403' { (Test-WebRequest '127.0.0.1:8731' 'https://www.anime-sharing.com' $t '/api/state' 'GET' 8731 $t).Status | Should Be 403 }
  It 'AS からの結果は Origin を見ず合言葉で通す' { (Test-WebRequest '127.0.0.1:8731' 'https://www.anime-sharing.com' $t '/api/as-results' 'POST' 8731 $t).Ok | Should Be $true }
  It '静的ファイルは合言葉なしで通す' { (Test-WebRequest '127.0.0.1:8731' '' '' '/app.css' 'GET' 8731 $t).Ok | Should Be $true }
}
Describe 'Resolve-WebFile' {
  It '/ は index.html' { Resolve-WebFile $web '/' | Should Be (Join-Path $web 'index.html') }
  It '.. で外に出られない' { Resolve-WebFile $web '/../owned-core.ps1' | Should Be $null }
  It '%2e%2e でも外に出られない' { Resolve-WebFile $web '/%2e%2e/owned-core.ps1' | Should Be $null }
  It 'ないファイルは $null' { Resolve-WebFile $web '/nope.js' | Should Be $null }
}
Describe 'Test-PathUnderDirs' {
  It '中なら true・大文字小文字は区別しない' { Test-PathUnderDirs 'z:\GAME\架空の冒険2' @('Z:\game') | Should Be $true }
  It '名前が前方一致するだけの別フォルダは false' { Test-PathUnderDirs 'Z:\game2\x' @('Z:\game') | Should Be $false }
  It '.. で外に出るものは false' { Test-PathUnderDirs 'Z:\game\..\other' @('Z:\game') | Should Be $false }
}
Describe 'Read-WebState / Save-WebState' {
  It 'ないときは空の形' { (Read-WebState (Join-Path $TestDrive 'none.json')).Rows.Count | Should Be 0 }
  It '保存して読み戻せる（日本語のパス）' { <# Owned に 'Z:\ゲーム\架空の冒険2 v1.02' を入れて往復し、同じであること #> }
  It '壊れていれば横に残して空の形' { <# 'not json' を書いて読み、*.broken-* ができ、Rows が空 #> }
}
Describe 'ConvertTo-UpdateDto' { It '提案の版は v つきの形' { (ConvertTo-UpdateDto (New-Row -Latest '1.10')).suggested | Should Be 'v1.10' } }
```

（`$web` は `$TestDrive\web` に `index.html`・`app.css` を作ったもの。`New-Row` は `Get-UpdateRows` の行と同じ項目を持つ架空の行を作るテスト内の関数）

- [ ] **Step 2: 失敗を確かめる**　`Invoke-Pester -Script tests/owned-web-core.Tests.ps1` → 関数がなく失敗
- [ ] **Step 3: 実装**　静的ファイルの判定は「パスが `/api/` で始まらない GET」。パスの比較は `[IO.Path]::GetFullPath` で解いてから、末尾に `\` を付けて前方一致。URL の解読は `[Uri]::UnescapeDataString`
- [ ] **Step 4: 通るのを確かめる** → 全部 PASS
- [ ] **Step 5: コミット**　`Web の画面のための判定（合言葉・要求の確かめ・パス・状態ファイル）`

---

### Task 3: 裏の処理（`owned-jobs.ps1`）

**Files:**
- Create: `owned-jobs.ps1`
- Test: `tests/owned-jobs.Tests.ps1`

**Interfaces:**
- Produces:
  - `New-JobHost([string[]]$Scripts) -> object`（runspace を 1 つ作り、`$Scripts` を dot-source しておく。共有の同期ハッシュ表 `Jobs` を持つ）
  - `Start-OwnedJob($JobHost, [string]$Kind, [scriptblock]$Body, [hashtable]$Arguments) -> string`（job id。実行中のものがあれば例外 `ほかの処理が動いています`）。`$Body` は `param($Job, $Arguments)` を受け、`$Job` に `Report([string]$Message, [int]$Done, [int]$Total)` 相当の書き込み（`$Job.Message`・`$Job.Done`・`$Job.Total` に代入）と `$Job.CancelRequested` の読み取りをする。戻り値が `Result` になる
  - `Get-OwnedJob($JobHost, [string]$Id) -> hashtable`（`Id, Kind, State('running'|'done'|'failed'|'cancelled'), Message, Done, Total, Result, Error, StartedAt, EndedAt`）
  - `Stop-OwnedJob($JobHost, [string]$Id)`（`CancelRequested = $true`。`$Body` が `$Job.CancelRequested` を見て `throw 'cancelled'` したら State は `cancelled`）
  - `Close-JobHost($JobHost)`

- [ ] **Step 1: 失敗するテストを書く**

```powershell
Describe '裏の処理' {
  $h = New-JobHost @((Join-Path $root 'owned-core.ps1'))
  It '進み具合と結果が読める' {
    $id = Start-OwnedJob $h 'test' { param($Job, $A) foreach ($i in 1..3) { $Job.Message = "数えています"; $Job.Done = $i; $Job.Total = 3; Start-Sleep -Milliseconds 50 }; Normalize-Title $A.Text } @{ Text = 'ＦＩＣＴＩＯＮ' }
    Wait-Job-Done $h $id   # テスト内の関数：State が running でなくなるまで最大 10 秒待つ
    $j = Get-OwnedJob $h $id; $j.State | Should Be 'done'; $j.Result | Should Be 'fiction'; $j.Done | Should Be 3
  }
  It '動いている間はもう 1 つ始められない' { <# 1 秒眠る job を始め、すぐ 2 つ目で Should Throw 'ほかの処理が動いています' #> }
  It 'やめると cancelled になる' { <# CancelRequested を見て throw 'cancelled' する job → Stop-OwnedJob → State cancelled #> }
  It '例外は failed と Error の文言' { <# throw 'ドライブが見つかりません' → State failed, Error にその文言 #> }
  Close-JobHost $h
}
```

- [ ] **Step 2: 失敗を確かめる** → 関数がなく失敗
- [ ] **Step 3: 実装**　`[runspacefactory]::CreateRunspace()`（`ApartmentState STA` は不要、`ThreadOptions ReuseThread`）＋ `[powershell]::Create()` の `BeginInvoke`。job の状態は `[hashtable]::Synchronized(@{})` に入れて runspace に変数として渡す。完了は `BeginInvoke` の結果を `Get-OwnedJob` のたびに確かめて `EndInvoke` する
- [ ] **Step 4: 通るのを確かめる** → PASS
- [ ] **Step 5: コミット**　`裏の処理を 1 つずつ回す仕組み（進み具合・やめる）`

---

### Task 4: サーバー本体と起動（`owned-web.ps1`）

**Files:**
- Create: `owned-web.ps1`、`所持チェック（新しい画面）.bat`、`web/index.html`（Task 7 で中身。ここでは見出しだけの仮）
- Modify: `.gitignore`（`as-results.json`・`owned-web.lock`）
- Test: `tests/owned-web-server.Tests.ps1`

**Interfaces:**
- Consumes: Task 2 の `New-WebToken`・`Test-WebRequest`・`Resolve-WebFile`・`Get-WebContentType`、Task 3 の job
- Produces:
  - 起動の引数：`owned-web.ps1 [-DataDir <dir>] [-Port <int>] [-NoBrowser] [-IdleSeconds <int>]`。`-DataDir` の既定はスクリプトのフォルダ（設定・状態・記録・バックアップの置き場。テストでは一時フォルダ）
  - 起動すると `<DataDir>\owned-web.lock` に `{ port, token, pid }` を書く（終わるときに消す）。lock があり、その port の `GET /api/ping` が合言葉つきで 200 なら、そのサーバーの画面を開いて終わる（`-NoBrowser` なら開かずに終わる）
  - port は `-Port`、なければ 8731 から 8740 まで空いているもの
  - 画面を開く URL：`http://127.0.0.1:<port>/#token=<token>`。Edge のアプリ窓で開く（`Start-Process msedge "--app=<url>"`、だめなら `Start-Process <url>`）
  - `Register-Route([string]$Method, [string]$Path, [scriptblock]$Handler)`：`$Handler` は `param($Req)` を受け（`$Req.Body` は JSON を読んだもの、`$Req.Query`）、戻り値を JSON で返す。`throw` の文言は 400 の `{ error }` に。要求・応答は UTF-8
  - 道順（このタスク）：`GET /api/ping` → `{ ok: true }`（合図。最後に受けた時刻を更新）、`POST /api/quit` → 応答のあと終わる、`GET /api/jobs/<id>` → `Get-OwnedJob`、`POST /api/jobs/<id>/cancel`
  - 合図が `-IdleSeconds`（既定 90）途絶えたら終わる。起動直後は最初の合図まで 120 秒待つ
- `所持チェック（新しい画面）.bat`：`start "" powershell.exe -NoProfile -ExecutionPolicy Bypass -STA -WindowStyle Hidden -File "%~dp0owned-web.ps1"`（中身は ASCII だけ）

- [ ] **Step 1: 失敗するテストを書く**（サーバーを別の powershell.exe で `-DataDir $TestDrive -NoBrowser -Port 18731 -IdleSeconds 20` で起動し、lock ができるまで待ってから合言葉を読む）

```powershell
Describe 'サーバー' {
  It '合言葉つきの ping は 200' { (Invoke-Api 'GET' '/api/ping').ok | Should Be $true }
  It '合言葉なしの API は 403' { Get-Status 'GET' '/api/ping' -NoToken | Should Be 403 }
  It 'Host が localhost の要求は 403' { Get-Status 'GET' '/' -HostHeader 'localhost:18731' | Should Be 403 }
  It '画面の index.html を返す' { (Invoke-WebRequest "http://127.0.0.1:18731/" -UseBasicParsing).Content | Should Match '<html' }
  It '2 つ目を起動しても待ち受けず、すぐ終わる' { <# 同じ DataDir で -NoBrowser 起動 → 10 秒以内に終わり、lock の pid は 1 つ目のまま #> }
  It 'quit で終わり、lock が消える' { <# POST /api/quit → プロセスが終わり、owned-web.lock がない #> }
}
```

（`Invoke-Api`・`Get-Status` はテスト内の関数。`X-Owned-Token` と `Origin: http://127.0.0.1:18731` を付けて呼ぶ）

- [ ] **Step 2: 失敗を確かめる** → サーバーがなく失敗
- [ ] **Step 3: 実装**　`owned-*.ps1`・`owned-web-core.ps1`・`owned-jobs.ps1` を dot-source。待ち受けは `GetContextAsync()` を 200 ミリ秒ごとに待つループ（合図の時間切れを見るため）。job の runspace には `owned-core.ps1`・`owned-identify.ps1`・`owned-stores.ps1`・`owned-rename.ps1`・`owned-dedupe.ps1`・`owned-updates.ps1` を読ませる
- [ ] **Step 4: 通るのを確かめる** → PASS
- [ ] **Step 5: コミット**　`Web の画面のサーバー（127.0.0.1・合言葉・二重起動の防止・合図で終わる）`

---

### Task 5: 設定の API

**Files:**
- Modify: `owned-web.ps1`
- Test: `tests/owned-web-server.Tests.ps1`

**Interfaces:**
- Produces:
  - `GET /api/settings` → `{ sources: [...], gameDirs: [...], depth, threshold, bookmarkFolder, extensionReady }`
  - `PUT /api/settings`（同じ形の一部）→ 検証して保存し、全体を返す。`depth` は 1〜6 の整数、`threshold` は 0.3〜0.95（WinForms 版の数値の欄 `owned-gui.ps1:231,236` と同じ範囲）。範囲外・存在しない形は 400。`ExtensionReady` と知らない項目は残す。`Write-TextFileSafely` で書く
  - `GET /api/browser-bookmarks` → `Find-BrowserBookmarks` の `[{ name, path }]`
  - `GET /api/bookmark-folders?source=<path>` → `Get-BookmarkFolderPaths`
  - `POST /api/pick-folder`・`POST /api/pick-file`（`{ title }`）→ サーバー側で `FolderBrowserDialog`／`OpenFileDialog` を最前面で出し `{ path }` か `{ path: null }`

- [ ] **Step 1: 失敗するテストを書く**

```powershell
It '設定を保存して読み戻せる（日本語のパス）' { Invoke-Api 'PUT' '/api/settings' @{ gameDirs = @('C:\架空\ゲーム') } | Out-Null; (Invoke-Api 'GET' '/api/settings').gameDirs[0] | Should Be 'C:\架空\ゲーム' }
It '知らない項目と ExtensionReady は残る' { <# 先に {"ExtensionReady":true,"Extra":1} を書いておき、PUT のあとファイルに両方残る #> }
It '範囲外の判定の厳しさは 400' { Get-Status 'PUT' '/api/settings' -Body @{ threshold = 2 } | Should Be 400 }
```

- [ ] **Step 2〜4: 失敗 → 実装 → PASS**
- [ ] **Step 5: コミット**　`Web の画面：設定の API`

---

### Task 6: 更新の API

**Files:**
- Modify: `owned-web.ps1`
- Test: `tests/owned-web-server.Tests.ps1`（一時フォルダに架空のゲームフォルダ `架空の冒険2 v1.02 [RJ01000001]` などを作り、設定の `GameDirs` に入れる）

**Interfaces:**
- Consumes: Task 1 `ConvertFrom-ASRows`、Task 2 `Read-WebState`・`Save-WebState`・`ConvertTo-UpdateDto`・`Test-PathUnderDirs`、`Get-GameCandidates`・`Get-OwnedWorks`・`Get-UpdateRows`・`Invoke-VersionRename`・`Undo-FolderRename`・`New-VersionedName`・`ConvertTo-FolderVersionText`・`Test-VersionReadBack`
- Produces:
  - `GET /api/updates` → `{ receivedAt, ownedAt, ownedCount, missingDirs: [...], rows: [ConvertTo-UpdateDto...], hasResults }`。行は `as-results.json` の `Owned` と結果から `Get-UpdateRows` で毎回作る
  - `POST /api/updates/check` → job `owned`（ゲームフォルダを調べ、持っている作品を集め、`Owned`・`OwnedAt`・`MissingDirs` を保存）。job の `Result` は `{ url, ownedCount, withVersion, missingDirs }`。`url` は `https://www.anime-sharing.com/search/#apf-owned=<今と同じ形>&apf-return=<port>.<token>`。30000 文字を超えたら失敗（文言は今と同じ「作品が多すぎて渡せません（N 作品）。」）
  - `POST /api/as-results`（AS Patch Finder から）`{ head: [...], rows: [[...]...], done: bool }` → `ConvertFrom-ASRows` で確かめてから `Head`・`Rows`・`ReceivedAt` を保存。`{ ok, count }`
  - `POST /api/updates/import`（TSV の中身）`{ text }` → 同じく保存
  - `POST /api/updates/preview` `{ code, version }` → `{ oldName, newName }` か 400（「1.10 / v1.10 / 2023-11-13 のように数字と . - _ で入れてください」、「フォルダ名は変わりません」）
  - `POST /api/updates/rename` `{ code, version }` → `Invoke-VersionRename`。成功で `{ row, log }`（`Owned` の該当作品のパスと名前も直して保存）、失敗は 400 で `Reason`
  - `POST /api/updates/undo` `{ log }` → `Undo-FolderRename`。`log` は `<DataDir>\rename-logs` の中のものだけ受ける。`Owned` も戻す
  - `POST /api/open-folder` `{ path }` → `Test-PathUnderDirs` で設定のゲームフォルダの中のときだけ explorer で開く（アーカイブは `/select,`）。外なら 400
- 記録の置き場は `<DataDir>\rename-logs`、`owned-links.json` は `<DataDir>` のもの（WinForms 版と同じファイル）

- [ ] **Step 1: 失敗するテストを書く**

```powershell
It 'check で持っている作品を集め、apf-return つきの URL を返す' { $r = Invoke-Job-Wait 'POST' '/api/updates/check'; $r.url | Should Match '#apf-owned=RJ01000001~v1\.02.*&apf-return=18731\.' }
It '見つからないゲームフォルダがあっても続け、missingDirs に出す' { <# GameDirs に存在しない 'C:\架空\ない' を足して check → done、missingDirs にそれ #> }
It '全部見つからなければ failed で理由' { <# GameDirs を存在しないものだけにして check → failed、Error に文言 #> }
It 'AS の結果を受けると更新の行ができる' { Invoke-Api 'POST' '/api/as-results' @{ head = $Head; rows = @(,(Row 'RJ01000001' 'v1.10' 'v1.02' '新しい版あり')); done = $true } | Out-Null; (Invoke-Api 'GET' '/api/updates').rows[0].suggested | Should Be 'v1.10' }
It '起動し直したあとに届いた結果でも、残した持っている作品で行を作る' { <# サーバーを quit → 起動し直し → as-results を POST → rows が 1 #> }
It 'Origin が AS でも合言葉があれば as-results を受ける・合言葉が古ければ 403' { }
It '版を直すと名前が変わり、戻すと元に戻る' { <# preview → newName '架空の冒険2 v1.10 [RJ01000001]'、rename → フォルダ名が変わる、undo → 元の名前 #> }
It '同じ名前がもうあれば変えずに理由を返す' { <# 先に新しい名前のフォルダを作っておき rename → 400、Reason '同じ名前のものがもうあります' #> }
It 'ゲームフォルダの外は開かない' { Get-Status 'POST' '/api/open-folder' -Body @{ path = 'C:\Windows' } | Should Be 400 }
```

- [ ] **Step 2〜4: 失敗 → 実装 → PASS**（`Get-UpdateRows` の行に `Title` がないときは、AS の結果の `Title` を使う今の動きのまま）
- [ ] **Step 5: コミット**　`Web の画面：更新の API（持っている作品を集める・AS の結果を受ける・版を直す・戻す）`

---

### Task 7: 画面の骨組み（色・メニュー・知らせ・進み具合・合図）

**Files:**
- Create: `web/index.html`、`web/app.css`、`web/app.js`、`web/lib/format.js`
- Test: `tests/web-format.test.js`

**Interfaces:**
- Consumes: Task 4〜6 の API
- Produces:
  - `web/app.js`：`api(method, path, body) -> Promise<any>`（`X-Owned-Token` を付ける。合言葉は起動 URL の `#token=` から読み、`sessionStorage` に置いて URL から消す。403 なら「所持チェックを起動し直してください」の帯）、`toast(text, kind)`（kind：`info`・`ok`・`warn`・`error`。ページ右下、自動で消える。`error` は消さない）、`banner(text, kind)`（画面の上の帯）、`runJob(path, body, onProgress) -> Promise<result>`（job を始めて 500 ミリ秒ごとに聞く。進み具合の帯に「やめる」を出す）、`confirmInline(anchor, { title, body, okLabel }) -> Promise<bool>`（ページの中の確認の欄）、`route(name)`（左のメニュー。`#/updates`・`#/settings`。段階 2 以降の項目は出さない）
  - 合図：30 秒ごとに `GET /api/ping`。右上に「終了」（`POST /api/quit` のあと「閉じてかまいません」と出す）
  - 明るい／暗い：`:root` の CSS 変数。既定は `prefers-color-scheme`、右上の切り替えで `data-theme="light|dark"`、選んだものは `localStorage`（読めなくても動く）
  - `web/lib/format.js`（ES モジュールで、node からも `import` できる）：`versionArrow(local, latest) -> string`（`v1.02 → v1.10`、手元がなければ `— → v1.10`）、`fixLabel(suggested) -> string`（`版を v1.10 に`、空なら `版を入れる…`）、`whenText(isoString, now) -> string`（`今日 21:10`・`昨日 21:10`・`12/1 21:10`）、`filterRows(rows, text) -> rows`（作品名・RJ 番号・名前に、全角半角・大文字小文字を区別せず含むもの）

- [ ] **Step 1: 失敗するテストを書く**

```js
test('版の表示', async () => {
  const f = await import('../web/lib/format.js');
  assert.equal(f.versionArrow('v1.02', 'v1.10'), 'v1.02 → v1.10');
  assert.equal(f.versionArrow('', '2026-11-20'), '— → 2026-11-20');
  assert.equal(f.fixLabel('v1.10'), '版を v1.10 に');
  assert.equal(f.fixLabel(''), '版を入れる…');
});
test('日時の表示', async () => { const f = await import('../web/lib/format.js'); const now = new Date('2026-12-02T10:00:00');
  assert.equal(f.whenText('2026-12-02T09:05:00', now), '今日 9:05'); assert.equal(f.whenText('2026-12-01T21:10:00', now), '昨日 21:10'); assert.equal(f.whenText('2026-11-20T08:00:00', now), '11/20 8:00'); });
test('絞り込みは全角半角・大文字小文字を区別しない', async () => { const f = await import('../web/lib/format.js');
  assert.equal(f.filterRows([{ title: '架空の冒険2', code: 'RJ01000001', name: '' }], 'ｒｊ０１').length, 1); });
```

- [ ] **Step 2: 失敗を確かめる**　`node --test "tests/*.test.js"` → `web/lib/format.js` がなく失敗
- [ ] **Step 3: 実装**　色の値は見本（`.superpowers/brainstorm/167-1796187396/content/style.html` の「明るく落ち着いた」「暗い」）を元に、本文の文字は背景に対して 4.5:1 以上。余白は 8px の倍数。左メニュー幅 200px、狭い窓（720px 未満）ではメニューを上に
- [ ] **Step 4: 通るのを確かめる** → PASS。サーバーを起動し、Edge で骨組み・切り替え・終了が動くのを目で確かめる
- [ ] **Step 5: コミット**　`Web の画面の骨組み（明るい／暗い・メニュー・知らせ・進み具合）`

---

### Task 8: 「更新」の画面

**Files:**
- Create: `web/pages/updates.js`
- Modify: `web/app.js`（道順に足す）

**Interfaces:**
- Consumes: Task 6 の API、Task 7 の `api`・`runJob`・`toast`・`banner`・`confirmInline`・`format.js`
- Produces: `export function mountUpdates(root)`

画面（設計書「更新（最初の画面）」のとおり）：
- 上：「新しい版がある作品 N」、`AS で調べた <whenText>`・`持っている作品 N`、主ボタン「AS で更新を調べる」、絞り込みの欄。`missingDirs` があれば帯（「見つからないゲームフォルダ N か所を飛ばしました：…。ドライブがつながっているか確かめてください」）
- 「AS で更新を調べる」：`runJob('/api/updates/check')` → 結果の `url` を `window.open` → 帯「AS のページで「開始」を押してください。結果はここに届きます」。以後 5 秒ごとに `/api/updates` を読み、`receivedAt` が変わったら一覧を描き直す（30 分で止める）
- 行：作品名と RJ 番号、`versionArrow`、「スレッド」（`url` を新しいタブ）、主ボタン `fixLabel`。行を押すと真下に詳しい欄（場所を全部、「フォルダを開く」、「DLsite」）。もう一度押すと閉じる。開いている行は 1 つ
- 「版を ○○ に」：行の中に版の欄（`suggested` を入れておく）と「前 → 後」。欄を変えるたびに `/api/updates/preview`（300 ミリ秒待ってから）。確定で `/api/updates/rename`。成功したら行を灰色にして下へ、「直した」と「戻す」。失敗は行の中に理由
- 直した行（`fixed`）は灰色で下
- 結果がまだない（`hasResults` が false）：説明（「AS で更新を調べる」を押すと、持っている作品を AS Patch Finder に渡して検索します。結果は自動でここに届きます）と主ボタンだけ。下に小さく「TSV を読み込む」（`<input type=file>` → 中身を `/api/updates/import`）

- [ ] **Step 1: 確かめ方を決める**　ここは DOM が中心なので、テストは Task 7 の `format.js` と Task 6 の API に任せ、以下を手で確かめる（Step 3）
- [ ] **Step 2: 実装**
- [ ] **Step 3: 手で確かめる**　`-DataDir` に一時フォルダ（架空のゲームフォルダ 3 つ・架空の設定）を渡して起動し、Edge で：結果なしの表示 → TSV を読み込む（`tests/fixtures` の形で作った架空の TSV）→ 一覧 → 行を開く・閉じる → 版を直す → 戻す → 絞り込み → 暗い表示。狭い窓（800px）でも崩れない
- [ ] **Step 4: コミット**　`Web の画面：更新`

---

### Task 9: 「設定」の画面

**Files:**
- Create: `web/pages/settings.js`
- Modify: `web/app.js`

**Interfaces:**
- Consumes: Task 5 の API
- Produces: `export function mountSettings(root)`

画面：気になるリスト（一覧のパスは折り返して全部見せる。「ブラウザのブックマークを足す」＝ `/api/browser-bookmarks` から選ぶ、「ファイルを足す…」＝ `/api/pick-file`、各行に「外す」）、ブックマークのフォルダ（`/api/bookmark-folders` の選択）、ゲームフォルダ（「フォルダを足す…」＝ `/api/pick-folder`、「外す」）、見る深さ、判定の厳しさ（「高いほど、名前がよく似ていないと持っているとみなしません」の説明つき）、明るい／暗い。変えたらすぐ `PUT /api/settings`、保存できたら控えめに「保存しました」

- [ ] **Step 1: 実装**
- [ ] **Step 2: 手で確かめる**　足す・外す・数値の範囲外（欄が止める）・保存したものが WinForms 版を開いても同じに見える
- [ ] **Step 3: コミット**　`Web の画面：設定`

---

### Task 10: AS Patch Finder から結果を直接渡す

**Files:**
- Modify: `as-patch-finder.user.js`（`@version 1.14.0`、`@connect 127.0.0.1` を足す。`#apf-owned` の読み取り 1410 行あたり、検索のループ 955〜1015 行あたり）
- Test: `tests/as-patch-finder.test.js`

**Interfaces:**
- Produces（「解析」〜「表示」の印の間に置き、テストの `return {...}` に足す）:
  - `splitReturn(hashBody) -> { list: string, ret: { port: number, token: string } | null }`（`RJ01~1.02,RJ02&apf-return=8731.abc` を分ける。port は 1024〜65535、token は 16 進 32 文字以上でなければ `ret` は null）
  - `returnPayload(head, rows, done) -> { head, rows, done }`
- 動き：`#apf-owned=` に `apf-return` があれば `auto.returnTo = { port, token, at }` を保存（24 時間で無効）。1 件の検索が終わるたび（`tried.add` のあと）と全部終わったときに、`exportRows(false)` と `TSV_HEAD` を `GM_xmlhttpRequest` で `http://127.0.0.1:<port>/api/as-results` へ POST（見出し `X-Owned-Token`、`Content-Type: application/json`）。失敗（届かない・403）しても検索は続け、パネルに「所持チェックに届きませんでした（所持チェックを起動し直したときは、所持チェックから AS を開き直してください）」を 1 回だけ出す。成功したら最後に「所持チェックに送りました」
- 今の「ファイルに保存（TSV）」は残す

- [ ] **Step 1: 失敗するテストを書く**

```js
test('apf-return を分ける', () => {
  const t = 'a'.repeat(64);
  assert.deepEqual(apf.splitReturn(`RJ01234567~1.02,RJ07654321&apf-return=8731.${t}`), { list: 'RJ01234567~1.02,RJ07654321', ret: { port: 8731, token: t } });
  assert.deepEqual(apf.splitReturn('RJ01234567'), { list: 'RJ01234567', ret: null });
  assert.equal(apf.splitReturn(`RJ01&apf-return=80.${t}`).ret, null);
  assert.equal(apf.splitReturn('RJ01&apf-return=8731.xyz').ret, null);
});
test('parseOwnedList は apf-return を作品と読まない', () => { assert.deepEqual(apf.parseOwnedList(apf.splitReturn(`RJ01234567&apf-return=8731.${'a'.repeat(64)}`).list).codes, ['RJ01234567']); });
```

- [ ] **Step 2: 失敗を確かめる**　`node --test "tests/*.test.js"` → `splitReturn` がなく失敗
- [ ] **Step 3: 実装**
- [ ] **Step 4: 通るのを確かめる** → PASS。`node --check as-patch-finder.user.js`
- [ ] **Step 5: 手で確かめる**　サーバーを起動 → 更新の画面で「AS で更新を調べる」→ AS のページで 2〜3 件だけ検索 → 更新の画面に届く。サーバーを止めてから続けると、パネルに「届きませんでした」が 1 回出て検索は続く
- [ ] **Step 6: コミット**　`AS Patch Finder 1.14.0：所持チェックの Web の画面へ結果を直接送る`

---

### Task 11: CI・README・通しの確認・push

**Files:**
- Modify: `.github/workflows/ci.yml`（構文の段を `for f in *.js edge-extension/*.js web/*.js web/lib/*.js web/pages/*.js; do node --check "$f"; done` に）、`README.md`（「新しい画面（試し中）」の節：起動、できること、段階 1 でまだ WinForms 版を使うもの、安全のこと（この PC だけ・合言葉）、`as-results.json`）

- [ ] **Step 1: 全部のテストを回す**　`powershell.exe -NoProfile -Command "Invoke-Pester -Script tests -EnableExit"` と `node --test "tests/*.test.js"` → 全部 PASS
- [ ] **Step 2: 本物の設定で通しを確かめる**（持ち主の環境。名前の変更はしない）`所持チェック（新しい画面）.bat` → Edge のアプリ窓 → 設定が WinForms 版と同じ → 「AS で更新を調べる」→ AS で数件 → 届く。窓を閉じて 90 秒後にサーバーが終わる。2 回起動しても 1 つ
- [ ] **Step 3: コミットして push**（main に直接。CI が通るのを確かめる）
