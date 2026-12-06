// ライブラリの画面の、絞り込み・並べ替え・表示の形を作る関数（web/lib/library.js）のテスト。
// 実行: node --test "tests/*.test.js"（Node.js 22 以上）
// 作品名・番号はすべて架空のものです。
'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { pathToFileURL } = require('node:url');

const load = () => import(pathToFileURL(path.join(__dirname, '..', 'web', 'lib', 'library.js')).href);

const item = (o) => ({
  key: o.code || `path:${o.name}`, path: `C:\\g\\${o.name}`, name: o.name, title: o.title || o.name, code: o.code || '',
  version: o.version || '', isArchive: !!o.isArchive, exists: o.exists !== false, size: o.size ?? -1, modified: o.modified || null,
  saves: o.saves || null, as: o.as || null, cover: o.cover || null, mark: o.mark || '', memo: o.memo || '', exe: '',
});
const rows = [
  item({ name: '架空の冒険', code: 'RJ01000003', size: 300, modified: '2026-11-01T00:00:00', as: { found: true, kind: '見つかった', cmp: '新しい版あり', latest: '1.10', patch: true, url: 'https://example.invalid/a' }, mark: 'playing', memo: '2 章の途中' }),
  item({ name: 'ｱｲｳ迷宮', code: 'RJ01000001', size: 100, modified: '2026-12-01T00:00:00', saves: { count: 2, latest: '2026-11-30T09:00:00' }, as: { found: true, kind: '見つかった', cmp: '', latest: '1.0', patch: false, url: '' } }),
  item({ name: '番号のない庭', size: -1, modified: '2026-10-01T00:00:00', saves: { count: 1, latest: '2026-12-05T09:00:00' }, mark: 'cleared' }),
  item({ name: '包みの話', code: 'RJ01000002', isArchive: true, size: 200, as: { found: false, kind: 'なし', cmp: '', latest: '', patch: false, url: '' } }),
  item({ name: '消えた村', code: 'RJ01000004', exists: false }),
];
const names = list => list.map(r => r.name);

test('AS の結果の一言', async () => {
  const L = await load();
  assert.deepEqual(L.asState(rows[0]), { key: 'new', label: '新しい版 v1.10', patch: true });
  assert.deepEqual(L.asState(rows[1]), { key: 'latest', label: '最新 v1.0', patch: false });
  assert.deepEqual(L.asState(rows[3]), { key: 'none', label: 'AS になし', patch: false });
  assert.deepEqual(L.asState(rows[4]), { key: 'unchecked', label: '未検索', patch: false });
  assert.deepEqual(L.asState(rows[2]), { key: '', label: '', patch: false });
  assert.equal(L.asState(item({ name: 'x', code: 'RJ01000009', as: { found: false, kind: 'エラー' } })).label, '検索エラー');
  assert.equal(L.asState(item({ name: 'x', code: 'RJ01000009', as: { found: true, kind: '見つかった', cmp: '', latest: '' } })).label, 'AS にあり');
});

test('言葉で絞り込む（作品名・フォルダ名・RJ 番号・メモ。全角半角・大文字小文字を問わない）', async () => {
  const L = await load();
  assert.deepEqual(names(L.filterLibrary(rows, { text: 'アイウ' })), ['ｱｲｳ迷宮']);
  assert.deepEqual(names(L.filterLibrary(rows, { text: 'rj01000002' })), ['包みの話']);
  assert.deepEqual(names(L.filterLibrary(rows, { text: '2 章' })), ['架空の冒険']);
  assert.equal(L.filterLibrary(rows, { text: '  ' }).length, rows.length);
  const t = item({ name: 'フォルダ名', title: 'DLsite の作品名' });
  assert.equal(L.filterLibrary([t], { text: 'フォルダ' }).length, 1);
  assert.equal(L.filterLibrary([t], { text: 'dlsite' }).length, 1);
});

