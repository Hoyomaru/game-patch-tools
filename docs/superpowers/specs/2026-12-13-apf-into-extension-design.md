# AS Patch Finder を拡張機能にまとめる 設計（済み：2026-12-13）

2026-12-13

## 目的と理由

いまは、ブラウザに入れる物が 2 つある。

- AS Patch Finder（Tampermonkey のユーザースクリプト。`as-patch-finder.user.js`）
- 所持チェック ブックマーク係（Edge の拡張機能。`edge-extension/`）

ユーザーの望みは「入れる物・管理する物を 1 つにしたい」。そこで AS Patch Finder を拡張機能の中に移し、Tampermonkey を使わなくて済むようにする。

## ねらい・やらないこと・失敗とみなすこと

ねらい
- 拡張機能 1 つで、今の AS Patch Finder とブックマーク係の両方ができる
- 今の AS Patch Finder の結果・印・手元の版・設定を、なくさずに移す
- 所持チェックを新しくしたとき、拡張機能が古いままなら気づける

やらないこと
- Chrome ウェブストア・Edge アドオンへの公開（今までどおり「展開して読み込み」で入れる。AS を扱うので審査で止められるおそれもある）
- 機能を足すこと（まず今と同じ動きにする。AS の画面からブックマークを直接動かすなどは、移し終えてから別に考える）
- Edge 以外のブラウザでの確認（Chromium 系なら動くはず）

失敗とみなすこと（動いていても）
- 移すときに、Tampermonkey にあった結果・印・手元の版が消える、または一部だけ移る
- 両方が入っている間に、AS のページにパネルが 2 つ出る。または、両方が同じ保存を取り合って結果が消える
- AS のページや DLsite のページのスクリプトから、ブックマークの書き換えを起こせる（今の守りが弱くなる）
- DLsite の API・`127.0.0.1`（所持チェック）・AS 以外に通信する
- 2 つのタブで開いたとき、もう片方の結果や設定を消す（今の `mutateAuto` の守りが働かない）

## いまの形（変わるところ）

| | AS Patch Finder（今） | 拡張機能（今） | まとめた後 |
|---|---|---|---|
| 更新 | Tampermonkey が GitHub から自動で取る | 手で ↻ | 所持チェックと一緒に新しくなり、手で ↻ |
| 動くページ | AS の search・forums・threads、DLsite の作品ページ | DLsite の maniax（`#gpt-bookmarks=` のときだけ） | 両方 |
| 保存 | `GM_getValue`/`GM_setValue`（読むのは同期） | なし | `chrome.storage.local` |
| 通信 | `GM_xmlhttpRequest`（DLsite の更新情報、所持チェックへ結果を POST） | なし | service worker の `fetch` |
| 権限 | `@connect www.dlsite.com`・`127.0.0.1` | `bookmarks` | `bookmarks`・`storage` と、host_permissions に AS・`www.dlsite.com`・`http://127.0.0.1/*` |

## 決めたいこと（案と、勧めるもの）

### 1. 保存（いちばん大きい）

AS Patch Finder は `loadStore`・`readMap`・`mutateAuto` が**同期で読む**前提で書かれている。`chrome.storage` は非同期。

| 案 | 中身 | 良いところ | 悪いところ |
|---|---|---|---|
| **A. 代わりの層を挟む（勧める）** | 起動時に `apf-*` を `chrome.storage.local` からまとめて読み込んでおき、読むのは手元の写しから同期で返す。書くときは写しと `chrome.storage.local` の両方に書く。`chrome.storage.onChanged` で、ほかのタブの書き込みを写しに取り込む | 本体のコードをほとんど変えずに済む。Tampermonkey の `GM_getValue` も中身は同じ作り（写し＋変更の知らせ）なので、2 つのタブの守りは今と同じ程度 | 起動を写しの読み込みのあとまで待たせる |
| B. 全部を非同期に書き直す | `await` を全体に入れる | 素直 | 書き直しが大きく、`mutateAuto` の守りを作り直すことになる |

### 2. 通信

content script からほかのサイトには直接つなげない（CORS で止まる）。`GM_xmlhttpRequest` と同じ形の関数を content script に置き、中身は service worker に頼んで `fetch` してもらう。service worker が受け付ける行き先は、DLsite の更新情報の API と `http://127.0.0.1:<port>/api/as-results` だけにする（ほかの行き先は断る）。

### 3. Tampermonkey からの引っ越し

拡張機能から Tampermonkey の保存は読めない。

