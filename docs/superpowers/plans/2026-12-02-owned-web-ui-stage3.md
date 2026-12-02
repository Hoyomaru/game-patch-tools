# 所持チェックの Web の画面 段階 3（フォルダ名・重なった作品・まとめて追加・バックアップ・AS で見つかった作品をまとめる） Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** WinForms 版に残っている 5 つの仕事を Web の画面に移し、段階 4（WinForms 版を外す）の前に、新しい画面だけで全部できるようにする。

**Architecture:** 段階 1・2 のサーバーに道順を足す（`owned-web-routes.ps1` が大きくなるので、段階 3 の道順は `owned-web-tools.ps1` に置き、`owned-web.ps1` から読み込む）。長い処理（フォルダ名の対象を集める・DLsite で検索・作品名を取る・重なりを探す・大きさを数える・まとめて追加の下見）は裏の処理。一覧の途中の状態（フォルダ名の対象・重なりの組・追加の下見）はサーバーのメモリに持つ。ブックマークを書き換える 3 つ（まとめて追加・AS で見つかった作品をまとめる・バックアップから戻す）は、段階 2 の「消す」と同じ決まり（Edge は拡張機能、Edge 以外で同期オンは書き換えない、Edge 以外で同期オフはブラウザが起動していなければ直接）。拡張機能の手順の画面は段階 2 の部品を共通にして使う。

**Tech Stack:** 段階 1・2 と同じ

**Spec:** `docs/superpowers/specs/2026-12-02-owned-web-ui-design.md`（「フォルダ名」「重なった作品」「まとめて追加」「バックアップ」、更新の詳しい欄の「古いほうを片付ける…」「新しいほうの名前をそろえる…」）。段階 1・2 の Global Constraints を引き継ぐ

## Global Constraints

- 段階 1・2 の Global Constraints すべて
- 名前を変えるのは、利用者がチェックした「変えられる」ものだけ。変えた記録を `rename-logs` に残し、戻せる（今の `Invoke-FolderRename`・`Undo-FolderRename`）
- DLsite に送るのは、今と同じく検索する言葉と番号だけ。送る前に、何件送るかをページの中で聞く。検索は 1 件ごとに 800 ミリ秒あけ、つながらないことが 3 回続いたら止める（今の `Invoke-RenameSearch` と同じ）
- 重なった作品は、組の中で必ず 1 つ残す。ごみ箱が使えないものは、別に確かめてから（「これらも消す」「これらは消さない」「やめる」）
- ブックマークを書き換える前に毎回バックアップを取る。同期がオンのブックマークは「バックアップから戻す」を使えない（理由を出す）
- 確認・入力はすべてページの中（`InputBox`・メッセージボックスは使わない）
- テストでは、ごみ箱に送らない（`-NoRecycle` でサーバーを起動すると、消すときごみ箱を使わない）

## Review Focus

1. フォルダ名をそろえている途中で（対象を集めたあとに）照らし合わせや更新で名前が変わった → 名前を変えるとき、元のフォルダがなければ「見つかりません」でその行だけ飛ばす（今の `Invoke-FolderRename` の動き）。Task 1 にテスト
2. 重なった作品で、組の全部にチェック → サーバーも断る（画面だけに頼らない）。Task 2 にテスト
3. まとめて追加で、フォルダにもうある作品・持っている作品・作品名が取れない作品が混ざる → 下見の数に出て、追加は残りだけ。Task 3 にテスト
4. バックアップから戻すで、同期がオンのブックマーク → 戻さずに理由。Task 3 にテスト
5. DLsite につながらない → 3 回続けて失敗したら止め、そこまでの結果は使える。Task 1 にテスト（検索をサーバーの中で差し替えられるよう、テスト用に `-FakeDLsite` を足す）

---

### Task 1: フォルダ名をそろえる・戻す API（`owned-web-tools.ps1`）

