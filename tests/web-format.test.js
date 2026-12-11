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

test('大きさの表示（1024 で割り、KB・MB・GB）', async () => {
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

// ---------- 画面の土台に寄せた計算（ページの中から出したもの） ----------

test('画面の名前を URL の # から読む（知らない名前・なしは「更新」）', async () => {
  const f = await load();
  assert.equal(f.routeName('#/check'), 'check');
  assert.equal(f.routeName('#/dedupe?code=RJ01234567'), 'dedupe');
  assert.equal(f.routeName(''), 'library');
  assert.equal(f.routeName('#/nope', ['library', 'check']), 'library');
  assert.equal(f.routeName('#/check', ['updates', 'check']), 'check');
});

test('# の後ろの ?code= を読む（なければ空、%xx は戻す）', async () => {
  const f = await load();
  assert.equal(f.hashParam('#/dedupe?code=RJ01234567', 'code'), 'RJ01234567');
  assert.equal(f.hashParam('#/dedupe?x=1&code=Steam%201234560', 'code'), 'Steam 1234560');
  assert.equal(f.hashParam('#/dedupe', 'code'), '');
  assert.equal(f.hashParam('#/dedupe?code=%E0%A4%A', 'code'), '');
});

test('リンクにしてよいのは http・https だけ（javascript: などは null）', async () => {
  const f = await load();
  assert.equal(f.safeUrl('https://www.anime-sharing.com/threads/x.1/'), 'https://www.anime-sharing.com/threads/x.1/');
  assert.equal(f.safeUrl('http://example.invalid/'), 'http://example.invalid/');
  assert.equal(f.safeUrl('javascript:alert(1)'), null);
  assert.equal(f.safeUrl(' JavaScript:alert(1)'), null);
  assert.equal(f.safeUrl('data:text/html,x'), null);
  assert.equal(f.safeUrl(''), null);
  assert.equal(f.safeUrl(null), null);
});

test('検索のページの URL：DLsite は空白を +、+ や / は % に。空なら null', async () => {
  const f = await load();
  const u = f.searchUrls(' 架空の RPG+2/外伝 ');
  assert.equal(u.dlsite, 'https://www.dlsite.com/maniax/fsr/=/language/jp/keyword/%E6%9E%B6%E7%A9%BA%E3%81%AE+RPG%2B2%2F%E5%A4%96%E4%BC%9D/');
  assert.equal(u.google, 'https://www.google.com/search?q=%E6%9E%B6%E7%A9%BA%E3%81%AE%20RPG%2B2%2F%E5%A4%96%E4%BC%9D');
  assert.equal(f.searchUrls('  '), null);
  assert.equal(f.searchUrls(null), null);
});

test('照らし合わせ直したとき、判定が変わらなかった作品のチェックを残し、変わったものは最初の選び方に戻す', async () => {
  const f = await load();
  const before = [{ code: 'A', status: 'owned' }, { code: 'B', status: 'maybe' }, { code: 'C', status: 'owned' }];
  const after = [
    { code: 'A', status: 'owned', defaultDelete: true },      // 変わらない・外していた → 外したまま
    { code: 'B', status: 'maybe', defaultDelete: false },     // 変わらない・付けていた → 付けたまま
    { code: 'C', status: 'maybe', defaultDelete: false },     // 変わった → 最初の選び方（外す）
    { code: 'D', status: 'owned', defaultDelete: true },      // 新しい → 最初の選び方（付ける）
    { code: 'E', status: 'notowned', defaultDelete: true },   // 持っていないものは付けない
  ];
  assert.deepEqual([...f.keepChecks(after, before, new Set(['B', 'C']))].sort(), ['B', 'D']);
  assert.deepEqual([...f.keepChecks(after, null, new Set(['B']))].sort(), ['A', 'D']);
});

test('消したときに空く容量（大きさがわからない -1 は数えない）', async () => {
  const f = await load();
  const items = [{ id: 1, size: 100 }, { id: 2, size: -1 }, { id: 3, size: 50 }];
  assert.equal(f.freedSize(items, new Set([1, 2])), 100);
  assert.equal(f.freedSize(items, new Set()), 0);
});

test('長い一覧は最初の limit 行と、残りの数', async () => {
  const f = await load();
  const rows = Array.from({ length: 5 }, (_, i) => i);
  assert.deepEqual(f.limitRows(rows, 3), { shown: [0, 1, 2], rest: 2 });
  assert.deepEqual(f.limitRows(rows, 10), { shown: rows, rest: 0 });
  assert.deepEqual(f.limitRows(rows, Infinity), { shown: rows, rest: 0 });
});

test('ブックマークの書き換えの結果を一言に（Edge の手順のものは null）', async () => {
  const f = await load();
  const file = String.raw`C:\Users\x\AppData\Local\Google\Chrome\User Data\Default\Bookmarks`;
  assert.equal(f.bookmarkResultLine({ kind: 'done', file, removed: 2, backup: String.raw`C:\b\Bookmarks-chrome-1.json` }, '消しました'), 'Chrome（Default）：2 件消しました（バックアップ：Bookmarks-chrome-1.json）');
  assert.equal(f.bookmarkResultLine({ kind: 'done', file, count: 3 }, '足しました'), 'Chrome（Default）：3 件足しました');
  assert.equal(f.bookmarkResultLine({ kind: 'done', file, removed: 0, count: 5 }, '消しました'), 'Chrome（Default）：0 件消しました');
  assert.equal(f.bookmarkResultLine({ kind: 'skipped', file, reason: '同期がオン' }, '消しました'), 'Chrome（Default）：同期がオン');
  assert.match(f.bookmarkResultLine({ kind: 'browserRunning', file, browsers: ['chrome'] }, '消しました'), /chrome）が起動中/);
  assert.equal(f.bookmarkResultLine({ kind: 'edge', file }, '消しました'), null);
});

test('重なった作品：セーブの欄の文字', async () => {
  const f = await load();
  const now = new Date(2026, 11, 6);
  assert.equal(f.saveText(null, now), '');
  assert.equal(f.saveText({ count: 3, latest: '2026-11-30T21:15:00', tooBig: false }, now), '3 件・11/30');
  assert.equal(f.saveText({ count: 1, latest: '2025-02-01T09:00:00', tooBig: false }, now), '1 件・2025/2/1');
  assert.equal(f.saveText({ count: 1, latest: 'こわれた', tooBig: false }, now), '1 件');
  assert.equal(f.saveText({ count: 9, latest: '2026-11-30T21:15:00', tooBig: true }, now), '多すぎます（消しません）');
});

test('重なった作品：消すものの中のセーブ', async () => {
  const f = await load();
  const items = [
    { id: 'a', saves: { count: 2, tooBig: false } },
    { id: 'b', saves: null },
    { id: 'c', saves: { count: 9, tooBig: true } },
    { id: 'd', saves: { count: 1, tooBig: false } },
  ];
  assert.deepEqual(f.saveSummary(items, new Set(['a', 'b', 'c'])), { withSaves: 1, tooBig: 1 });
  assert.deepEqual(f.saveSummary(items, new Set(['b'])), { withSaves: 0, tooBig: 0 });
});

test('重なった作品：消したあとのセーブの知らせ', async () => {
  const f = await load();
  assert.deepEqual(f.saveResultLines({ savesBackedUp: 0, savesCopied: 0, saveNotes: [] }), []);
  assert.deepEqual(f.saveResultLines({ savesBackedUp: 2, savesCopied: 5, saveBackupDir: 'C:\\t\\save-backups\\20261206-101010-000', saveNotes: ['「RJ01000001」は残すほうにもセーブがあるので…'] }), [
    'セーブ：2 件のフォルダから退避しました（save-backups\\20261206-101010-000）。5 個のファイルを残すほうへ写しました。',
    '・「RJ01000001」は残すほうにもセーブがあるので…',
  ]);
  assert.deepEqual(f.saveResultLines({ savesBackedUp: 1, savesCopied: 0, saveBackupDir: 'D:\\x\\save-backups\\1', saveNotes: [] }), [
    'セーブ：1 件のフォルダから退避しました（save-backups\\1）。',
  ]);
  // 退避しなくても（上限超えで消さなかった・写せなかったなど）、知らせは出す
  assert.deepEqual(f.saveResultLines({ savesBackedUp: 0, savesCopied: 0, saveNotes: ['あ'] }), ['・あ']);
});

test('新しい版の取り込み：下見の行', async () => {
  const f = await load();
  const p = { oldName: 'RJ01000001 かくう v1.00', newName: 'RJ01000001 かくう v1.10', sourceName: 'new.zip', sourceIsArchive: true,
    oldCanRecycle: true, sourceCanRecycle: true, oldSaves: { count: 3, latest: '2026-12-01T10:00:00', tooBig: false } };
  assert.deepEqual(f.importPlanLines(p, { old: 'recycle', archive: 'keep' }), [
    'new.zip を古い版の横に展開して、名前を「RJ01000001 かくう v1.10」にします。',
    '古い版のセーブ 3 件を save-backups へ退避し、新しい版にセーブがなければ写します。',
    '古い版「RJ01000001 かくう v1.00」はごみ箱へ送ります（ごみ箱から戻せます）。',
  ]);
  assert.deepEqual(f.importPlanLines({ ...p, sourceIsArchive: false, sourceName: '展開した', oldSaves: null, oldCanRecycle: false },
    { old: 'recycle', archive: 'recycle' }), [
    '展開した を古い版の横へ移して、名前を「RJ01000001 かくう v1.10」にします。',
    '古い版にセーブはありません。',
    '古い版「RJ01000001 かくう v1.00」はごみ箱が使えない場所にあるので、消すと元に戻せません。',
  ]);
  assert.deepEqual(f.importPlanLines(p, { old: 'keep', archive: 'recycle' }), [
    'new.zip を古い版の横に展開して、名前を「RJ01000001 かくう v1.10」にします。',
    '古い版のセーブ 3 件を、新しい版にセーブがなければ写します。',
    '古い版「RJ01000001 かくう v1.00」は残します。',
    'うまくいったら、new.zip をごみ箱へ送ります。',
  ]);
  assert.match(f.importPlanLines({ ...p, sourceCanRecycle: false }, { old: 'keep', archive: 'recycle' }).at(-1), /ごみ箱が使えない場所なので、残します/);
  assert.match(f.importPlanLines({ ...p, oldSaves: { count: 9, tooBig: true } }, { old: 'recycle', archive: 'keep' })[1], /多すぎる/);
});

test('新しい版の取り込み：終わったあとの知らせ', async () => {
  const f = await load();
  assert.deepEqual(f.importResultLines({ newName: 'RJ01000001 かくう v1.10', oldRemoved: true, oldRecycled: true, savesBackedUp: 1, savesCopied: 2,
    saveBackupDir: 'C:\\t\\save-backups\\20261207-101010-000', archiveRemoved: true, notes: [] }), [
    '「RJ01000001 かくう v1.10」を取り込みました。古い版はごみ箱へ送りました。',
    'セーブ：古い版から退避しました（save-backups\\20261207-101010-000）。2 個のファイルを新しい版へ写しました。',
    '落としたアーカイブはごみ箱へ送りました。',
  ]);
  assert.deepEqual(f.importResultLines({ newName: 'X v2', oldRemoved: false, savesBackedUp: 0, savesCopied: 0, archiveRemoved: false, notes: ['あ'] }), [
    '「X v2」を取り込みました。',
    '・あ',
  ]);
  assert.equal(f.importResultLines({ newName: 'X v2', oldRemoved: true, oldRecycled: false, notes: [] })[0], '「X v2」を取り込みました。古い版は消しました。');
  assert.match(f.importResultLines({ newName: 'X v2', oldRemoved: false, oldMode: 'keep', notes: [] })[0], /古い版は残してあります/);
  assert.deepEqual(f.importResultLines({ newName: 'X v2', oldRemoved: false, savesBackedUp: 0, savesCopied: 1, archiveRemoved: false, notes: [] }), [
    '「X v2」を取り込みました。',
    'セーブ：1 個のファイルを新しい版へ写しました。',
  ]);
});

test('飛ばしたゲームフォルダの知らせ（見つからない・開けない）', async () => {
  const f = await load();
  assert.equal(f.skippedDirsText({}), '');
  assert.equal(f.skippedDirsText({ missingDirs: [], unreadableDirs: [] }), '');
  assert.equal(f.skippedDirsText({ missingDirs: ['X:\\games'] }, { missingTail: '（持っていない扱い）' }),
    '見つからないゲームフォルダ 1 か所を飛ばしました。ドライブがつながっているか確かめてください（持っていない扱い）。\nX:\\games');
  const bad = Array.from({ length: 12 }, (_, i) => `D:\\games\\f${i}`);
  const lines = f.skippedDirsText({ unreadableDirs: bad }).split('\n');
  assert.match(lines[0], /^開けないフォルダ 12 か所を飛ばしました/);
  assert.equal(lines.length, 1 + 10 + 1);           // 見出し・最初の 10 か所・「ほか 2 か所」
  assert.equal(lines.at(-1), 'ほか 2 か所');
});
