// 拡張機能「Ludifolio」の AS Patch Finder まわり（extension/lib/apf-shim.js と entrypoints/background.js の通信の受け口、
// 版の受け渡し）のテスト。
// chrome.* は作り物を渡す。作品コード・port・合言葉はすべて架空のものです。
'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const dir = path.join(__dirname, '..', 'extension');

// 拡張機能のファイル（ES module）を vm の中で動かす。import・export を、vm の中で使える形に書き換える。
// WXT の defineBackground・defineContentScript は、受け取った物をそのまま返す作り物にする。
// 返すのは export した物（export default は default）
function loadModule(file, ctx) {
  if (!vm.isContext(ctx)) {
    ctx.defineBackground = (main) => ({ main });
    ctx.defineContentScript = (def) => def;
    vm.createContext(ctx);
  }
  if (!ctx.__modules) ctx.__modules = {};
  const cache = ctx.__modules;
  const full = path.resolve(dir, file);
  if (cache[full]) return cache[full];
  const exp = {};
  cache[full] = exp;
  const names = [];
  const src = fs.readFileSync(full, 'utf8')
    .replace(/^import \{([^}]+)\} from '([^']+)';$/gm, (_m, n, f) => `const {${n}} = __import(${JSON.stringify(f)});`)
    .replace(/^export default /m, '__exports.default = ')
    .replace(/^export \{([^}]+)\};$/m, (_m, n) => `Object.assign(__exports, {${n}});`)
    .replace(/^export function (\w+)/gm, (_m, n) => { names.push(n); return `function ${n}`; });
  const tail = names.map((n) => `__exports.${n} = ${n};`).join('\n');
  const run = vm.runInContext(`(function (__exports, __import) {\n${src}\n${tail}\n})`, ctx, { filename: full });
  run(exp, (f) => loadModule(path.relative(dir, path.resolve(path.dirname(full), f)), ctx));
  return exp;
}
const tick = () => new Promise((r) => setImmediate(r));

// ---------- apf-shim.js ----------
function loadShim(initial) {
  const stored = Object.assign({}, initial);
  const listeners = [];
  const sets = [];
  const sent = [];
  let reply = null;
  const chrome = {
    storage: {
      local: {
        get: async () => Object.assign({}, stored),
        set: (o) => { sets.push(JSON.parse(JSON.stringify(o))); Object.assign(stored, o); return Promise.resolve(); },
      },
      onChanged: { addListener: (fn) => listeners.push(fn) },
    },
    // vm の中で作られた物は、比べられるよう JSON で作り直して取っておく
    runtime: { sendMessage: (m) => { sent.push(JSON.parse(JSON.stringify(m))); return Promise.resolve(reply); } },
  };
  const ctx = { chrome, console };
  ctx.self = ctx;
  loadModule('lib/apf-shim.js', ctx).installApfShim(ctx);
  const fire = (key, newValue) => { for (const fn of listeners) fn({ [key]: newValue === undefined ? {} : { newValue } }, 'local'); };
  return { ctx, stored, sets, sent, fire, setReply: (r) => { reply = r; } };
}

test('apf-shim: 読み込み後は保存の写しからすぐ返し、apf- 以外は持たない', async () => {
  const s = loadShim({ 'apf-auto': '{"list":"wish"}', other: 'x' });
  await s.ctx.GptApfShim.ready;
  assert.equal(s.ctx.GM_getValue('apf-auto', null), '{"list":"wish"}');
  assert.equal(s.ctx.GM_getValue('other', null), null);
  assert.equal(s.ctx.GM_getValue('apf-marks', 'なし'), 'なし');
});

test('apf-shim: 書くと写しと保存の両方に入る', async () => {
  const s = loadShim({});
  await s.ctx.GptApfShim.ready;
  s.ctx.GM_setValue('apf-marks', '{"RJ00000001":{"s":"done"}}');
  assert.equal(s.ctx.GM_getValue('apf-marks'), '{"RJ00000001":{"s":"done"}}');
  assert.deepEqual(s.sets, [{ 'apf-marks': '{"RJ00000001":{"s":"done"}}' }]);
});