| 案 | 中身 | 良いところ | 悪いところ |
|---|---|---|---|
| **A. 最後のユーザースクリプトが渡す（勧める）** | 拡張機能は AS のページで `<html>` に印（例：`data-apf-ext="<版>"`）を付ける。最後の版のユーザースクリプト（2.1.0）はその印を見たら、保存を全部ページへ渡して、自分はパネルを出さずに止まる。拡張機能は受け取った中身を見せ、「移す」を押されたら（`isTrusted` のときだけ）保存する | 手間がいちばん少ない。パネルが 2 つ出ることもない | ページのスクリプトからも偽の中身を渡せる。押す前に件数を見せ、押したときだけ移すことで防ぐ（中身は結果と印だけで、ブックマークには触らない） |
| B. ファイルで渡す | ユーザースクリプトに「全部を書き出す（JSON）」、拡張機能に「読み込む」を足す | 確実 | 手順が多い |

移し終えたら、Tampermonkey のスクリプトを消してよいことを画面で知らせる。

### 4. 更新に気づく

拡張機能は自動では新しくならない。所持チェックが AS や DLsite を開くときの `#` に、所持チェックの中の `edge-extension/manifest.json` の版を付ける。拡張機能は自分の版と比べ、古ければ「`edge://extensions` で ↻ を押してください」と出す。

### 5. ブックマーク係の守りは今のまま

- 書き換えは `#gpt-bookmarks=` で開いた DLsite の maniax のページで、閉じた shadow root の中の「実行する」を `isTrusted` で押したときだけ
- AS Patch Finder の部分からは、ブックマークの書き換えを頼めないようにする（service worker の受け口を分け、送り元のページと種類で断る）

## ファイルの置き方（案）

```
edge-extension/
  manifest.json      … 版を上げる・権限と content script を足す
  background.js      … ブックマーク（今のまま）＋通信と保存の受け口
  ops.js / content.js … ブックマーク係（今のまま）
  apf-shim.js        … GM_* の代わり（保存の写し・通信）
  apf.js             … 今の as-patch-finder.user.js の本体（「解析」「表示」の印はそのまま）
```

- `tests/as-patch-finder.test.js` は読むファイルを `edge-extension/apf.js` に変えるだけで済むようにする
- `as-patch-finder.user.js` は引っ越し用の 2.1.0 を最後に出し、しばらく残してから消す（使っている人がいれば、2.1.0 が拡張機能へ案内する）
- 拡張機能の名前は「所持チェック ブックマーク係」から「Game Patch Tools」に変える。展開して読み込んだ拡張機能は ID がフォルダの場所で決まるので、名前を変えても入れ直しはいらない

## 進め方（段に分ける）

1. 拡張機能に `apf-shim.js` と `apf.js` を足し、AS と DLsite の作品ページで今と同じに動く（保存は空から）
2. 引っ越し：ユーザースクリプト 2.1.0（印を見たら渡して止まる）と、拡張機能の受け取り
3. 所持チェックからの版の受け渡しと「古い」の知らせ。README（入れ方・ファイルの表・Tampermonkey の節）を直す
4. しばらくしてから `as-patch-finder.user.js` を消す

## ユーザーが決めたこと（2026-12-13）

- Tampermonkey 版を使っているのはユーザーだけ。なので段 4 は、引っ越しを確かめたらすぐ行ってよい（段 3 と一緒でもよい）
- 拡張機能の名前は **Game Patch Tools**。今の「所持チェック ブックマーク係」と呼んでいる所（manifest・content.js の見出し・README）は、段 1 で一緒に直す
- アイコンは `edge-extension/icons/icon{16,32,48,128}.png`。青い角丸の四角に、斜めの絆創膏（パッチ）と、真ん中にチェックを描いた。manifest の `icons` には段 1 で書く

## 段 1 でしたこと（2026-12-13）

- 拡張機能を 2.0.0 にし、名前・アイコン・権限（`storage`・`unlimitedStorage`、host_permissions は `https://www.dlsite.com/*` と `http://127.0.0.1/*`）と、AS Patch Finder の content script を足した
- `apf.js` は `as-patch-finder.user.js` 2.0.0 の中身そのもの。違いは頭の説明と、`self.GptApfShim.ready.then(...)` で保存の写しを読み終えてから動くことだけ
- `apf-shim.js`：自分の書き込みがまだ `onChanged` で戻ってきていない間は、ほかの知らせで写しを古い値に戻さない（続けて保存したとき、前の保存の知らせで `mutateAuto` が古い値を読まないように）。保存を読めなければ始めない
- `background.js`：`apf-fetch` の頼みは、AS か DLsite の作品ページの content script からだけ受ける。GET は DLsite の fetchRevision だけ、POST は AS のページから `http://127.0.0.1:<port>/api/as-results` だけ（ヘッダーは `Content-Type`・`X-Owned-Token` だけ、cookie は送らない、転送はたどらない）。ブックマーク係の plan・apply とは受け口を分けた
- テスト：`tests/as-patch-finder.test.js` は `edge-extension/apf.js` を読む。`tests/apf-extension.test.js` で写しと受け口を試す
- `as-patch-finder.user.js` は変えていない（段 2 で 2.1.0 にする）。それまでは、試すときに Tampermonkey のほうを止める

