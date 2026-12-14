# 拡張機能を WXT へ移す（設計）

2026-12-14 に検討を始めたもの（作業の一覧の B）。GPUI の後片付け（A。#117〜#121）のあとに始める。
下の「決めたこと」の形で進める。段 0〜3 で確かめたことは、それぞれの節にある。残りは段 4（Firefox。後回し）。

## なぜ移すか

- 前に一度見送った（組み立ての段と npm の依存が要る・自動の読み込み直しは別のプロファイルの Edge なので役に立たない）。代わりに JSDoc と `tsc` で型を確かめている（#113・#114）
- 見送った条件は「Firefox に出すなら」だった。Firefox を見据えることにしたので、検討を始めた（Firefox 対応そのものは後回し）
- Firefox にも出すと、手で書き分けることが増える。これを WXT に任せたい
  - manifest：`key`（Edge・Chrome の ID を決める）↔ `browser_specific_settings.gecko.id`（Firefox の ID）、`background.service_worker` ↔ `background.scripts`
  - API：`chrome.*` ↔ `browser.*`
- ついでに、今の形で困っていることも片付けられる
  - `apf.js` が 1871 行の 1 ファイル。テストは「解析」と「表示」の印の間の文字列を切り出して `new Function` で読んでいる
  - ファイルの間のやり取りが `self.GptBookmarkOps`・`self.GptApfShim`・`GM_*` などの「グローバルに置いた物」で、読み込む順番（manifest の `js` の並び）に頼っている
  - 型が JSDoc なので書きにくく、`strict: false` のまま。`chrome.*` の型も手で書いている（`types/edge-extension.d.ts`）

## 調べたこと（WXT 0.21.5。2026-12-14）

公式の文書（https://wxt.dev/guide/）と、手元の試作（一時フォルダ。リポジトリには入れていない）で確かめた。

| 調べたこと | 結果 |
| --- | --- |
| 版 | `wxt` 0.21.5（2026-10 に出た）。まだ 0.x で、0.20・0.21 でも大きく変わっている。Node 22 以上、Vite 6〜8、TypeScript 5.4 以上 |
| `key` を残せるか | **残せる。** `manifest: ({ browser }) => ({ ... })` で、Edge・Chrome のときだけ `key` を入れ、Firefox のときは `gecko.id` を入れられた（試作で、出てきた manifest.json に今と同じ `key` が入るのを見た） |
| 版の番号 | `package.json` の `version` から入る。manifest に直接は書かない |
| 出てくる場所 | `.output/chrome-mv3/`（Firefox は `-b firefox` で `.output/firefox-mv2/`、`--mv3` を付けると `firefox-mv3/`）。中は `manifest.json`・`background.js`・`content-scripts/<名前>.js` |
| background | MV3 の Edge では `service_worker`、Firefox では `background.scripts` に、WXT が書き分けた（試作で確かめた）。`importScripts` は要らず、`import` で書ける |
| content script | `entrypoints/<名前>.content.(js|ts)` 1 つが 1 つの content script になり、`defineContentScript({ matches, runAt, main })` で書く。1 つずつ IIFE に組み立てる。同じ部品を `import` すると、それぞれの中に入る（今の `ops.js` のように 2 か所から使える） |
| `browser` | `wxt/browser` の `browser`。Edge では `chrome` そのもの、Firefox では `browser`。0.20 から `webextension-polyfill` はなくなったので、`onMessage` は今と同じく `sendResponse` と `return true` で答える |
| 型 | `@types/chrome` をもとにした型が付く（`types/edge-extension.d.ts` の `chrome.*` の部分は要らなくなる） |
| テスト | Vitest の `WxtVitest()` を使うと、`browser` が作り物（`@webext-core/fake-browser`。保存はメモリーの中）になる。`fakeBrowser.reset()` で毎回まっさらにする |
| 組み立ての速さ・大きさ | 試作（3 つの入口）で 0.3 秒ほど。`node_modules` は約 86 MB |
| 組み立てた物 | ふだんは縮めて（minify）出てくる。Edge の開発者ツールで読みにくいので、縮めない設定にする（下の「形」） |
| 開発の起動（`wxt` / `wxt dev`） | `web-ext` を入れると、別のプロファイルのブラウザを開いて自動で読み込み直す。0.21 から `web-ext` は入れなければ動かない。ふだんの Edge（同期がオンで、本物のブックマークがある）で確かめたいので、使わない |
| Firefox | `data_collection_permissions` を書くようにと警告が出る（2025-11 から新しい拡張機能に必要）。段 4 で書く |

