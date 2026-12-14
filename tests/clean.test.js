// 手元の片付け（tools/clean.js）の、git の出力を読む・大きさを出す部分のテスト。
// 実行: node --test "tests/*.test.js"（拡張機能のテストは extension/tests の Vitest）
// ブランチ名・パスはすべて作り物です。
'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const clean = require('../tools/clean.js');

test('引数：ふだんの値と、それぞれの引数', () => {
  assert.deepEqual(clean.parseArgs([]), { dryRun: false, full: false, maxGB: 15, help: false });
  assert.deepEqual(clean.parseArgs(['--dry-run', '--full', '--max-gb', '20']), {
    dryRun: true,
    full: true,
    maxGB: 20,
    help: false,
  });
});

test('引数：知らない引数と、おかしな --max-gb はエラー', () => {
  assert.throws(() => clean.parseArgs(['-DryRun']), /知らない引数/);
  assert.throws(() => clean.parseArgs(['--max-gb']), /--max-gb/);
  assert.throws(() => clean.parseArgs(['--max-gb', '0']), /--max-gb/);
  assert.throws(() => clean.parseArgs(['--max-gb', '1.5']), /--max-gb/);
});

test('ブランチ：追っていた先が消えた物だけを拾う', () => {
  const text = [
    'main\t',
    'feat/merged\t[gone]',
    'feat/ahead\t[ahead 1]',
    'local-only\t',
    '架空/ブランチ\t[gone]',
    '',
  ].join('\n');
  assert.deepEqual(clean.goneBranches(text), ['feat/merged', '架空/ブランチ']);
  assert.deepEqual(clean.goneBranches('main\t\r\nold\t[gone]\r\n'), ['old']);
});

test('隠れている物：個人のデータ・組み立て結果・起動の exe と記録は出さない', () => {
  const entries = [
    '?? new.txt',
    '!! data/',
    '!! server/target/',
    '!! bookmark-backups/',
    '!! Ludifolio.exe',
    '!! owned-web-error.log',
    '!! owned-web-error.3.log',
    '!! scratch/',
    '!! メモ 架空.txt',
    '!! server/crates/gui/old.exe',
  ];
  assert.deepEqual(clean.listedIgnored(`${entries.join('\0')}\0`), [
    'scratch/',
    'メモ 架空.txt',
    'server/crates/gui/old.exe',
  ]);
  assert.deepEqual(clean.listedIgnored(''), []);
});

test('大きさ：GB・MB・KB', () => {
  assert.equal(clean.formatSize(0), '0 KB');
  assert.equal(clean.formatSize(1), '1 KB');
  assert.equal(clean.formatSize(1536 * 1024), '1.5 MB');
  assert.equal(clean.formatSize(16 * 1024 ** 3), '16.0 GB');
  assert.equal(clean.formatSize(900 * 1024 * 1024 + 5), '900.0 MB');
});