test('apf-shim: ほかのタブの書き込みを写しに取り込む（消されたら消す）', async () => {
  const s = loadShim({ 'apf-local': 'old' });
  await s.ctx.GptApfShim.ready;
  s.fire('apf-local', 'new');
  assert.equal(s.ctx.GM_getValue('apf-local'), 'new');
  s.fire('apf-local', undefined);
  assert.equal(s.ctx.GM_getValue('apf-local', null), null);
  s.fire('not-apf', 'x');
  assert.equal(s.ctx.GM_getValue('not-apf', null), null);
});

test('apf-shim: 続けて書いたとき、前の書き込みの知らせで写しを古い値に戻さない', async () => {
  const s = loadShim({});
  await s.ctx.GptApfShim.ready;
  s.ctx.GM_setValue('apf-auto', 'A');
  s.ctx.GM_setValue('apf-auto', 'B');
  s.fire('apf-auto', 'A');   // A の知らせ（B はまだ届いていない）
  assert.equal(s.ctx.GM_getValue('apf-auto'), 'B');
  s.fire('apf-auto', 'B');
  assert.equal(s.ctx.GM_getValue('apf-auto'), 'B');
  s.fire('apf-auto', 'C');   // 自分の書き込みが全部届いたあとの、ほかのタブの書き込み
  assert.equal(s.ctx.GM_getValue('apf-auto'), 'C');
});

test('apf-shim: 保存を読めなければ ready が失敗する（空のまま始めない）', async () => {
  const ctx = { console, chrome: { storage: { local: { get: () => Promise.reject(new Error('x')) }, onChanged: { addListener() {} } }, runtime: {} } };
  ctx.self = ctx;
  loadModule('lib/apf-shim.js', ctx).installApfShim(ctx);
  await assert.rejects(ctx.GptApfShim.ready);
});

test('apf-shim: GM_xmlhttpRequest は service worker に頼み、答えを onload・ontimeout・onerror で返す', async () => {
  const s = loadShim({});
  const got = [];
  const opts = (extra) => Object.assign({ method: 'POST', url: 'http://127.0.0.1:18999/api/as-results', headers: { 'X-Owned-Token': 't' }, data: '{}', timeout: 15000,
    onload: (r) => got.push(['load', r.status, r.responseText]), onerror: () => got.push(['error']), ontimeout: () => got.push(['timeout']) }, extra);
  s.setReply({ status: 200, responseText: 'ok' });
  s.ctx.GM_xmlhttpRequest(opts());
  await tick();
  assert.deepEqual(s.sent[0], { type: 'apf-fetch', method: 'POST', url: 'http://127.0.0.1:18999/api/as-results', headers: { 'X-Owned-Token': 't' }, data: '{}', timeout: 15000 });
  s.setReply({ timeout: true });
  s.ctx.GM_xmlhttpRequest(opts());
  await tick();
  s.setReply({ error: '断られた' });
  s.ctx.GM_xmlhttpRequest(opts());
  await tick();
  assert.deepEqual(got, [['load', 200, 'ok'], ['timeout'], ['error']]);
});

// ---------- entrypoints/background.js の通信の受け口 ----------
function loadBackground() {
  let listener = null;
  const fetched = [];
  const ctx = {
    console, URL, AbortController, setTimeout, clearTimeout,
    chrome: { runtime: { id: 'me', onMessage: { addListener: (fn) => { listener = fn; } } }, bookmarks: {} },
    fetch: async (url, init) => { fetched.push({ url, init }); return { status: 200, text: async () => 'body' }; },
  };
  ctx.self = ctx;
  loadModule('entrypoints/background.js', ctx).default.main();
  // 答えは vm の中で作られた物なので、比べられるよう JSON で作り直す
  const send = (msg, sender) => new Promise((res) => {
    const async = listener(msg, sender, (r) => res(JSON.parse(JSON.stringify(r))));
    if (!async) setImmediate(() => res('（答えなし）'));
  });
  return { send, fetched };
}
const AS = { id: 'me', url: 'https://www.anime-sharing.com/search/' };
const DL = { id: 'me', url: 'https://www.dlsite.com/maniax/work/=/product_id/RJ00000001.html' };
const REV = 'https://www.dlsite.com/api/product/maniax/fetchRevision?product_id=RJ00000001&page=1&locale=ja_JP';
const POST = { type: 'apf-fetch', method: 'POST', url: 'http://127.0.0.1:18999/api/as-results', headers: { 'Content-Type': 'application/json', 'X-Owned-Token': 't' }, data: '{}', timeout: 15000 };