## 決めたこと（2026-12-14）

1. **ZIP の中の拡張機能のフォルダ名も `extension/` に変える。** リポジトリの中と ZIP の中で名前をそろえる
   - 名前を変えると、使う人は Edge で新しいフォルダを読み込み直すことになる。一度「削除」すると、AS Patch Finder の保存（印・手元の版・自動検索の結果）が消える
   - 同じ `key`（同じ ID）なので、削除せずに新しいフォルダを「展開して読み込み」すれば保存は残る（段 0 で確かめた）。この手順を段 1 で README・docs/extension.md・CHANGELOG・Release に書く
2. **組み立てた物（`.output/`）は git に入れない。** ZIP は `release.yml` で組み立てて入れる。リポジトリから直接動かす（開発の）ときは、先に 1 回 `npm run build` する
3. **`package.json` は `extension/package.json` に置く**（拡張機能のフォルダの中で閉じる）。根に置くと、Rust と Node が根で混ざる
4. **テストは Vitest にする（段 2）。** `tests/clean.test.js`（`tools/clean.js`。拡張機能でない）は今の `node --test` のまま残す

## 段 0 で確かめたこと（2026-12-14）

### 同じ `key` で別のフォルダから読み込んだとき、保存は残るか → 残る

作り物の `key` を持つ小さな拡張機能を 2 つのフォルダ（`edge-extension/` と `extension/`。中身は同じで版だけちがう）に置き、一時プロファイルの Edge 160 を Node から CDP で動かして確かめた。ふだんの Edge と本物の拡張機能には触っていない。

| 場面 | 結果 |
| --- | --- |
| `edge-extension/` を読み込み、保存に書く → そのまま `extension/` を「展開して読み込み」する | ID は同じで、読み込み元が `extension/` に替わった。保存は残った |
| 書いたあとに Edge を閉じて起動し直してから、`extension/` を読み込む | 保存は残った |
| 古い `edge-extension/` フォルダを消してから、`extension/` を読み込む | 保存は残った |

- CDP の `Extensions.loadUnpacked` で読み込んだ。設定に残る種類（`location` 4）は、`edge://extensions` の「展開して読み込み」と同じもの
- 一時プロファイルでは、起動し直すと拡張機能が読み込まれなかった。開発者モードの設定が起動のときに外れるため（試し方の事情。ふだんの Edge は開発者モードがオンのまま）
- 使う人への案内：**「削除」は押さない。** 新しい ZIP を展開し、`edge://extensions` で `ludifolio/extension` を「展開して読み込み」する。古い `edge-extension` フォルダは、そのあと消してよい

### 組み立てた物が今と同じに動くか → 段 1 で確かめた（下）

## 段 1 で確かめたこと（2026-12-14）

組み立てた物（`extension/.output/chrome-mv3`）を、段 0 と同じく一時プロファイルの Edge 160 に CDP で読み込み、AS・DLsite のページを CDP の `Fetch` で作り物（架空の作品）のページに差し替えて確かめた。外へ出ないよう、`--host-resolver-rules` で AS・DLsite の名前を 127.0.0.1 に向けた。Ludifolio の代わりに、`/api/as-results` を受けるだけの小さなサーバーを立てた。26 項目すべて今と同じだった。

| 確かめたこと | 結果 |
| --- | --- |
| 読み込み・ID | 読み込めた。ID は今と同じ `kdgnakgbjhejkflgkjcnodfoloahhdjn`（`key` が入っている）。出てきた manifest は、版のほかは前の `manifest.json` と同じ中身 |
| 版の知らせ（ext-version） | `&gpt-ext=` を外す。自分より新しい版なら「古いままです」を出し、同じ版なら出さない |
| 検索結果の整理 | 整理バーが出て、行を読み、最新に印が付く |
| 保存 | `GM_setValue` が `chrome.storage.local` に入る |
| 自動検索と、Ludifolio へ送る | 「開始」で AS を引き、結果を保存し、background が `POST /api/as-results`（合言葉つき）で送った |
| DLsite の作品ページ | AS の結果の箱が出る（最新の版と、手元の版との比べ） |
| ブックマーク係 | パネルに何をするかが出て、「実行する」（人が押したのと同じ入力）で足した。もう一度開くと「当てはまるものはありません」。パネルは閉じた shadow root のまま |
| ページへの漏れ | ページの側に `postMessage` は届かない（下の `noScriptStartedPostMessage`） |

