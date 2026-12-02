// Web の画面の、表示の形を作る関数（web/lib/format.js）のテスト。
// 実行: node --test "tests/*.test.js"（Node.js 22 以上）
// 作品名はすべて架空のものです。
'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { pathToFileURL } = require('node:url');

const load = () => import(pathToFileURL(path.join(__dirname, '..', 'web', 'lib', 'format.js')).href);

test('版の表示', async () => {
  const f = await load();
  assert.equal(f.versionArrow('v1.02', 'v1.10'), 'v1.02 → v1.10');
  assert.equal(f.versionArrow('', '2026-11-20'), '— → 2026-11-20');
  assert.equal(f.versionArrow('v1.02', ''), 'v1.02 → —');
});

test('版の書き方をそろえる（フォルダ名から読んだ数字だけの版に v を付ける。日付はそのまま）', async () => {
  const f = await load();
  assert.equal(f.versionArrow('1.02', 'v1.10'), 'v1.02 → v1.10');
  assert.equal(f.versionArrow('2026-11-01', '2026-11-20'), '2026-11-01 → 2026-11-20');
  assert.equal(f.verText('Ver1.3'), 'Ver1.3');
  assert.equal(f.verText('1.3a'), 'v1.3a');
  assert.equal(f.verText(''), '');
});

test('版を直すボタンの文言', async () => {
  const f = await load();
  assert.equal(f.fixLabel('v1.10'), '版を v1.10 に');
  assert.equal(f.fixLabel(''), '版を入れる…');
  assert.equal(f.fixLabel(null), '版を入れる…');
});

test('日時の表示', async () => {
  const f = await load();
  const now = new Date(2026, 11, 2, 10, 0, 0);
  assert.equal(f.whenText('2026-12-02T09:05:00', now), '今日 9:05');
  assert.equal(f.whenText('2026-12-01T21:10:00', now), '昨日 21:10');
  assert.equal(f.whenText('2026-11-20T08:00:00', now), '11/20 8:00');
  assert.equal(f.whenText('2025-11-20T08:00:00', now), '2025/11/20 8:00');
  assert.equal(f.whenText('', now), '');
  assert.equal(f.whenText('not a date', now), '');
});

test('絞り込みは全角半角・大文字小文字を区別しない', async () => {
  const f = await load();
  const rows = [
    { title: '架空の冒険2', code: 'RJ01000001', name: '架空の冒険2 v1.02' },
    { title: '星のない街', code: 'RJ01000002', name: 'Starless Town' },
  ];
  assert.equal(f.filterRows(rows, 'ｒｊ０１０００００１').length, 1);
  assert.equal(f.filterRows(rows, 'starless').length, 1);
  assert.equal(f.filterRows(rows, '冒険').length, 1);
  assert.equal(f.filterRows(rows, '').length, 2);
  assert.equal(f.filterRows(rows, '  ').length, 2);
  assert.equal(f.filterRows(rows, 'なし').length, 0);
});

test('直した行は後ろに並べる（元の順は保つ）', async () => {
  const f = await load();
  const rows = [{ code: 'A', fixed: true }, { code: 'B', fixed: false }, { code: 'C', fixed: false }];
  assert.deepEqual(f.sortRows(rows).map(r => r.code), ['B', 'C', 'A']);
});

test('更新の画面の出し分け', async () => {
  const f = await load();
  assert.equal(f.updatesView({ hasResults: false, ownedCount: 0, rows: [] }), 'start');
  // TSV を先に読み込んだなど、AS の結果はあるが持っている作品をまだ集めていない
  assert.equal(f.updatesView({ hasResults: true, ownedCount: 0, rows: [] }), 'needOwned');
  assert.equal(f.updatesView({ hasResults: true, ownedCount: 5, rows: [] }), 'none');
  assert.equal(f.updatesView({ hasResults: true, ownedCount: 5, rows: [{ code: 'RJ01000001' }] }), 'list');
});