- `POST /api/rename/collect` → job：`Get-OwnedWishlist`・前回の候補（照らし合わせの候補があれば使う、なければ調べる）・`Get-RenameTargets`・`Get-UnknownTargets`（除外は照らし合わせの owned/maybe の MatchPath・既知の対象・`Get-RenamedPaths`）。終わったら対象をメモリへ（1 件ずつ id）。戻り値 `{ count, searchTerms, needTitles }`（`searchTerms` は `nocode` で検索が要る言葉の数、`needTitles` は作品名を取る番号の数）
- `POST /api/rename/search` → job：要る言葉だけ `Search-DLsiteWithFallback`（進み具合・やめる・3 回続けて失敗で止める）。終わったら検索の記録（`dlsite-search-cache.json`）を保存し `Set-SearchResults`。戻り値 `{ searched, gaveUp }`
- `POST /api/rename/titles` → job：`Get-StoreTitles`（まだ取っていない番号だけ）。終わったら作品名をメモリへ、`Update-TargetStates`。戻り値 `{ fetched, failed }`
- `GET /api/rename` → `{ collected, rows: [ { id, oldName, path, isArchive, code, codeLabel, choices: [{ code, label }], newName, clue, clueText, how, state, stateText, auto, canEditCode } ], logs: [ { name, at, count } ] }`（状態と手がかりの文言は今の `$RenameStateText`・`$RenameClueText`）
- `POST /api/rename/{id}/code` `{ text }` → `Set-TargetCode`（だめなら 400「RJ番号（RJ01234567 など）か、DLsite・Steam・FANZA の作品ページの URL を入れてください。」）、作品名がなければ取る。Steam・FANZA で作品名が取れなければ `{ needTitle: true, store }`
- `POST /api/rename/{id}/manual` `{ store, title }` → `Set-TargetManual`
- `POST /api/rename/apply` `{ ids }` → チェックしていない ok は skip にして `Invoke-FolderRename`。戻り値 `{ done, failed: [{ oldName, reason }], log }`。照らし合わせの候補を捨てる
- `POST /api/rename/undo` `{ log }`（段階 1 の `/api/updates/undo` と同じ処理を共通にする。更新の状態ファイルの場所も直す）
- テスト：架空のゲームフォルダ（RJ 番号なしの名前、中に RJ 番号を書いたファイルがあるもの、名前だけのもの）で collect → 中に書いてある番号は ok・名前だけは nocode。`-FakeDLsite`（検索は決まった答え、つながらないを 3 回で止める）で search。code で番号を入れると ok。apply で名前が変わり、記録で戻る。対象を集めたあとに元のフォルダを消すと、その行だけ「見つかりません」
- コミット `Web の画面：フォルダ名をそろえる・戻す API`

### Task 2: 重なった作品 API

- `POST /api/dedupe/collect` → job：今の `Show-DedupeDialog` の前半（`Get-WorkUnits`・`Remove-LinkedUnits`・`New-DedupeItem`・`Get-DuplicateGroups`・`Set-DefaultKeep`・`Get-ItemSizesMany`）。組をメモリへ（組と品に id）
- `GET /api/dedupe?code=<RJ…>` → `{ collected, groups: [ { id, key, how, items: [ { id, name, path, version, size, sizeText, canRecycle, delete, isArchive } ] } ] }`（`code` を付けると、その番号の組だけ）
- `POST /api/dedupe/delete` `{ deletes: [品の id], hard: 'yes'|'no' }` → 組の全部が選ばれていたら 400「組の中で 1 つは残します」。`hard: 'no'` ならごみ箱が使えないものは消さない。`Invoke-DedupeDelete`（記録は `rename-logs`、`-NoRecycle` ならごみ箱を使わない消し方）。戻り値 `{ done, failed, freed, log }`。照らし合わせの候補を捨てる
- テスト：同じ番号の 2 フォルダの組ができ、新しい版が残る提案。全部を選ぶと 400。1 つ消すと消え、残りは残る
- コミット `Web の画面：重なった作品の API`

### Task 3: ブックマークを書き換える 3 つの API