移すときに決めたこと・わかったこと：

- WXT は組み立てのときに `entrypoints/` のファイルを Node で読む。ページやブラウザを触る処理は `main()` の中に入れた（`lib/` の部品は関数にして、`main()` から呼ぶ）
- WXT は content script が始まったことを、ページへ `window.postMessage` で知らせる（拡張機能の ID が入る）。前はページに何も見せていなかったので、`noScriptStartedPostMessage: true` で止めた。`document` へのカスタムイベントは残る（名前に ID が入るので、知らないページからは聞けない）
- ブックマーク係のパネルの入口を `bookmarks.content.js` にすると、根の `.gitignore` の `Bookmarks*`（Windows の git は大文字・小文字を区別しない）に当たって git に入らない（`repo_files.rs` が見つけた）。`bookmark-panel.content.js` にした
- WXT は `chrome` をグローバルに型付けしない（`browser` を `import` する形）。段 1 では `chrome.*` の手書きの型（`extension/types.d.ts`）をそのまま使い、`tsc` は `extension/tsconfig.json`（`.wxt/tsconfig.json` を引き継ぐ）で回す
- テスト（`node --test`）は、`extension/` の ES module を vm の中で動かす小さな読み込み役を `tests/apf-extension.test.js` に置いた（段 2 で Vitest にして消した）。`tests/bookmark-ops.test.js` は Node の `require(esm)` で読む
- Ludifolio は、`extension/manifest.json` があれば `extension/`（ZIP）、なければ `extension/.output/chrome-mv3`（リポジトリ）を拡張機能のフォルダとして見る。置き場の目印は `extension/manifest.json` か `extension/wxt.config.ts`

## 段 2 で確かめたこと（2026-12-14）

拡張機能のテストを Vitest（5.1.2）にし、`extension/tests/` に移した。動きは変えていない（組み立てた物の中身は段 1 と同じ）。

- `extension/vitest.config.ts` で `WxtVitest()` を使う。テストの中では、`chrome`・`browser` が WXT の作り物（`fakeBrowser`）になり、`defineBackground`・`defineContentScript` は自動で読み込まれる。vm の読み込み役は要らなくなった
- `fakeBrowser` の保存（`storage.local`）はメモリーの中にあり、書くと `storage.onChanged` も起きる。`runtime.sendMessage` は同じ中の `runtime.onMessage` に届く。どちらもテストごとに `fakeBrowser.reset()` でまっさらにする
- 送り元（`sender`）を決めて頼むときは、`runtime.onMessage.trigger(msg, sender, sendResponse)` を使う（`sendMessage` だと送り元が空になる）。`runtime.id` は `test-extension-id`
- `fakeBrowser` にないもの：`runtime.getManifest`・`bookmarks.*`（呼ぶと「not implemented」）。版の受け渡しのテストは `getManifest` を足して使う。ページ（`location`・`history`・`document`）は `vi.stubGlobal` で作り物にした
- `vi.unstubAllGlobals()` を呼ぶと、WXT が置いた `chrome` も外れる。呼ばない
- テストのファイル：`as-patch-finder.test.js`（「解析」。印の間の切り出しは段 3 でやめた）・`apf-shim.test.js`（段 3 で `apf-store.test.js` にした）・`background.test.js`・`ext-version.test.js`（前の `apf-extension.test.js` を 3 つに分けた）・`bookmark-ops.test.js`。67 件で、件数は前と同じ
- `tests/clean.test.js`（`tools/clean.js`）は根の `node --test` のまま。CI の `js` は `extension/` で `npm test` を回してから、根で `node --test` を回す

## 段 3 で確かめたこと（2026-12-14）

