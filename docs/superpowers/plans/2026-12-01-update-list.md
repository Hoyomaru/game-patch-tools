# 更新がある作品の画面 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 所持チェックに「更新がある作品…」の画面を足す。AS で手元より新しい版がある持っている作品だけを並べ、スレッド・フォルダ・DLsite を開けるようにし、フォルダ名の版を書き換えられるようにする（戻すこともできる）。

**Architecture:**
- 画面を触らない処理は新しいファイル `owned-updates.ps1` に置き、Pester でテストする。
- `Read-ASResults`（owned-core.ps1）は TSV の「手元の版」も読むようにする。
- 名前の変更には `Invoke-FolderRename`（owned-rename.ps1）を使い、記録と `owned-links.json` の書き換えはこれに任せる。
- 画面は owned-gui.ps1 に `Show-UpdateDialog` として足す。

**Tech Stack:** PowerShell 5.1、WinForms、Pester 3.4

**Spec:** docs/superpowers/specs/2026-12-01-update-list-design.md

## Global Constraints

- .ps1 は UTF-8（BOM 付き）・CRLF で保存する
- 「新しい版あり」の判定は TSV の「手元と比べて」が `新しい版あり` のものだけ
- 名前を変えるのは版の部分だけ。名前の変更は `rename-logs` に記録し、「フォルダ名を戻す…」で戻せるようにする
- 同じ名前のものがもうあるときは変えない
- AS Patch Finder は中身を変えず、`@version` だけ 1.13.0 にする。README の版の記述もそろえる
- 画面の言葉は今の所持チェックと同じ、やさしい日本語にする

## Review Focus

1. 作品名の中に数字がある（`RJ01234567 Game2 v1.02`、`… 2nd v1.0`）→ 版の部分だけを書き換え、ほかの数字は変えない（Task 1 のテスト）
2. アーカイブ（`… v1.02.zip`）→ 拡張子はそのまま残し、その前の版だけを書き換える（Task 1 のテスト）
3. 変えたい名前のものがもうある・元のものが消えている → 変えずに理由を返す（Task 2 のテスト）
4. TSV にない作品、「手元と同じ版」などの作品、手元の版が空の作品 → 並べない（Task 1 のテスト）
5. 日付の版（`2023-11-13`、`23.11.13`）→ `v2023-11-13` の形で書き、次に `Get-FolderVersion` で読めること（Task 1 のテスト）

---

### Task 1: 並べる作品を選ぶ処理と新しい名前の作り方

**Files:**
- Modify: `owned-core.ps1`（`Read-ASResults` で `LocalVer` を読む）
- Create: `owned-updates.ps1`
- Test: `tests/owned-updates.Tests.ps1`（core・identify・stores・rename・updates を dot-source する）

**Interfaces — Produces:**
- `Read-ASResults` の各結果に `LocalVer`（TSV の「手元の版」。最新スレッドの行のもの）が加わる
- `ConvertTo-FolderVersionText([string]$Ver) -> string`
  - 前後の空白を除き、頭に `v` がなければ付ける（`1.10`→`v1.10`、`v1.10`→`v1.10`、`2023-11-13`→`v2023-11-13`）
  - ファイル名に使えない文字は `ConvertTo-SafeFileName` で直す
  - 空なら `''` を返す
- `New-VersionedName([string]$Name, [string]$NewVer, [string]$Extension = '') -> string`
  - `$Name` は拡張子を除いた名前。`$NewVer` は `ConvertTo-FolderVersionText` の形
  - 版の部分は `Get-FolderVersion` と同じ読み方で探す。いちばん後ろに当たったものだけを変える
  - 版の前の書き方（`v` / `ver.` / `Version ` など）は元のままにし、数字の部分だけを `$NewVer` から `v` を除いたものにする
  - 版がなければ、名前の最後に ` <NewVer>` を足す
  - 最後に `$Extension`（`.zip` など。フォルダなら空）を付ける
- `Get-UpdateRows($Owned, [hashtable]$ASInfo) -> object[]`
  - `$Owned` は `Get-OwnedWorks` の戻り値（Code / Path / Name / Version）
  - 並べるのは `$ASInfo[$Code].Cmp -eq '新しい版あり'` の作品だけ
  - 各行は `Code, Path, Name, IsArchive, Extension, FolderVer, LocalVer, Latest, Url, Title, Fixed` を持つ
    - `IsArchive` は `Test-Path -PathType Leaf`
    - `Extension` はアーカイブの拡張子。フォルダなら空
    - `FolderVer` は今の `Get-FolderVersion $Name`
    - `Latest` は `ASInfo.Version`
  - `Fixed` が真になるのは、`FolderVer` が空でなく、かつ次のどちらかに当たるとき。比べるときは、頭の `v` を除き大文字小文字を区別しない
    - `LocalVer` と違う
    - `Latest` と同じ
  - 並べ方：`Fixed` でないものが先。その中は `Code` 順

