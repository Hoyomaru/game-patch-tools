// 拡張機能「Game Patch Tools」の AS Patch Finder まわり（edge-extension/apf-shim.js と background.js の通信の受け口、
// Tampermonkey からの引っ越し）のテスト。
// chrome.* は作り物を渡す。作品コード・port・合言葉はすべて架空のものです。
'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const dir = path.join(__dirname, '..', 'edge-extension');
const read = (f) => fs.readFileSync(path.join(dir, f), 'utf8');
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
  vm.runInNewContext(read('apf-shim.js'), ctx);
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
  vm.runInNewContext(read('apf-shim.js'), ctx);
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

// ---------- background.js の通信の受け口 ----------
function loadBackground() {
  let listener = null;
  const fetched = [];
  const ctx = {
    console, URL, AbortController, setTimeout, clearTimeout,
    chrome: { runtime: { id: 'me', onMessage: { addListener: (fn) => { listener = fn; } } }, bookmarks: {} },
    fetch: async (url, init) => { fetched.push({ url, init }); return { status: 200, text: async () => 'body' }; },
  };
  ctx.self = ctx;
  ctx.importScripts = (f) => vm.runInContext(read(f), ctx);
  vm.createContext(ctx);
  vm.runInContext(read('background.js'), ctx);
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

test('background: 所持チェックへの POST は AS のページからだけ', async () => {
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

// ---------- 引っ越し（apf-flag.js・apf-migrate.js と、ユーザースクリプト 2.1.0 の渡す側） ----------
test('apf-flag: <html> に拡張機能の版の印を付ける', () => {
  const attrs = {};
  const ctx = { chrome: { runtime: { getManifest: () => ({ version: '9.9.9' }) } },
    document: { documentElement: { setAttribute: (k, v) => { attrs[k] = v; } } } };
  vm.runInNewContext(read('apf-flag.js'), ctx);
  assert.deepEqual(attrs, { 'data-apf-ext': '9.9.9' });
});

function loadMigrate() {
  const ctx = { console };
  ctx.self = ctx;
  vm.runInNewContext(read('apf-migrate.js'), ctx);
  const m = ctx.GptApfMigrate;
  return { parse: (d, n) => JSON.parse(JSON.stringify(m.parseHandover(d, n))), countsText: m.countsText };
}
const AUTO = JSON.stringify({ results: { RJ00000001: {}, RJ00000002: {} }, lists: { wish: ['RJ00000001'], owned: ['RJ00000002', 'RJ00000003'] }, queue: [] });
const handover = (values, nonce = 'n1') => JSON.stringify({ nonce, from: '2.1.0', values });

test('apf-migrate: 渡された保存を、JSON の文字列のまま受け取り、件数を数える', () => {
  const { parse, countsText } = loadMigrate();
  const values = { 'apf-auto': AUTO, 'apf-marks': '{"RJ00000001":{"s":"done"}}', 'apf-local': '{}', 'apf-rev': '{"RJ00000002":{"at":1}}', 'apf-other': '{}' };
  const r = parse(handover(values), 'n1');
  assert.deepEqual(Object.keys(r.values).sort(), ['apf-auto', 'apf-local', 'apf-marks', 'apf-rev']);   // 知らない種類は移さない
  assert.equal(r.values['apf-auto'], AUTO);
  assert.deepEqual(r.counts, { results: 2, wish: 1, owned: 2, marks: 1, local: 0, rev: 1 });
  assert.equal(r.from, '2.1.0');
  assert.match(countsText(r.counts), /自動検索の結果 2件/);
});

test('apf-migrate: 1.6.0 までの形（lists がない）は queue を「気になる」として数える', () => {
  const { parse } = loadMigrate();
  const r = parse(handover({ 'apf-auto': JSON.stringify({ queue: ['RJ00000001', 'RJ00000002'], results: {} }) }), 'n1');
  assert.equal(r.counts.wish, 2);
  assert.equal(r.counts.owned, 0);
});

test('apf-migrate: 形の違う中身・空の中身・ほかの頼みへの答えは移さない', () => {
  const { parse } = loadMigrate();
  assert.ok(parse(handover({ 'apf-auto': AUTO }, 'old'), 'n1').other);
  for (const d of ['x', 'null', '[]', 5, handover({}), handover({ 'apf-auto': '[1]' }), handover({ 'apf-auto': 'こわれた' }), handover({ 'apf-auto': { a: 1 } }), JSON.stringify({ nonce: 'n1' })]) {
    const r = parse(d, 'n1');
    assert.ok(r.error && !r.values, String(d));
  }
});

// ---------- 版の受け渡し（ext-version.js） ----------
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
  vm.runInNewContext(read('ext-version.js'), ctx);
  return { api: ctx.GptExtVersion, replaced, shown };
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

// ユーザースクリプト 2.1.0 を、拡張機能の印があるページの作り物の上で動かす
function runUserScript({ host, gm }) {
  const attrs = { 'data-apf-ext': '2.1.0' };
  const listeners = {};
  const dispatched = [];
  const document = {
    documentElement: { hasAttribute: (k) => k in attrs, setAttribute: (k, v) => { attrs[k] = v; } },
    addEventListener: (t, fn) => { listeners[t] = fn; },
    dispatchEvent: (e) => { dispatched.push({ type: e.type, detail: e.detail }); },
  };
  class CustomEvent { constructor(type, init) { this.type = type; this.detail = init && init.detail; } }
  const ctx = { document, CustomEvent, location: { hostname: host }, GM_getValue: (k, d) => (k in gm ? gm[k] : d), console };
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, '..', 'as-patch-finder.user.js'), 'utf8'), ctx);
  return { attrs, listeners, dispatched };
}

test('user.js 2.1.0: 拡張機能があれば止まり、頼まれたときだけ保存を渡す', () => {
  const u = runUserScript({ host: 'www.anime-sharing.com', gm: { 'apf-auto': AUTO, 'apf-marks': { RJ00000001: { s: 'skip' } }, 'apf-auto-lock': 'x' } });
  assert.equal(u.attrs['data-apf-userscript'], '2.1.0');
  assert.deepEqual(Object.keys(u.listeners), ['apf-migrate-request']);
  assert.equal(u.dispatched.length, 0);
  u.listeners['apf-migrate-request']({ detail: 'n1' });
  assert.equal(u.dispatched[0].type, 'apf-migrate-data');
  // 拡張機能の受け取り側でそのまま読める（ロックは渡さない）
  const r = loadMigrate().parse(u.dispatched[0].detail, 'n1');
  assert.deepEqual(Object.keys(r.values).sort(), ['apf-auto', 'apf-marks']);
  assert.equal(r.values['apf-marks'], '{"RJ00000001":{"s":"skip"}}');
});

test('user.js 2.1.0: DLsite のページでは、拡張機能があれば何もしない', () => {
  const u = runUserScript({ host: 'www.dlsite.com', gm: {} });
  assert.deepEqual(u.attrs, { 'data-apf-ext': '2.1.0' });
  assert.deepEqual(Object.keys(u.listeners), []);
});