拡張機能を TypeScript（`strict: true`）にし、`apf.js`（1873 行）を `lib/apf/` に分けた。版は 3.4.0。

- 分け方：`index.ts`（ページを見て始める）・`types.ts`（データの形）・`parse.ts`（解析。画面を触らない）・`store.ts`（保存の写しと `ApfData`。`mutateAuto` はここ）・`fetch.ts`（`background.ts` に頼む通信）・`revisions.ts`（DLsite の更新情報）・`works.ts`（作品の印。どのページでも使う）・`dom.ts`（`el`・バッジ・見た目）・`search-page.ts`・`auto-panel.ts`・`forum-page.ts`・`dlsite-box.ts`。ページの部品には `ApfContext`（保存と更新情報）を渡す。前の 1 つの関数の中の変数は、それぞれの部品の中に閉じた
- `apf-shim.js` と `GM_*` はなくした。保存の写しの仕組み（自分の書き込みが戻るまで取り込まない）は `store.ts` の `openStore` にそのまま移した。保存の中身は前と同じ JSON の文字列で書く（キーも形も変えていない）。1.6.0 までの localStorage から移す所も残した
- 通信は `bgFetch`（届いた・時間切れ・届かなかったを型で返す）にした。前は `onload`・`ontimeout`・`onerror` を渡していた
- 検索結果の行に読んだ結果を持たせるのは、要素のプロパティ（`li._apf`）をやめて `WeakMap` にした
- `innerHTML` の 2 か所（整理バーと、ブックマーク係のパネル）は、要素を 1 つずつ作る形にした。パネルの見た目は `<style>` の `textContent` に入れる
- `chrome.*` は `wxt/browser` の `browser.*` にした。ブックマーク係のパネルの頼みは、`sendMessage` の Promise で受ける（前は `chrome.runtime.lastError` を見ていた）
- `types.d.ts` は消した。データの形は使う所に置いた（`lib/apf/types.ts`・`lib/bookmark-ops.ts`・`lib/apf/fetch.ts`）
- `noUncheckedIndexedAccess`（WXT の初めの設定ではオン）は切った。解析で決まった形の正規表現の結果を `m[1]` のように読む所が多く、全部に確かめを書くと読みにくくなるため
- テストは JavaScript のまま（型は確かめない）。`as-patch-finder.test.js` は `lib/apf/parse.ts` を直接 `import` する。`apf-store.test.js` に、`mutateAuto` が読み直してから書くこと・前の版と同じ JSON の文字列で書くこと・localStorage から移すことのテストを足した（69 件）
- Biome の注意は 13 件から 0 件になった（JSDoc の `any` がなくなった）
- 段 1 と同じく、一時プロファイルの Edge で組み立てた物を作り物のページで動かした。33 項目すべて前と同じだった。段 1 の項目に、次を足した：前の版（3.3.0）の形で入れた保存（印・手元の版・リスト）を読む、自動検索の結果と印を前と同じ JSON の文字列で書く、手で入れた手元の版を上書きしない、整理バーの中身（`innerHTML` をやめた所）、スレッドのページの印と「確認済み」、`GM_*` がもうないこと

## 形

### フォルダ

```
extension/                 ← 今の edge-extension/ のかわり（拡張機能の元）
  package.json             ← 版（manifest の version になる）と依存（wxt・typescript・vitest）。package-lock.json も入れる
  wxt.config.ts            ← manifest（key・権限・host_permissions・名前・説明）と、縮めない設定
  tsconfig.json            ← .wxt/tsconfig.json を引き継ぐ
  entrypoints/
    background.ts          ← 今の background.js
    bookmark-panel.content.ts ← 今の content.js（DLsite の maniax。ブックマーク係のパネル。bookmarks… は .gitignore に当たるのでこの名前）
    apf.content.ts         ← 今の apf-shim.js＋apf.js（AS・DLsite の作品ページ）
    ext-version.content.ts ← 今の ext-version.js（document_start）
  lib/
    bookmark-ops.ts        ← 今の ops.js（判定。画面もブラウザも触らない）
    ext-version.ts         ← 版を比べる・# から外す所
    apf/                   ← 前の apf.js を分けたもの（段 3。中身は「段 3 で確かめたこと」）
      index.ts・types.ts
      parse.ts             ←「解析」の部分（版・日付・作品コード・並べ方）
      store.ts             ← 保存（前の apf-shim.js の写しの仕組み・mutateAuto）
      fetch.ts             ← background に頼む通信（前の GM_xmlhttpRequest）
      revisions.ts・works.ts・dom.ts
      search-page.ts       ← 検索結果の整理（バー・バッジ）
      auto-panel.ts        ← 自動検索のパネル
      forum-page.ts・dlsite-box.ts
  public/icons/            ← 今の icons/（16・32・48・128）
  tests/                   ← Vitest のテスト（段 2）
  .output/・.wxt/・node_modules/   ← .gitignore で外す
```

