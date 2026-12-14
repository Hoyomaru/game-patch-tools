// 拡張機能「Ludifolio」の service worker（extension/entrypoints/background.js）の、AS Patch Finder の通信の受け口のテスト。
// 実行: extension フォルダで npm test（Vitest）
// chrome.* は WXT の作り物（fakeBrowser）、fetch は作り物。作品コード・port・合言葉はすべて架空のものです。
import assert from 'node:assert/strict';
import { beforeEach, test, vi } from 'vitest';
import { fakeBrowser } from 'wxt/testing/fake-browser';
import background from '../entrypoints/background.js';

let fetched;
beforeEach(() => {
  fakeBrowser.reset();
  fetched = [];
  vi.stubGlobal('fetch', async (url, init) => { fetched.push({ url, init }); return { status: 200, text: async () => 'body' }; });
  background.main();
});

// 送り元を決めて頼む。答えがなければ「（答えなし）」
const send = (msg, sender) => new Promise((res) => {
  fakeBrowser.runtime.onMessage.trigger(msg, sender, res).then(([async]) => { if (!async) setImmediate(() => res('（答えなし）')); });
});
const me = fakeBrowser.runtime.id;
const AS = { id: me, url: 'https://www.anime-sharing.com/search/' };
const DL = { id: me, url: 'https://www.dlsite.com/maniax/work/=/product_id/RJ00000001.html' };
const REV = 'https://www.dlsite.com/api/product/maniax/fetchRevision?product_id=RJ00000001&page=1&locale=ja_JP';
const POST = { type: 'apf-fetch', method: 'POST', url: 'http://127.0.0.1:18999/api/as-results', headers: { 'Content-Type': 'application/json', 'X-Owned-Token': 't' }, data: '{}', timeout: 15000 };

test('background: DLsite の更新情報は AS と DLsite の作品ページから取れる', async () => {
  for (const sender of [AS, DL]) {
    const r = await send({ type: 'apf-fetch', method: 'GET', url: REV, headers: {}, data: null, timeout: 15000 }, sender);
    assert.deepEqual(r, { status: 200, responseText: 'body' });
  }
  assert.equal(fetched.length, 2);
  assert.equal(fetched[0].init.credentials, 'omit');
});

test('background: Ludifolio への POST は AS のページからだけ', async () => {
  assert.deepEqual(await send(POST, { id: me, url: 'https://anime-sharing.com/threads/x/' }), { status: 200, responseText: 'body' });
  assert.ok((await send(POST, DL)).error);
  assert.equal(fetched.length, 1);
});

test('background: 決まった行き先・送り元のほかは断る', async () => {
  const ng = [
    [{ ...POST, url: 'http://127.0.0.1:18999/api/settings' }, AS],
    [{ ...POST, url: 'http://127.0.0.1:18999/api/as-results?x=1' }, AS],
    [{ ...POST, url: 'http://localhost:18999/api/as-results' }, AS],
    [{ ...POST, url: 'https://127.0.0.1:18999/api/as-results' }, AS],
    [{ ...POST, headers: { Cookie: 'x' } }, AS],
    [{ ...POST, method: 'PUT' }, AS],
    [{ type: 'apf-fetch', method: 'GET', url: 'https://www.dlsite.com/maniax/', headers: {}, data: null }, AS],
    [{ type: 'apf-fetch', method: 'GET', url: 'https://example.com/api/product/maniax/fetchRevision', headers: {}, data: null }, AS],
    [{ type: 'apf-fetch', method: 'GET', url: REV, headers: {}, data: 'x' }, AS],
    [POST, { id: 'other', url: AS.url }],
    [POST, { id: me, url: 'https://www.anime-sharing.com.example.com/search/' }],
    [POST, { id: me, url: 'https://example.com/' }],
  ];
  for (const [msg, sender] of ng) assert.ok((await send(msg, sender)).error, JSON.stringify([msg.url, msg.method, sender]));
  assert.equal(fetched.length, 0);
});

test('background: AS Patch Finder の頼みでブックマーク係（plan・apply）は動かない', async () => {
  // #gpt-bookmarks= の中身を持っていても、AS のページからは答えない
  assert.equal(await send({ type: 'apply', hash: '#gpt-bookmarks=%7B%7D' }, AS), '（答えなし）');
});
