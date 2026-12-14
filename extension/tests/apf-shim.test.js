// 拡張機能「Ludifolio」の AS Patch Finder の、Tampermonkey の GM_* の代わり（extension/lib/apf-shim.js）のテスト。
// 実行: extension フォルダで npm test（Vitest）
// chrome.* は WXT の作り物（fakeBrowser。保存はメモリーの中）。作品コード・port・合言葉はすべて架空のものです。
import assert from 'node:assert/strict';
import { beforeEach, test, vi } from 'vitest';
import { fakeBrowser } from 'wxt/testing/fake-browser';
import { installApfShim } from '../lib/apf-shim.js';

beforeEach(() => {
  fakeBrowser.reset();
  vi.restoreAllMocks();
});
const tick = () => new Promise((r) => setImmediate(r));

// 保存に initial を入れてから、GM_* を root に置く。
// keepSet：chrome.storage.local.set を本当に書かせる（false なら、書いた中身を取っておくだけで onChanged も起きない）
async function loadShim(initial, { keepSet = true } = {}) {
  await fakeBrowser.storage.local.set(initial);
  const sets = [];
  const set = fakeBrowser.storage.local.set.bind(fakeBrowser.storage.local);
  vi.spyOn(fakeBrowser.storage.local, 'set').mockImplementation((o) => { sets.push(structuredClone(o)); return keepSet ? set(o) : Promise.resolve(); });
  /** @type {any} */
  const root = {};
  installApfShim(root);
  await root.GptApfShim.ready;
  // ほかのタブが書いたときの知らせ（消したときは newValue がない）
  const fire = (key, newValue) => fakeBrowser.storage.onChanged.trigger({ [key]: newValue === undefined ? {} : { newValue } }, 'local');
  return { root, sets, fire };
}

test('apf-shim: 読み込み後は保存の写しからすぐ返し、apf- 以外は持たない', async () => {
  const { root } = await loadShim({ 'apf-auto': '{"list":"wish"}', other: 'x' });
  assert.equal(root.GM_getValue('apf-auto', null), '{"list":"wish"}');
  assert.equal(root.GM_getValue('other', null), null);
  assert.equal(root.GM_getValue('apf-marks', 'なし'), 'なし');
});

test('apf-shim: 書くと写しと保存の両方に入る', async () => {
  const { root, sets } = await loadShim({});
  root.GM_setValue('apf-marks', '{"RJ00000001":{"s":"done"}}');
  assert.equal(root.GM_getValue('apf-marks'), '{"RJ00000001":{"s":"done"}}');
  assert.deepEqual(sets, [{ 'apf-marks': '{"RJ00000001":{"s":"done"}}' }]);
  await tick();
  assert.deepEqual(await fakeBrowser.storage.local.get('apf-marks'), { 'apf-marks': '{"RJ00000001":{"s":"done"}}' });
  // 自分の書き込みの知らせが戻ってきても、写しはそのまま
  assert.equal(root.GM_getValue('apf-marks'), '{"RJ00000001":{"s":"done"}}');
});

test('apf-shim: ほかのタブの書き込みを写しに取り込む（消されたら消す）', async () => {
  const { root, fire } = await loadShim({ 'apf-local': 'old' });
  await fire('apf-local', 'new');
  assert.equal(root.GM_getValue('apf-local'), 'new');
  await fire('apf-local', undefined);
  assert.equal(root.GM_getValue('apf-local', null), null);
  await fire('not-apf', 'x');
  assert.equal(root.GM_getValue('not-apf', null), null);
});

test('apf-shim: 続けて書いたとき、前の書き込みの知らせで写しを古い値に戻さない', async () => {
  const { root, fire } = await loadShim({}, { keepSet: false });
  root.GM_setValue('apf-auto', 'A');
  root.GM_setValue('apf-auto', 'B');
  await fire('apf-auto', 'A');   // A の知らせ（B はまだ届いていない）
  assert.equal(root.GM_getValue('apf-auto'), 'B');
  await fire('apf-auto', 'B');
  assert.equal(root.GM_getValue('apf-auto'), 'B');
  await fire('apf-auto', 'C');   // 自分の書き込みが全部届いたあとの、ほかのタブの書き込み
  assert.equal(root.GM_getValue('apf-auto'), 'C');
});

test('apf-shim: 保存を読めなければ ready が失敗する（空のまま始めない）', async () => {
  vi.spyOn(fakeBrowser.storage.local, 'get').mockRejectedValue(new Error('x'));
  /** @type {any} */
  const root = {};
  installApfShim(root);
  await assert.rejects(root.GptApfShim.ready);
});

test('apf-shim: GM_xmlhttpRequest は service worker に頼み、答えを onload・ontimeout・onerror で返す', async () => {
  const { root } = await loadShim({});
  const sent = [];
  let reply = null;
  // service worker の代わりに受ける
  fakeBrowser.runtime.onMessage.addListener((m, _sender, sendResponse) => { sent.push(m); sendResponse(reply); return true; });
  const got = [];
  const opts = () => ({ method: 'POST', url: 'http://127.0.0.1:18999/api/as-results', headers: { 'X-Owned-Token': 't' }, data: '{}', timeout: 15000,
    onload: (r) => got.push(['load', r.status, r.responseText]), onerror: () => got.push(['error']), ontimeout: () => got.push(['timeout']) });
  reply = { status: 200, responseText: 'ok' };
  root.GM_xmlhttpRequest(opts());
  await tick();
  assert.deepEqual(sent[0], { type: 'apf-fetch', method: 'POST', url: 'http://127.0.0.1:18999/api/as-results', headers: { 'X-Owned-Token': 't' }, data: '{}', timeout: 15000 });
  reply = { timeout: true };
  root.GM_xmlhttpRequest(opts());
  await tick();
  reply = { error: '断られた' };
  root.GM_xmlhttpRequest(opts());
  await tick();
  assert.deepEqual(got, [['load', 200, 'ok'], ['timeout'], ['error']]);
});