- [ ] **Step 1: 失敗するテストを書く**（`tests/owned-updates.Tests.ps1`）
  - `Read-ASResults`（`$TestDrive` に TSV を書く。見出しは `作品コード 種類 見つけ方 最新 バージョン パッチ/翻訳 新着/更新 URL タイトル 印 リスト 手元の版 手元と比べて`）
    - 最新の行の `手元の版=v1.02`、`手元と比べて=新しい版あり` → `LocalVer -eq 'v1.02'`、`Cmp -eq '新しい版あり'`
  - `ConvertTo-FolderVersionText`
    - `'1.10'`→`'v1.10'`、`'v1.10'`→`'v1.10'`、`'2023-11-13'`→`'v2023-11-13'`、`'1.0/2'`→ `/` を含まない、`''`→`''`
  - `New-VersionedName`
    - `('RJ01234567 Game2 v1.02','v1.10')` → `'RJ01234567 Game2 v1.10'`
    - `('RJ01234567 作品 ver.1.02','v1.10')` → `'RJ01234567 作品 ver.1.10'`
    - `('RJ01234567 作品 2nd','v1.10')` → `'RJ01234567 作品 2nd v1.10'`
    - `('RJ01234567 作品 v1.02','v1.10','.zip')` → `'RJ01234567 作品 v1.10.zip'`
    - `('RJ01234567 作品 v23.11.13','v2023-11-13')` → `'RJ01234567 作品 v2023-11-13'`。その結果を `Get-FolderVersion` で読むと `'2023-11-13'`
  - `Get-UpdateRows`（`$TestDrive` にフォルダ1つ・zip 1つを作る）
    - `新しい版あり` の2作品は出る。`手元と同じ版` の作品と TSV にない作品は出ない
    - zip の行は `IsArchive` が真、`Extension -eq '.zip'`
    - `LocalVer='v1.02'` でフォルダ名が `v1.10` → `Fixed` が真。フォルダ名が `v1.02` → 偽
    - `Fixed` の行が後ろに来る
- [ ] **Step 2: 走らせて失敗を確かめる**
  - Run: `powershell -NoProfile -Command "Invoke-Pester -Script tests/owned-updates.Tests.ps1"`
  - Expected: 関数がないことで FAIL
- [ ] **Step 3: `Read-ASResults` に `LocalVer` を足し、`owned-updates.ps1` に3つの関数を書く**
- [ ] **Step 4: 走らせて通るのを確かめる**
  - Expected: owned-updates.Tests.ps1 がすべて PASS
- [ ] **Step 5: コミット**
  - `git commit -m "更新がある作品を選ぶ処理と、版を入れ替えた名前の作り方を追加"`

### Task 2: 版を書き換える処理

**Files:**
- Modify: `owned-updates.ps1`
- Test: `tests/owned-updates.Tests.ps1`

**Interfaces — Consumes:**
- Task 1 の行
- `New-RenameTarget`、`Invoke-FolderRename($Targets, $LogDir, $Links, $LinksPath)`（owned-rename.ps1）

**Interfaces — Produces:**
- `Invoke-VersionRename($Row, [string]$NewName, [string]$LogDir, $Links, [string]$LinksPath) -> [pscustomobject]@{ Done = [bool]; NewPath = [string]; Log = [string]; Reason = [string] }`
  - 変えないとき（`Done = $false`、`Reason` に理由）
    - `$Row.Path` がない → `'元のフォルダが見つかりません'`
    - `$NewName` が今の名前と同じ → `'名前が変わりません'`
    - 同じ場所に `$NewName` がもうある → `'同じ名前のものがもうあります'`
  - 変えるときは、`State='ok'` の target を作って `Invoke-FolderRename` に渡す
    - target は `New-RenameTarget` で作り、`NewName` と `NewPath` を埋める
    - `OldName` は拡張子込みの今の名前
  - 失敗したら、`Failed[0].Reason` を `Reason` に入れる

