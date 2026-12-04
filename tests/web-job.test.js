// 裏の処理の様子を聞き続ける部分（web/lib/job.js）のテスト。DOM を使いません。
// 実行: node --test "tests/*.test.js"（Node.js 22 以上）
'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { pathToFileURL } = require('node:url');

const load = () => import(pathToFileURL(path.join(__dirname, '..', 'web', 'lib', 'job.js')).href);

// サーバーの代わり。answers は get のたびに順に返すもの（Error なら投げる）
function fakeServer(answers, { startId = 'j1', startDelay = 0 } = {}) {
  const calls = { get: 0, cancel: [], updates: [] };
  let releaseStart;
  const started = new Promise(r => { releaseStart = r; });
  return {
    calls,
    releaseStart: () => releaseStart(),
    start: async () => { if (startDelay) await started; return startId; },
    get: async id => {
      assert.equal(id, startId);
      const a = answers[Math.min(calls.get++, answers.length - 1)];
      if (a instanceof Error) throw a;
      return a;
    },
    cancel: async id => { calls.cancel.push(id); },
    sleep: async () => {},
    onUpdate: j => calls.updates.push(j),
  };
}
const err = (message, status) => Object.assign(new Error(message), { status });

test('終わるまで聞き、結果を返す。進み具合を渡す', async () => {
  const { followJob } = await load();
  const f = fakeServer([
    { state: 'running', message: '数えています', done: 1, total: 3 },
    { state: 'done', result: { n: 3 } },
  ]);
  const job = followJob(f);
  assert.deepEqual(await job.promise, { n: 3 });
  assert.equal(f.calls.updates[0].message, '数えています');
  assert.equal(job.id(), 'j1');
});

test('id が来る前に「やめる」を押しても、id が来たらすぐ cancel を送る', async () => {
  const { followJob } = await load();
  const f = fakeServer([{ state: 'running' }, { state: 'cancelled' }], { startDelay: 1 });
  const job = followJob(f);
  job.requestCancel();
  assert.deepEqual(f.calls.cancel, []);
  f.releaseStart();
  await assert.rejects(job.promise, e => e.status === 'cancelled');
  assert.deepEqual(f.calls.cancel, ['j1']);
});

test('id が来たあとの「やめる」はすぐ送り、2 回押しても 1 回だけ', async () => {
  const { followJob } = await load();
  const f = fakeServer([{ state: 'running' }, { state: 'running' }, { state: 'cancelled' }]);
  const job = followJob({ ...f, onUpdate: j => { f.calls.updates.push(j); job.requestCancel(); job.requestCancel(); } });
  await assert.rejects(job.promise, e => e.status === 'cancelled');
  assert.deepEqual(f.calls.cancel, ['j1']);
  assert.equal(job.cancelRequested(), true);
});

test('様子を聞く通信が何回か失敗しても、聞き続けて結果を返す', async () => {
  const { followJob } = await load();
  const f = fakeServer([err('届きません', 0), err('届きません', 0), err('混んでいます', 503), { state: 'done', result: 7 }]);
  assert.equal(await followJob(f).promise, 7);
  assert.equal(f.calls.get, 4);
});

test('通信の失敗が続いたら、あきらめて lost で失敗する', async () => {
  const { followJob } = await load();
  const f = fakeServer([err('届きません', 0)]);
  await assert.rejects(followJob({ ...f, maxFailures: 3 }).promise, e => e.status === 'lost');
  assert.equal(f.calls.get, 4);
});

test('サーバーがその処理を知らない（404）なら、やり直さずに失敗する', async () => {
  const { followJob } = await load();
  const f = fakeServer([err('その処理はありません', 404)]);
  await assert.rejects(followJob(f).promise, e => e.status === 'failed' && /見つかりません/.test(e.message));
  assert.equal(f.calls.get, 1);
});

test('合言葉が古い（403）などは、やり直さずにそのまま失敗する', async () => {
  const { followJob } = await load();
  const f = fakeServer([err('合言葉', 403)]);
  await assert.rejects(followJob(f).promise, e => e.status === 403);
  assert.equal(f.calls.get, 1);
});

test('failed は処理の文言で失敗する', async () => {
  const { followJob } = await load();
  const f = fakeServer([{ state: 'failed', error: 'ドライブが見つかりません' }]);
  await assert.rejects(followJob(f).promise, e => e.status === 'failed' && e.message === 'ドライブが見つかりません');
});

test('始められなかったら、様子は聞かずにその失敗を返す', async () => {
  const { followJob } = await load();
  const f = fakeServer([{ state: 'done' }]);
  await assert.rejects(followJob({ ...f, start: async () => { throw err('ほかの処理が動いています', 409); } }).promise, e => e.status === 409);
  assert.equal(f.calls.get, 0);
});

test('id がわかっている処理（読み込み直したとき）は、始めずに様子だけ聞く', async () => {
  const { followJob } = await load();
  const f = fakeServer([{ state: 'done', result: 'ok' }]);
  assert.equal(await followJob({ ...f, start: undefined, id: 'j1' }).promise, 'ok');
});

test('待ち時間は失敗が続くほど長くなり、上限で止まる', async () => {
  const { retryDelay } = await load();
  assert.equal(retryDelay(0, 500), 500);
  assert.ok(retryDelay(2, 500) > retryDelay(1, 500));
  assert.equal(retryDelay(50, 500), 5000);
});
