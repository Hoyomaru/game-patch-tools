# AGENTS.md — ludifolio

AI のエージェント（Claude Code・Codex など）がこのリポジトリで作業するときの手引き。Claude Code は `CLAUDE.md` からこのファイルを読む。
決まった作業の手順は `.claude/skills/`（版を出す・PR を出す・画面を写す）、人が AI に頼むときの例は `docs/dev/prompts.md` にある。

Ludifolio（Rust の `Ludifolio.exe`（`server/`）。画面は GPUI の窓で、HTTP は拡張機能などのための 3 本だけ受ける。PowerShell 5.1 は git で入れた人の起動 `owned-start.ps1` とテストだけ）と、Edge の拡張機能「Ludifolio」（`edge-extension/`。AS Patch Finder とブックマーク係。AS Patch Finder は前は Tampermonkey のユーザースクリプト）。
使い方は README.md と docs/、ファイルの役割・文字コード・テストは CONTRIBUTING.md にある。触る前にそこを読む。

## 確かめるコマンド

変えたら push の前にこれを通す（CI と同じもの）。

```
powershell.exe -NoProfile -ExecutionPolicy Bypass -File test.ps1   # node のテスト、サーバーの exe の組み立て、Pester（owned-start。数秒）
powershell.exe -NoProfile -ExecutionPolicy Bypass -File test.ps1 -Filter owned-start   # 1 ファイルだけ
node --test "tests/*.test.js"   # JS だけ
```

Rust 版のサーバー（`server/`）を変えたら、CONTRIBUTING.md の「テスト」にある Rust のコマンド（fmt・clippy・test）も通す。サーバーのテストは全部 Rust で、`cargo test` で回る。HTTP の振る舞いは `server/crates/app/tests/`（exe を起動せず dispatch を直接呼ぶ）、exe そのものの動き（起動・二重起動・終了・`-Restore`）は `server/crates/bin/tests/`（cargo が組み立てた exe を起動する）。

## 進め方

- main へ直接 push しない（ルールセットで止まる）。ブランチを切って PR を作る。
- 必須のチェック `js`・`build`・`rust`・`pester`・`linux` が通ると auto-merge でマージされる（`gh pr merge --auto --squash`）。テストが落ちている PR に auto-merge を付けない。
- squash でマージされ、PR のタイトルと本文がそのままコミットになる。タイトルは「領域：何をするか（補足）」、本文は「## 内容」と「## 確かめたこと（手元）」。
- Dependabot の PR は、メジャー以外は CI が通れば自動でマージされる（`.github/workflows/dependabot-auto-merge.yml`）。
- 文章（README・docs・コメント・PR）は日本語で、むずかしい言葉を避けて書く。ファイルを足したら CONTRIBUTING.md の「ファイル」の表も直す。
- 使う人に見える変更は、CHANGELOG.md の「未リリース」に書く。版を上げたら、Release（タグと GitHub の Release）も出す（`.claude/skills/release`）。
- 画面の画像やテストのデータは、作品名・表紙・番号をすべて作り物にする。画面を写すときは、ほかの窓が写らない方法で写す（`.claude/skills/screenshot`）。

## 気をつけること

- サーバーは Rust 版（`server/`。組み立てた物を `Ludifolio.exe` の名前で置く）だけ。前の PowerShell 版は消した（git の履歴にある）。Rust のコメントに出てくる `owned-*.ps1` の名前は、元にした前の版のもの。`web/…`（ブラウザの画面。段 8 で消した）の名前も同じく、git の履歴にある前の版のもの。
- PowerShell（`owned-start.ps1`・`test.ps1`・テスト）を動かすのは **Windows PowerShell 5.1**（pwsh ではない）。7 だけの書き方（`??`・`?.`・三項演算子・`ForEach-Object -Parallel` など）は使わない。
- `*.ps1` は **UTF-8（BOM 付き）・CRLF**。BOM がないと 5.1 が CP932 として読んで日本語が化ける。CI が BOM と構文を確かめる。
- テストは **Pester 3.4**（Windows に最初から入っている版）の書き方。Pester 5 の `BeforeAll`・`-ForEach`・`Should -Be` の形は使えない。
- exe を起動するテスト（`server/crates/bin/tests/`）は、テストごとに別の port を使う（同じプロセスの中で同時に動く）。新しく足すときもほかと重ならない port にする（今は 18810・18820〜18829）。
- 「名前で待つ・終わらせる」プロセスの作り物は、Rust のテストの部品 `server/crates/bin/tests/common/mod.rs` の `FakeWait` を使う（PING.EXE を毎回ちがう名前で写す）。`ping` をそのまま名前で扱うと、同時に回るほかのテスト（遊んだ時間の作り物も ping）を止めてしまう。
- サーバーのテストは Rust（`server/` で `cargo test`。CI の `rust`）。Pester（CI の `pester`）に足すのは、PowerShell（`owned-start.ps1`）のテストだけ。
- テストにドライブ文字（`E:` など）を決め打ちしない（CI で落ちる）。
- 個人のデータ（`.gitignore` に並んでいるもの：設定・ライブラリの目録・ブックマークの写し・セーブの退避など）はコミットしない。テストのデータは作り物（架空の作品名・番号）だけを使う。
- `bookmark-backups/` は「消したブックマーク＝持っている作品」の判定に使う。片付けや削除を勝手にしない。
- 拡張機能（AS Patch Finder の本体 `edge-extension/apf.js` を含む）を変えたら `edge-extension/manifest.json` の `version` を上げる（`server/Cargo.toml` の `[workspace.package]` の `version` も同じ版にする。ちがうと `repo_files.rs` が落ちる）（Ludifolio がこの版を URL に付け、↻ し忘れた拡張機能が「古い」と知らせる）。Tampermonkey 版の `as-patch-finder.user.js` と、そこから保存を移す仕組み（`apf-flag.js`・`apf-migrate.js`）は消した（引っ越し用の最後の版 2.1.0 はタグ `v2.1.0` にある）。
- `edge-extension/manifest.json` の `key` は消さない・作り直さない（拡張機能の ID が変わり、保存が読めなくなる。`repo_files.rs` が確かめる）。
- AS Patch Finder の保存（`auto`）を変えるときは、必ず `mutateAuto(a => …)` を通す（読み直してから書く）。`auto` を直接書き換えて保存すると、AS のタブを 2 つ開いたときに、もう片方の結果や設定を消す。
- PowerShell で `$x = if (...) { @(...) } else { ... }` のように、if の式で配列を代入しない。1 件だけのとき `@(古い, 新しい)` のような組がほどけて 2 件に見える。if の中で別々に代入する。
- 「開けないフォルダ」のテストを作るときは、`icacls` で自分に読めない（deny）を付けて作り、`finally` で外す。外さないと一時フォルダ（TestDrive など）を消せない。