test('background: DLsite の更新情報は AS と DLsite の作品ページから取れる', async () => {
  const b = loadBackground();
  for (const sender of [AS, DL]) {
    const r = await b.send({ type: 'apf-fetch', method: 'GET', url: REV, headers: {}, data: null, timeout: 15000 }, sender);
    assert.deepEqual(r, { status: 200, responseText: 'body' });
  }
  assert.equal(b.fetched.length, 2);
  assert.equal(b.fetched[0].init.credentials, 'omit');
});

test('background: Ludifolio への POST は AS のページからだけ', async () => {
  const b = loadBackground();
  assert.deepEqual(await b.send(POST, { id: 'me', url: 'https://anime-sharing.com/threads/x/' }), { status: 200, responseText: 'body' });
  assert.ok((await b.send(POST, DL)).error);
  assert.equal(b.fetched.length, 1);
});

test('background: 決まった行き先・送り元のほかは断る', async () => {
  const b = loadBackground();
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
    [POST, { id: 'me', url: 'https://www.anime-sharing.com.example.com/search/' }],
    [POST, { id: 'me', url: 'https://example.com/' }],
  ];
  for (const [msg, sender] of ng) assert.ok((await b.send(msg, sender)).error, JSON.stringify([msg.url, msg.method, sender]));
  assert.equal(b.fetched.length, 0);
});

test('background: AS Patch Finder の頼みでブックマーク係（plan・apply）は動かない', async () => {
  const b = loadBackground();
  // #gpt-bookmarks= の中身を持っていても、AS のページからは答えない
  assert.equal(await b.send({ type: 'apply', hash: '#gpt-bookmarks=%7B%7D' }, AS), '（答えなし）');
});

// ---------- 版の受け渡し（lib/ext-version.js・entrypoints/ext-version.content.js） ----------
function loadExtVersion({ hash, have } = {}) {
  const ctx = { console };
  ctx.self = ctx;
  const replaced = [];
  const shown = [];
  if (hash !== undefined) {
    const el = () => ({ attachShadow: () => ({ appendChild: (x) => shown.push(x) }), setAttribute() {}, append() {}, addEventListener() {}, remove() {} });
    Object.assign(ctx, {
      location: { hash, pathname: '/search/', search: '' },
      history: { state: null, replaceState: (_s, _t, u) => replaced.push(u) },
      chrome: { runtime: { getManifest: () => ({ version: have }) } },
      document: { body: {}, createElement: el, documentElement: { appendChild() {} }, addEventListener() {} },
    });
  }
  const api = loadModule('lib/ext-version.js', ctx);
  if (hash !== undefined) loadModule('entrypoints/ext-version.content.js', ctx).default.main();
  return { api, replaced, shown };
}

test('ext-version: 版の比べ方と、# の後ろの版の取り出し', () => {
  const { api } = loadExtVersion();
  assert.equal(api.compareVersions('2.10.0', '2.9.1'), 1);
  assert.equal(api.compareVersions('2.1', '2.1.0'), 0);
  assert.equal(api.compareVersions('2.0.9', '2.1.0'), -1);
  assert.deepEqual({ ...api.splitExt('#apf-owned=RJ00000001~1.0&apf-return=18999.abc&gpt-ext=2.1.0') }, { hash: '#apf-owned=RJ00000001~1.0&apf-return=18999.abc', want: '2.1.0' });
  assert.deepEqual({ ...api.splitExt('#apf-auto=RJ00000001') }, { hash: '#apf-auto=RJ00000001', want: null });
  assert.equal(api.splitExt('#a&gpt-ext=2.1.0x').want, null);
});

test('ext-version: 付いた版はページが読む前に外し、自分より新しいときだけ知らせる', () => {
  const older = loadExtVersion({ hash: '#apf-auto=RJ00000001&gpt-ext=2.2.0', have: '2.1.0' });
  assert.deepEqual(older.replaced, ['/search/#apf-auto=RJ00000001']);
  assert.equal(older.shown.length, 1);
  const same = loadExtVersion({ hash: '#apf-auto=RJ00000001&gpt-ext=2.1.0', have: '2.1.0' });
  assert.deepEqual(same.replaced, ['/search/#apf-auto=RJ00000001']);
  assert.equal(same.shown.length, 0);
  const none = loadExtVersion({ hash: '#apf-auto=RJ00000001', have: '2.1.0' });
  assert.deepEqual(none.replaced, []);
});