## 段 2 でしたこと（2026-12-13）

- 拡張機能を 2.1.0、ユーザースクリプトを 2.1.0 にした
- `apf-flag.js`（document_start）：AS と DLsite の作品ページの `<html>` に `data-apf-ext="<拡張機能の版>"` を付ける。ユーザースクリプトは document-idle に動くので、必ずこの印のあとになる
- ユーザースクリプト 2.1.0：頭で印を見て、あれば止まる。AS のページでは `<html>` に `data-apf-userscript="2.1.0"` を付け、`apf-migrate-request`（detail は頼みごとの番号）が来たときだけ、`apf-migrate-data` の detail に `{ nonce, from, values }` を JSON の文字列で返す。`values` は `apf-auto`・`apf-marks`・`apf-local`・`apf-rev` を GM_getValue のまま（JSON の文字列）。ロック（`apf-auto-lock`）は渡さない。ページの localStorage にある `apf-state`（整理バーの設定）は、拡張機能からも同じものが読めるので渡さない
- `apf-migrate.js`：AS のページで `data-apf-userscript` を見つけたら（あとから付くこともあるので MutationObserver で待つ）、閉じた shadow root の知らせを左下に出す。「中身を確かめる」（isTrusted）で頼み、届いた中身を確かめて（知らない種類は捨てる・どれも JSON の物であること）件数を見せる。「移す」（isTrusted）で `chrome.storage.local` に入れ、`gpt-apf-migrated` に移した時刻を残す。移したあともユーザースクリプトが残っていれば「消してください」と出す
- 中身はページの DOM の出来事で受け渡すので、AS のページのスクリプトからも見える・偽れる。偽りは件数を見せてから押したときだけ移すことで防ぐ。見えるのは、頼んだ 1 回だけ（中身は作品コード・スレッドの URL・印・手元の版で、作品コードは自動検索で AS にもともと送っている）
- 移したあと、開いているタブの apf.js は古い写しのままのことがあるので、読み込み直してもらう

## 段 3 でしたこと（2026-12-13）

- 版の受け渡しは、URL の `#` の**最後**に `&gpt-ext=<版>` を付ける形にした。`#apf-owned=…&apf-return=<port>.<合言葉>` の後ろ・`#gpt-bookmarks=<JSON を %xx にしたもの>` の後ろ（JSON の中の `&` は `%26` になっているので取り違えない）・`#apf-auto=…` の後ろ
  - サーバー：`Paths::extension_version`（`edge-extension/manifest.json` の version。数字と `.` だけ）と `with_extension_version`。付けるのは「AS で更新を調べる」の URL（`updates.rs`）と、ブックマーク係を開く URL（`check.rs` の `post_op_open`。照らし合わせとブックマークの画面の両方がここを通る）。`GET /api/check` に `extensionVersion` を足し、照らし合わせの「持っていない作品を AS で検索」（`web/pages/check.js`）も付ける
  - 拡張機能：`ext-version.js`（document_start。AS の search と DLsite の maniax）が、ページ（`apf.js`・`content.js`）が `#` を読む前に外し（`history.replaceState`）、自分の版より新しければページの上に知らせる
  - ユーザースクリプト 2.1.0 も、拡張機能がないときは読む前に外す（`apf-return` の形を確かめるところで、後ろに何か付いていると送り先なしになるため）
  - ↻ していない 2.0.0 より前の拡張機能（ブックマーク係だけのもの）は `&gpt-ext=` を知らないので、`#gpt-bookmarks=` を読めずに何も出さない。今回の更新では、どのみち ↻ が要る（README に書いた）
- README：AS Patch Finder の節を拡張機能の節にした（入れ方はブックマーク係の節と共通、引っ越しの手順、更新の出し方）。CLAUDE.md の「`@version` を上げる」を「manifest の version を上げる」にした

## 段 4 でしたこと（2026-12-13）

- 段 1〜3 を 1 つの PR（#49）で main に入れ、タグ `v2.1.0` と Release を作ってから、`as-patch-finder.user.js` を消した
- 引っ越しは、まだ済んでいなくてもできる。ユーザースクリプト 2.1.0 を `https://raw.githubusercontent.com/Hoyomaru/game-patch-tools/v2.1.0/as-patch-finder.user.js` から入れ直す（README に書いた）。main の URL は無くなるので、Tampermonkey の自動更新は失敗するだけで、入っている版はそのまま動く
- `apf-flag.js`・`apf-migrate.js` は残す（引っ越しが済むまで要る。済んだら消してよい）
- ci.yml の構文の確かめから、リポジトリ直下の `*.js` を外した（直下に .js が無くなり、`*.js` がそのままの文字で残って落ちるため）
- テスト：ユーザースクリプトを読み込むテストは消し、2.1.0 が返す形を受け取り側で読めるかのテストに置き換えた