- `content_scripts` の 3 つのまとまりは、今の `matches`・`run_at` をそのまま `defineContentScript` に移す。今は `ops.js` と `content.js` を 1 つのまとまりで読んでいるが、WXT では `bookmark-panel.content.ts` が `lib/bookmark-ops.ts` を `import` する形になる
- `wxt.config.ts` の manifest は今の `manifest.json` の中身を移す。`key` は Edge・Chrome のときだけ、`gecko.id` は Firefox のときだけ入れる。`bookmarks` の権限も Edge・Chrome のときだけ（Firefox ではブックマーク係を入れない。段 4）
- 組み立ては縮めない（`vite: () => ({ build: { minify: false } })`）。Edge の開発者ツールでエラーの場所を読めるように

### Ludifolio（サーバー）

拡張機能のフォルダを見ている所が 2 つある。どちらも「ZIP では `extension/manifest.json`、開発では `extension/.output/chrome-mv3/manifest.json`」を見るように直す。

- `server/crates/bin/src/main.rs` の `find_app_root`：置き場の目印を `edge-extension/manifest.json` から「`extension/manifest.json`（ZIP）か `extension/wxt.config.ts`（開発）」に変える。開発では組み立てる前でも置き場を見つけられるように、元のほうも目印にする
- `server/crates/app/src/server.rs` の `Paths.extension`：`extension/manifest.json` があればそのフォルダ、なければ `extension/.output/chrome-mv3`。版（`extension_version`）は今と同じく、その `manifest.json` から読む。開発で組み立てていなければ版は読めず、URL に `&gpt-ext=` を付けない（今と同じ扱い）
- 前の ZIP の上に新しい ZIP を展開した人は、古い `edge-extension/` が残る。Ludifolio は `extension/` を先に見るので困らない。Edge が古いほうを読んでいれば、今の「古いままです」の知らせが出る（段 1 で docs に書く）

### テストと確かめ（`repo_files.rs`・CI）

- `repo_files.rs`：版は `extension/package.json` の `version` と `server/Cargo.toml` を比べる。`key` は `extension/wxt.config.ts` の中にあるかを見る。`.gitignore` に当たらないかは `extension/` の元のファイル（`.output`・`.wxt`・`node_modules` を除く）で見る
- CI の `js`：`extension/` で `npm ci`（`wxt prepare` も動く）→ 型（`tsc --noEmit`）→ テスト → `wxt build`（組み立てられるか）。lint（Biome）は `.ts` も見るようにし、`.output`・`.wxt` は外す。`node --check` の行は `tools/*.js` だけにする
- `release.yml`：Node を入れて `extension/` を組み立て、`.output/chrome-mv3/` の中身を ZIP の `ludifolio/extension/` に入れる。版を見る所は `extension/package.json` を読む。`git archive` からは `edge-extension` を外す
- Dependabot：`extension/` の npm を足す（月に 1 回・まとめて 1 つの PR）。WXT は 0.x で、0.21 → 0.22 のような上げでも壊れることがあるので、`wxt` は自動でマージしない（`dependabot-auto-merge.yml` で外す）

## 段（それぞれ PR 1 つ）

