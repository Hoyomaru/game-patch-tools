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

test('照らし合わせの判定と似かたの言葉', async () => {
  const f = await load();
  assert.equal(f.statusLabel('owned'), '持っている');
  assert.equal(f.statusLabel('maybe'), 'たぶん持っている');
  assert.equal(f.statusLabel('notowned'), '持っていない');
  assert.equal(f.scoreWord(1, 0.6), '一致');
  assert.equal(f.scoreWord(0.9, 0.6), '高い');
  assert.equal(f.scoreWord(0.7, 0.6), '中');
  assert.equal(f.scoreWord(0.45, 0.6), '低い');
  assert.equal(f.scoreWord(0, 0.6), '');
});

test('判定ごとの数', async () => {
  const f = await load();
  assert.deepEqual(f.checkSummary([{ status: 'owned' }, { status: 'maybe' }, { status: 'owned' }]), { owned: 2, maybe: 1, notowned: 0 });
});

test('照らし合わせの並べ方（持っている → たぶん → 持っていない、同じ判定は似ている順）', async () => {
  const f = await load();
  const rows = [{ code: 'A', status: 'notowned', score: 0.5 }, { code: 'B', status: 'maybe', score: 0.7 }, { code: 'C', status: 'owned', score: 1 }, { code: 'D', status: 'maybe', score: 0.9 }];
  assert.deepEqual(f.sortCheckRows(rows).map(r => r.code), ['C', 'D', 'B', 'A']);
});

test('ブックマークのファイルの呼び名', async () => {
  const f = await load();
  assert.equal(f.bookmarkFileLabel('C:\\Users\\x\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Bookmarks'), 'Edge（Default）');
  assert.equal(f.bookmarkFileLabel('C:\\Users\\x\\AppData\\Local\\Google\\Chrome\\User Data\\Profile 2\\Bookmarks'), 'Chrome（Profile 2）');
  assert.equal(f.bookmarkFileLabel('D:\\架空\\export\\Bookmarks'), 'D:\\架空\\export\\Bookmarks');
});

test('大きさの表示（WinForms 版の Format-Bytes と同じ形）', async () => {
  const f = await load();
  assert.equal(f.sizeText(-1), '?');
  assert.equal(f.sizeText(1536), '2 KB');
  assert.equal(f.sizeText(5 * 1024 * 1024), '5 MB');
  assert.equal(f.sizeText(1.25 * 1024 * 1024 * 1024), '1.3 GB');
});

test('重なった作品：組の最後の 1 つは消すにできない', async () => {
  const f = await load();
  const g = { items: [{ id: 'a' }, { id: 'b' }, { id: 'c' }] };
  assert.equal(f.canMarkDelete(g, new Set(['a']), 'b'), true);
  assert.equal(f.canMarkDelete(g, new Set(['a', 'b']), 'c'), false);
  assert.equal(f.canMarkDelete(g, new Set(['a', 'b']), 'a'), true);   // もう付いているものは外せる
});