- 段階 2 の拡張機能の操作（`/api/bookmark-ops`）を、消す・足す・移すで共通にする（`New-BookmarkOp $File $Profile $Urls`）
- まとめて追加：`POST /api/bulk-add/preview` `{ text, fetchTitles, skipOwned, target }` → job（今の `Invoke-BulkAdd` の前半）。下見をメモリへ。戻り値 `{ planId, added, skippedInFolder, owned, noTitle, titleError, missingDirs }`。`POST /api/bulk-add/apply` `{ planId }` → 消すと同じ決まりで `add`（Edge は拡張機能 `New-BookmarkOpUrls 'add'`、直接は `Add-BookmarksToFolder`）
- AS で見つかった作品をまとめる：`POST /api/as-move/preview` `{ name, target }` → 照らし合わせの結果のうち owned 以外で AS の結果が「見つかった」もの（「見送り」の印は除く）。`Move-BookmarksToSubfolder -DryRun`。`POST /api/as-move/apply` → 同じ決まりで `move`
- バックアップ：`GET /api/backups` → `bookmark-backups` の `Bookmarks-*` を新しい順に（名前・日時・ブラウザ）。`POST /api/backups/restore` `{ name, target }` → 同期オンなら 400（今の文言）、ブラウザが起動中なら `{ browserRunning }`、戻す前に `before-restore` を取って上書き。`POST /api/backups/open-folder`
- 書き込み先（`target`）は、気になるリストの Bookmarks ファイルが 1 つならそれ、複数なら画面で選んだもの（違えば 400）
- テスト：Edge 以外・同期オフで、追加の下見の数（フォルダにある・持っている・作品名なし）、追加の実行、まとめる、戻す（before-restore ができる）、同期オンは戻せない
- コミット `Web の画面：まとめて追加・まとめる・バックアップの API`

### Task 4: 画面

- 拡張機能の手順と結果の帯を、段階 2 の `check.js` から `web/ui/bookmark-ops.js` に出して共通にする（`runBookmarkResults(results, opBox)`）
- `web/pages/rename.js`（メニュー「フォルダ名」）：「対象を集める」→ 検索が要れば「N 件を DLsite で検索します（送るのは検索する言葉だけ）」の確認 → 進み具合とやめる → 作品名を取る番号があれば「N 件の番号を送ります」の確認 → 一覧（チェック・今の名前 → 新しい名前・手がかり・決め手・状態、番号の選択、「番号・URL を入れる」の欄、作品名を入れる欄（お店と作品名））→「名前を変える」の確認 → 結果。下に「戻す」：記録の一覧から選んで確認 → 戻す
- `web/pages/dedupe.js`（メニュー「重なった作品」）：組ごとの枠、品ごとにチェック・場所・版・大きさ・決め手・（ごみ箱なし）、組の最後の 1 つはチェックできない、下に「消す N 件・空く容量」と「消す…」、確認（ごみ箱が使えないものがあれば 3 択）→ 結果。`#/dedupe?code=RJ…` で 1 作品だけ
- `web/pages/bookmarks.js`（メニュー「ブックマーク」）：まとめて追加（貼り付け・ファイルから読み込む（ブラウザのファイル選択で中身を読む）・2 つの選択・追加先）、バックアップから戻す（一覧・戻す・フォルダを開く）
- 照らし合わせの画面に「AS で見つかった作品をフォルダにまとめる…」（フォルダ名の入力・下見・確認）
- 更新の詳しい欄に「古いほうを片付ける…」（`#/dedupe?code=`）と「新しいほうの名前をそろえる…」（`#/rename`）
- `format.js` に足すもの（テスト付き）：`sizeText(bytes)`（今の `Format-Bytes` と同じ形）、`groupCanUncheck(group, itemId)`（組で最後の 1 つかどうか）
- 架空のデータで、それぞれ最後まで目で確かめる
- コミット（画面ごと）

### Task 5: README・通しの確認・まとめての確認・push
