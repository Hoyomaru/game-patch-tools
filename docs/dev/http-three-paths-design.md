# HTTP の道順を 3 本だけにし、`-TestApi` をなくす（設計）

2026-12-14 に決めたこと。GPUI の後片付け（A）の 2 つ目。1 つ目（Edge のブックマークを戻す処理を同じプロセスの中にする。[restore-in-process-design.md](restore-in-process-design.md)・#117）がマージされてから始める。

## なぜ変えるか

- 画面は GPUI の窓になり、同じプロセスの中で型のある操作（`server::run` と各ファイルの `pub fn`）を呼ぶ（`server/crates/gui/src/api.rs`）。HTTP の道順は使わない
- ふだんの exe が HTTP で受けるのは 3 本だけ（`POST /api/as-results`・`POST /api/show`・`GET /api/ping`。`web::open_over_http`）。拡張機能が使うのは `as-results` だけ
- それでも app には道順が 62 本あり、残りの 59 本はテストのためだけにある
  - `server/crates/app/tests/` は `dispatch` に JSON を送って確かめている（`srv.api("POST", "/api/…")`）
  - `server/crates/bin/tests/server.rs` は exe を `-TestApi` 付きで起動し、HTTP で全部の道順を使っている
- そのために、次のものが二重になっている
  - 道順ごとの「JSON を読んで型のある関数を呼ぶ」所（`post_…`・`get_…`。各ファイルの `register`）と、道順の表（`Route`・`Seg`・`Req`・`Reply`）
  - テストが見ているのは HTTP の JSON の形で、画面が使う型（`SettingsView`・`Restored` など）ではない。型のある操作の守り（`server::run`）は `typed_ops.rs` が「HTTP と同じ答えか」で別に確かめている
  - `-TestApi` という、ふだんは使わない入口（ふだんと違う形の exe をテストしている）

## 決めたこと

1. **app が受ける道順は 3 本だけにする。** `as-results`・`show`・`ping` のほかの道順（59 本）と、その「JSON を読む」所を消す
   - `dispatch` は 3 本を `match` で分ける形にし、道順の表（`Route`・`Seg`・`Req`・`Reply`・`Handler`・`App::route`）をなくす。ほかは今と同じく 404「その操作はありません」
   - 要求の確かめ（Host・合言葉・Origin）、終わる途中は変える操作を断る（409）、中身を読めなければ 400、は今と同じ
   - `web::open_over_http` と、`http` の入口の「受けない道順は 404」は、`dispatch` が同じことをするのでなくす
   - クエリ（`Incoming.query`・`parse_query`）は 3 本とも使わないのでなくす
   - 裏の処理の後始末（`App::finisher`）は道順でないので残す。各ファイルの `register` は後始末を足すだけになる（名前を `register_finishers` にする）
2. **`-TestApi` をなくす。** `Args.test_api` と、引数の読み取りから消す。テストの exe も、ふだんと同じ形で起動する
3. **app のテストは、画面と同じ型のある操作で確かめる。** `srv.api("POST", "/api/updates/rename", …)` は `srv.run(|a| updates::rename_version(a, "RJ…", "v1.10"))` のようにし、答えは JSON の名前でなく型の項目で見る（`r["row"]["fixed"]` → `r.row.fixed`）
   - HTTP の 3 本（拡張機能の `as-results`・2 つ目の起動の `show`・`ping`）と、要求の確かめは、今と同じく `dispatch` を通して確かめる
   - 道順にしかない確かめ（JSON の項目がない・型が違うと 400、など）は、型があるので起きなくなる。そのテストは消す
4. **道順にしか中身がないものは、画面が使っていなければ消す。** 使っていれば型のある関数に移す
   - 今わかっているもの：`GET /api/nav`（メニューの数。画面は使っていない）、`GET /api/jobs/current`（画面は `app.jobs.current()` を直に読む）、`POST /api/quit`（下の 5）
   - 実装のとき道順を 1 本ずつ見て、表（下の「道順の行き先」）を埋めながら進める
5. **exe のテスト（`bin/tests`）は、exe でないと確かめられないことだけにする。** 終わらせ方は「終了」（`POST /api/quit`）の代わりに、合図を止めて `-IdleSeconds` で終わらせる（窓のない exe のふだんの終わり方）。終わらなければ今と同じく止める（kill）
   - 「終了」をテストのためだけに残すことはしない。窓のある exe は窓を閉じて終わり、窓のない exe（`-NoBrowser`）は合図が途絶えて終わる