test('種類で絞り込む', async () => {
  const L = await load();
  assert.deepEqual(names(L.filterLibrary(rows, { show: 'new' })), ['架空の冒険']);
  assert.deepEqual(names(L.filterLibrary(rows, { show: 'patch' })), ['架空の冒険']);
  assert.deepEqual(names(L.filterLibrary(rows, { show: 'nocode' })), ['番号のない庭']);
  assert.deepEqual(names(L.filterLibrary(rows, { show: 'saves' })), ['ｱｲｳ迷宮', '番号のない庭']);
  assert.deepEqual(names(L.filterLibrary(rows, { show: 'archive' })), ['包みの話']);
  assert.deepEqual(names(L.filterLibrary(rows, { show: 'missing' })), ['消えた村']);
  assert.equal(L.filterLibrary(rows, { show: 'all' }).length, rows.length);
});

test('印で絞り込む（none は印のないもの）', async () => {
  const L = await load();
  assert.deepEqual(names(L.filterLibrary(rows, { mark: 'cleared' })), ['番号のない庭']);
  assert.equal(L.filterLibrary(rows, { mark: 'none' }).length, 3);
  assert.equal(L.filterLibrary(rows, { mark: '' }).length, rows.length);
});

test('数える（絞り込みの選択肢に出す）', async () => {
  const L = await load();
  assert.deepEqual(L.libraryCounts(rows), { all: 5, new: 1, patch: 1, nocode: 1, saves: 2, archive: 1, missing: 1 });
});

test('並べ替え', async () => {
  const L = await load();
  assert.deepEqual(names(L.sortLibrary(rows, 'code')), ['ｱｲｳ迷宮', '包みの話', '架空の冒険', '消えた村', '番号のない庭']);
  // 大きいものから。分からない（-1）ものは後ろ
  assert.deepEqual(names(L.sortLibrary(rows, 'size')).slice(0, 3), ['架空の冒険', '包みの話', 'ｱｲｳ迷宮']);
  assert.equal(names(L.sortLibrary(rows, 'size')).at(-1) === '番号のない庭' || names(L.sortLibrary(rows, 'size')).at(-1) === '消えた村', true);
  // 新しいものから。日付のないものは後ろ
  assert.deepEqual(names(L.sortLibrary(rows, 'modified')).slice(0, 3), ['ｱｲｳ迷宮', '架空の冒険', '番号のない庭']);
  // セーブの新しいものから。セーブのないものは後ろ
  assert.deepEqual(names(L.sortLibrary(rows, 'save')).slice(0, 2), ['番号のない庭', 'ｱｲｳ迷宮']);
  // 印：遊びかけ → あとで遊ぶ → クリア済み → やめた → なし
  assert.deepEqual(names(L.sortLibrary(rows, 'mark')).slice(0, 2), ['架空の冒険', '番号のない庭']);
  // 元の並びは変えない
  assert.equal(rows[0].name, '架空の冒険');
});

test('作品名で並べる（全角半角をそろえ、日本語の順）', async () => {
  const L = await load();
  const s = names(L.sortLibrary([item({ name: 'い' }), item({ name: 'ｱ' }), item({ name: 'あ' })], 'title'));
  // 半角の ｱ も「あ」の仲間として「い」より前に並ぶ（ひらがなとカタカナのどちらが先かは問わない）
  assert.deepEqual(s.slice(0, 2).sort(), ['あ', 'ｱ'].sort());
  assert.equal(s[2], 'い');
});

test('表紙のない作品の頭文字（[RJ…] や【】の前置きを飛ばす）', async () => {
  const L = await load();
  assert.equal(L.coverInitial('[RJ01000001] 架空の冒険'), '架');
  assert.equal(L.coverInitial('【体験版】ｱｲｳ'), 'ア');
  assert.equal(L.coverInitial('(同人) abc'), 'A');
  assert.equal(L.coverInitial(''), '?');
});

test('印の名前', async () => {
  const L = await load();
  const marks = [{ value: 'playing', label: '遊びかけ' }];
  assert.equal(L.markLabel(marks, 'playing'), '遊びかけ');
  assert.equal(L.markLabel(marks, ''), '');
  assert.equal(L.markLabel(marks, 'unknown'), '');
});

test('件数の一言', async () => {
  const L = await load();
  assert.equal(L.countText(5, 5), '5 作品');
  assert.equal(L.countText(2, 5), '5 作品中 2 作品');
});