| 段 | すること | 動き |
| --- | --- | --- |
| 0 | この設計書と、試作で、同じ `key` の拡張機能を別のフォルダから「展開して読み込み」したとき保存（`chrome.storage.local`）が残るかを確かめる（済み。残る） | 変わらない |
| 1 | （済み。今と同じに動く）WXT に載せる。組み立てた物でブックマーク係と AS Patch Finder が今と同じに動くかも、ここで確かめる（「段 0 で確かめたこと」）。`edge-extension/` を `extension/` に移し、**JavaScript のまま**で WXT の形（`entrypoints/`・`lib/`・`public/`）にする。`importScripts` と `self.Gpt*` のグローバルは `import`・`export` にする。`apf-shim.js` は `apf.content.js` から先に読む形で残す。サーバー・`repo_files.rs`・CI・`release.yml`・README・docs/extension.md・CONTRIBUTING.md・AGENTS.md を直す。テストは `node --test` のまま、読む場所だけ直す（`apf.js` の印の間を読むのも今のまま）。版を上げる | 同じ（ZIP のフォルダ名だけ変わる） |
| 2 | （済み）テストを Vitest にする。`tests/apf-extension.test.js`・`as-patch-finder.test.js`・`bookmark-ops.test.js` を `extension/tests/` へ。`chrome` の作り物（`vm` の中に置く物）は `fakeBrowser` にする | 変わらない |
| 3 | （済み）TypeScript にする。`apf.js` を `lib/apf/` に分け、テストは印の間の切り出しをやめて部品を直接 `import` する。`apf-shim.js` をなくす（`GM_getValue` などをやめ、`lib/apf/store.ts` と `fetch.ts` を直接呼ぶ。保存の写しの仕組みと `mutateAuto` は残す）。`innerHTML`（2 か所）をやめる。`strict: true` にする。`types/edge-extension.d.ts` はデータの形だけを `lib/` の型に移して消す。`chrome.*` を `browser.*` にする | 変わらない（保存のキーと形は変えない） |
| 4 | （後回し）Firefox。AS Patch Finder だけを入れる（下の「Firefox で考えること」） | Firefox で使える |

- 段 1〜3 の間、保存のキー（`apf-*`）と形、Ludifolio との約束（`#gpt-bookmarks=`・`#apf-auto`・`&gpt-ext=`・`/api/as-results` と `X-Owned-Token`）は変えない
- 段 1 は大きいが、動きを変えないので分けない（途中の形では ZIP を作れない）

## Firefox で考えること（段 4。今は書き留めるだけ）

- **ブックマーク係は入れない。** Ludifolio は Edge・Chrome の `Bookmarks` ファイルを読んで何を変えるかを決める。Firefox のお気に入りは別の形（`places.sqlite`）なので、Ludifolio の側から作り直しになる
- **署名が要る。** Firefox のふつうの版は、署名のない拡張機能をずっと入れておけない（「一時的に読み込む」は閉じると消える）。AMO に「一覧に出さない（unlisted）」で出して署名をもらうか、Developer Edition などで署名の確かめを切るか
- **host_permissions は使う人が許す形。** Firefox の MV3 では、入れただけでは `https://www.dlsite.com/*` などに届かないことがある。許してもらう画面か、MV2 で出すかを決める
- `data_collection_permissions`（何を集めるか）を書く。この拡張機能は何も集めない
- 「古いままです」の知らせは `edge://extensions` を案内している。Firefox では `about:debugging` などに変える
- Ludifolio が AS を開くとき、どのブラウザで開くか（今は Edge を前提にしている所がないか調べる）

## やらないこと

- `wxt` の開発の起動（`web-ext` で別のブラウザを開く仕組み）は入れない。`npm run build` して、`edge://extensions` で「再読み込み」を押す今のやり方のまま
- ストアへの公開（Edge アドオン・Chrome ウェブストア）。今は使う人が本人だけで、展開して読み込む形のまま
- 保存のキーと形の作り直し（`apf-auto` などを WXT の `storage.defineItem` にすること）。移すと前の保存を読む仕組みが要る。段 3 のあとで、必要なら別に考える

## 心配なこと

- **WXT がまだ 0.x。** 0.20・0.21 でも出口のフォルダ名・`wxt/testing` の名前などが変わった。版は `package-lock.json` で固定し、上げるときは手で確かめる
- **npm の依存が増える**（約 86 MB）。ZIP には組み立てた物だけを入れるので、使う人には関係ない
- **開発の手間が 1 つ増える。** 拡張機能を変えたら、`npm run build` してから「再読み込み」を押す（今は「再読み込み」だけ）