6. **裏の処理の結果を JSON で持つ所（`core/src/jobs.rs`）は変えない。** 型のある受け取り（`JobId<R>::result`）がもうあり、作り直しはこの作業に入れない。HTTP に渡すためという説明だけ直す

## 形

### app（`server/crates/app/src/`）

- `server.rs`

```rust
pub fn dispatch(app: &App, r: Incoming) -> Outgoing {
    // 要求の確かめ（今と同じ）
    // 終わる途中は、ping のほかは断る（as-results・show は変える操作。今と同じ）
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/api/ping") => …,          // 今の register_core の中身
        ("POST", "/api/show") => …,
        ("POST", "/api/as-results") => …,   // 中身を読んで updates::receive_as_results を呼ぶ
        _ => Outgoing::error(404, "その操作はありません"),
    }
}
```

- `updates.rs`：`post_as_results` の中身を `pub fn receive_as_results(app, Option<&Value>) -> Result<usize, ApiError>` にして、`dispatch` から呼ぶ。送られる形（`head`・`rows`・`done`）と読み方（名前の大文字小文字を区別しない・`done` は文字の `"true"` も受ける）は変えない（拡張機能は変えない）。実装では型にせず JSON のまま読む（読み方を前と同じにするため）
- ほかのファイル（`settings`・`check`・`updates`・`import`・`library`・`tools`・`bookmark_tools`・`shell`・`version_check`）：`post_…`・`get_…`・`put_…` を消し、`register` を `register_finishers` にする（後始末のないファイルは `register` ごと消す）
- `server.rs` の `job_status`・`job_cancel`・`ping` は、画面が使うので残す

### http（`server/crates/http/src/lib.rs`）

- `!app.args.test_api && !web::open_over_http(…)` の所を消し、全部 `dispatch` に渡す。「要求を受けたら合図とみなす」は今と同じ（404 の要求は合図にしない、も今と同じになるように、`dispatch` の答えが 404 なら数えない）

### テストの部品

- `app/tests/common/mod.rs` の `Srv` に、型のある操作を呼ぶ部品を足す

```rust
impl Srv {
    /// 読むだけの操作（server::run。changes = false）。失敗なら止める
    pub fn read<T>(&self, f: impl FnOnce(&App) -> Result<T, ApiError>) -> T;
    /// 変える操作（changes = true）。失敗なら止める
    pub fn write<T>(&self, f: impl FnOnce(&App) -> Result<T, ApiError>) -> T;
    /// 断られる文言（失敗しなければ止める）
    pub fn refused<T: Debug>(&self, f: impl FnOnce(&App) -> Result<T, ApiError>) -> String;
    /// 裏の処理を始めて終わるまで待ち、型のある結果を返す（失敗・やめたなら止める）
    pub fn job<R: JobResult>(&self, f: impl FnOnce(&App) -> Result<JobId<R>, ApiError>) -> R;
    /// 裏の処理を始めて終わるまで待ち、様子ごと返す（失敗・やめたを確かめるとき）
    pub fn job_view<R>(&self, f: …) -> (JobId<R>, JobView);
}
```

- `send`・`send_with`・`api`・`get`・`job_wait`・`enc` は、3 本と要求の確かめのテストで使う分だけ残す
- `bin/tests/common/mod.rs`：`Server::start` から `-TestApi` を外し、`start_plain` はなくす（同じになる）。`stop` は `POST /api/quit` をやめ、合図を止めて終わるのを待つ（`-IdleSeconds` の間。終わらなければ kill）。`job_wait`・`new_updates_data`・`head`・`row`・`tsv`・`new_check_data`・`new_test_bookmarks` は使わなくなれば消す

## テストの行き先

### `bin/tests/server.rs`

| 今の確かめ | 行き先 |
|---|---|
| 合言葉つきの ping は 200・合言葉なしは 403・古い合言葉は 403・Host が localhost は 403（理由は JSON） | 残す（本物の HTTP の頭を見る） |
| 画面のファイル・知らない API は 404 | 残す（`http_only_three_paths` とまとめる） |
| 知らない job は 404・`/api/jobs/current` | なくす（道順がなくなる。様子を聞く型のある操作は app のテストにある） |
| 2 つ目は待ち受けずに終わる・窓を開く 2 つ目は show を頼む | 残す |
| quit で終わり、lock が消える | 合図を止めて `-IdleSeconds` で終わり、lock が消える、にする（`idle_ends_server` とまとめる） |
| ふだんの HTTP で受けるのは 3 本だけ（`http_only_three_paths`） | 残す。ほかの道順も 404 になるのを、今の 6 本で確かめる |
| 同時に 2 つ起動しても 1 つだけ動く・port がふさがっていれば 1 で終わる | 残す |
| 設定ファイルが壊れていても止まらない | `app/tests` に移す（`Srv::start` で同じことが起きる。ping の `broken` と、`settings::current`・`settings::update`） |
| 更新の API（終了するときに書く・起動し直したあとも見る） | `app/tests` に移す。終了は `start_watching` と `life().running = false`、起動し直しは同じ置き場で `Srv` を作り直す。前の起動の合言葉で断るのは `dispatch` で確かめる |
| レビューで見つかったこと：CSP が付く | 残す（ping で見る） |
| 同：合図でなくても要求があるあいだは止まらない | 残す。合図でない要求は `as-results`（今は `/api/settings`） |
| 同：check を始めると調べている途中になり、done で終わる・版を直したあとも戻すための記録が残る | `app/tests` に移す |