- [ ] **Step 1: 失敗するテストを書く**
  - フォルダ `RJ01234567 作品 v1.02` を `RJ01234567 作品 v1.10` に変える
    - `Done` が真
    - 新しいパスがある、元のパスはない
    - `$TestDrive\logs` に `rename-*.json` が1つある
  - その記録を `Undo-FolderRename` に渡すと、元の名前に戻る
  - zip の版を変えても、拡張子は残る
  - 同じ名前のものがもうある → `Done` が偽、`Reason -eq '同じ名前のものがもうあります'`、元のまま
  - 元がない → `Done` が偽
  - 名前が同じ → `Done` が偽
  - `owned-links.json`（`$Links.Same` にそのパス）があるとき、変えたあとは新しいパスに書き換わる
- [ ] **Step 2: 走らせて失敗を確かめる**
  - Expected: `Invoke-VersionRename` がないことで FAIL
- [ ] **Step 3: `Invoke-VersionRename` を書く**
- [ ] **Step 4: 走らせて通るのを確かめる**
  - 全体のテストも走らせる
  - Expected: すべて PASS
- [ ] **Step 5: コミット**
  - `git commit -m "フォルダ名の版を書き換える処理を追加"`

### Task 3: 画面・README・版

**Files:**
- Modify: `owned-gui.ps1`
  - `owned-updates.ps1` を dot-source する
  - ボタンを足す
  - `Show-UpdateDialog` を足す
- Modify: `README.md`
- Modify: `as-patch-finder.user.js`（`@version 1.13.0` だけ）

**Interfaces — Consumes:** Task 1・2 の関数、`Import-ASResults` の選び方、`Get-OwnedWorks`、`Get-Candidates -Reuse`

- [ ] **Step 1: ボタン「更新がある作品…」を「持っている作品の更新をASで確認」のすぐ後ろに足す**
- [ ] **Step 2: AS の結果を選ぶところを、`Import-ASResults` と `Show-UpdateDialog` で同じ関数にする**
  - `Select-ASResultsFile -> string`（ダウンロードのいちばん新しい `as-search-*.tsv` を最初から選ぶ。やめたら `$null`）に切り出す
  - `$script:ASInfo` がなければ、これで選んで読み込む
- [ ] **Step 3: `Show-UpdateDialog` を書く**
  - 作品を集める：`Get-UpdateRows (Get-OwnedWorks … (Get-Candidates -Reuse) …) $script:ASInfo`
  - 0件のときは画面を開かず、知らせるだけにする
    - ASInfo に `Cmp` の入った作品が1つもない → 「AS の結果に、手元の版と比べたものがありません。「持っている作品の更新をASで確認」で検索してから、AS Patch Finder の「ファイルに保存（TSV）」で保存したものを読み込んでください。」
    - それ以外 → 「手元より新しい版がある作品はありません。」
  - 表の列：作品（`Code` ＋ `Title`。なければ `Name`）／手元の版（`LocalVer`）／AS の最新（`Latest`）／場所（`Path`）／状態（`Fixed` なら `直した`）
    - 並べ替えはさせない
    - `Fixed` の行は灰色の文字にする
  - ボタン：スレッドを開く／フォルダを開く／DLsite を開く／版を直す…／閉じる
    - フォルダを開く：アーカイブなら `explorer.exe /select,"<Path>"`、フォルダならそのまま開く
    - DLsite を開く：`https://www.dlsite.com/maniax/work/=/product_id/<Code>.html`
    - 「場所」のダブルクリックは「フォルダを開く」と同じ
  - 「版を直す…」
    - `InputBox` で新しい版を聞く。最初の値は `ConvertTo-FolderVersionText $Latest`
    - `New-VersionedName` で名前を作り、「元の名前 → 新しい名前」を見せて確かめる（既定は「いいえ」）
    - `Invoke-VersionRename` を呼ぶ
      - うまくいったら、行の `Path` / `Name` / `FolderVer` を直して「直した」にする
      - だめなら `Reason` を出す
- [ ] **Step 4: README に節「### 更新がある作品（1.13.0〜）」を足す**
  - この画面の使い方
  - 新しい版を別のフォルダに落としたときの流れ：古いほうは「重なった作品を片付ける」で消し、新しいほうは「フォルダ名をそろえる」でそろえる
  - 概要の箇条書きとファイルの表に `owned-updates.ps1` を足す
- [ ] **Step 5: `as-patch-finder.user.js` の `@version` を 1.13.0 にする**
  - README の版の記述にほかにも 1.12.0 があれば、そろえる
- [ ] **Step 6: 全テストを走らせ、所持チェックが起動してボタンが出ることを確かめる**
  - Pester 全部、`node --test`
  - 画面は parse エラーがないことを確かめる：`[ScriptBlock]::Create` で owned-gui.ps1 を読み込む
- [ ] **Step 7: コミット**
  - `git commit -m "更新がある作品の画面を追加（AS Patch Finder 1.13.0）"`
