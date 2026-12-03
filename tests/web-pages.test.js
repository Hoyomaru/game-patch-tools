// Web の画面（web/pages/*.js）の書き方の決まりのテスト。DOM を使わず、ファイルの中身を見て確かめる。
// 実行: node --test "tests/*.test.js"（Node.js 22 以上）
'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const pagesDir = path.join(__dirname, '..', 'web', 'pages');
const pages = fs.readdirSync(pagesDir).filter(f => f.endsWith('.js'));

test('ブックマークの書き換えを待つ欄（opBox）は、画面を開いたときに 1 度だけ作る', () => {
  // runBookmarkWrite・makeAsk は、渡された欄に「済んだ／やめる」を出して押されるのを待つ。
  // 描き直しで欄を作り直すと、待っている欄が画面から外れて押せなくなり、処理が止まったままになる
  for (const f of pages) {
    const src = fs.readFileSync(path.join(pagesDir, f), 'utf8');
    if (!/\bopBox\b/.test(src)) continue;
    assert.ok(/\bconst opBox = el\(/.test(src), `${f}: opBox は const で 1 度だけ作る`);
    const reassigned = src.split(/\r?\n/).map((line, i) => [i + 1, line])
      .filter(([, line]) => /\bopBox\s*=(?!=)/.test(line) && !/\bconst opBox\s*=/.test(line));
    assert.deepEqual(reassigned.map(([n]) => `${f}:${n}`), [], `${f}: opBox を作り直している`);
  }
});
