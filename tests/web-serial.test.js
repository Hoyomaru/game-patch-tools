// 画面の「1 つずつ順に動かす」仕組み（web/lib/serial.js）と、設定の画面の保存の書き方のテスト。
// 実行: node --test "tests/*.test.js"（Node.js 22 以上）
'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { pathToFileURL } = require('node:url');

const load = () => import(pathToFileURL(path.join(__dirname, '..', 'web', 'lib', 'serial.js')).href);
const sleep = ms => new Promise(r => setTimeout(r, ms));

test('重なった呼び出しは前のものが終わってから動き、前の結果を使える', async () => {
  const { serial } = await load();
  const run = serial();
  let list = ['A'];
  // 先のものは遅く、あとのものはすぐ終わる。それでも順に動けば、両方の追加が残る
  const p1 = run(async () => { const cur = list; await sleep(30); list = [...cur, 'B']; });
  const p2 = run(async () => { const cur = list; list = [...cur, 'C']; });
  await Promise.all([p1, p2]);
  assert.deepEqual(list, ['A', 'B', 'C']);
});

test('前のものが失敗しても、次のものは動き、それぞれの結果・失敗を返す', async () => {
  const { serial } = await load();
  const run = serial();
  const p1 = run(async () => { throw new Error('だめ'); });
  const p2 = run(async () => 42);
  await assert.rejects(p1, /だめ/);
  assert.equal(await p2, 42);
});

test('設定の画面は、一覧を変える保存を、保存するときの最新の設定から作る', () => {
  // 手元の古い s から作った一覧を送ると、先の保存が終わる前の 2 つ目の保存で、先に足したものが消える
  const src = fs.readFileSync(path.join(__dirname, '..', 'web', 'pages', 'settings.js'), 'utf8');
  const stale = src.split(/\r?\n/).map((line, i) => [i + 1, line])
    .filter(([, line]) => /\bsave\(\s*\{[^}]*\bs\.(sources|gameDirs)\b/.test(line));
  assert.deepEqual(stale.map(([n]) => `settings.js:${n}`), []);
});