exe のテストの port は今と同じ 18820〜18829 の中で使う（足すものはない）。

### `app/tests/`

| ファイル | 直すこと |
|---|---|
| `common/mod.rs` | 上の部品を足す。使わなくなったものを消す |
| `server_api.rs` | 要求の確かめ・3 本・終わる途中の 409・「終了」の待ち方は残す。ほかは型のある操作に |
| `typed_ops.rs` | 「HTTP と同じか」がなくなるので、ファイルをなくす。守りのテスト（`guards_like_dispatch`）は `server_api.rs` に、ほかは各ファイルに移す（同じ確かめが各ファイルにあれば消す） |
| `library.rs`・`playtime.rs`・`version_check.rs`・`import.rs`・`folders.rs`・`bookmark_api.rs`・`edge_restore.rs` | 型のある操作に。確かめる中身（ファイルが変わる・断る文言・数）は変えない |

道順の JSON の名前（`camelCase`）は、拡張機能に渡す `as-results` のほかは、どこにも出なくなる。型の `#[serde(rename_all = "camelCase")]` は、裏の処理の結果を JSON で持つ（6）ので残す。

## 道順の行き先

実装のとき埋める。「型のある関数」が「なし」のものは、画面が使っていなければ消し、使っていれば作る。

| 道順 | 型のある関数 | 行き先 |
|---|---|---|
| `GET /api/ping`・`POST /api/show`・`POST /api/as-results` | `ping`・（なし）・`receive_as_results`（作る） | 残す |
| `POST /api/quit` | なし | 消す（終わり方は窓を閉じる・合図が途絶える） |
| `GET /api/jobs/current`・`GET /api/jobs/{id}`・`POST /api/jobs/{id}/cancel` | `app.jobs.current()`・`job_status`・`job_cancel` | 道順だけ消す |
| `GET /api/nav` | なし | 消す（画面は使っていない） |
| ほかの 53 本 | あり（`gui/src/api.rs` が呼んでいるもの） | 道順だけ消す |

## 直す文書

- `CONTRIBUTING.md` の「ファイル」の表：`server/crates/http/` の説明（`-TestApi`）、`app/tests/` と `bin/tests/` の説明、この設計書を足す
- `AGENTS.md`：「HTTP の振る舞いは `app/tests/`（dispatch を直接呼ぶ）」を「型のある操作と HTTP の 3 本は `app/tests/`」に直す
- `docs/dev/gpui-migration-design.md`：段 8 の「テストは `-TestApi`」の所に、なくしたこととこの設計書へのリンクを足す
- コメント：`core/src/jobs.rs`（HTTP にそのまま渡す）・`http/src/lib.rs`・`web.rs`・`server.rs`
- 使う人に見える変更はない（ふだんの exe が受ける道順は同じ）。CHANGELOG には書かない

## 進め方

PR を 3 つに分ける（どれも、全部のテストが通る形でマージする）。設計書は別の PR で先に入れる。拡張機能は変えないので、拡張機能の版は上げない。

1. **テストの部品と、軽いファイル**：`Srv` の部品を足し、`library.rs`・`playtime.rs`・`version_check.rs`・`import.rs`・`server_api.rs` を型のある操作にする（道順はまだ残っている）
2. **残りのファイル**：`folders.rs`・`bookmark_api.rs`・`edge_restore.rs`・`typed_ops.rs` を型のある操作にし、`bin/tests/server.rs` から移すものを `app/tests` に移す
3. **道順を消す**：59 本の道順と「JSON を読む」所・道順の表・`-TestApi` を消し、`dispatch` を 3 本にする。`bin/tests` を `-TestApi` なしにする。文書を直す

手で確かめること：ふだんの exe で、拡張機能の AS Patch Finder の結果が届く（更新の画面に出る）。2 つ目の起動で窓が前に出る。
