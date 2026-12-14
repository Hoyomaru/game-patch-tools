// Ludifolio の service worker。
// - ブックマーク係：お気に入りを実際に書き換える。entrypoints/bookmark-panel.content.js からの「plan」（何をするか数える）と「apply」（書き換える）だけを受け付ける。
// - AS Patch Finder：lib/apf-shim.js から頼まれた通信（決まった 2 つの行き先だけ）。
// WXT が組み立てて background.js（service worker）にする。受け口を付けるのは main の中（組み立てのときに、このファイルを読むため）
import { planOps, parsePayload, isTrustedSender } from '../lib/bookmark-ops.js';

// この拡張機能の content script で、Ludifolio が開く www.dlsite.com/maniax/ のページからの頼みだけ受け付ける
/** @param {chrome.runtime.MessageSender} sender */
const fromDlsite = (sender) => isTrustedSender(sender, chrome.runtime.id);

/** @param {BookmarkPayload} payload @returns {Promise<BookmarkResponse>} */
async function apply(payload) {
  const plan = planOps(await chrome.bookmarks.getTree(), payload);
  /** @type {BookmarkDone} */
  const done = { removed: 0, added: 0, moved: 0, failed: 0 };
  if (plan.error) return { plan, done };
  for (const id of plan.remove) {
    try { await chrome.bookmarks.remove(id); done.removed++; } catch (_e) { done.failed++; }
  }
  for (const b of plan.add) {
    try { await chrome.bookmarks.create({ parentId: plan.parentId, title: b.title, url: b.url }); done.added++; } catch (_e) { done.failed++; }
  }
  if (plan.move.length > 0) {
    let subId = plan.subId;
    if (plan.createSub) {
      try { subId = (await chrome.bookmarks.create({ parentId: plan.parentId, title: plan.sub })).id; } catch (_e) { done.failed += plan.move.length; return { plan, done }; }
    }
    for (const id of plan.move) {
      try { await chrome.bookmarks.move(id, { parentId: subId }); done.moved++; } catch (_e) { done.failed++; }
    }
  }
  return { plan, done };
}

// ---------- AS Patch Finder（apf.js）の通信 ----------
// 受け付けるのは、AS か DLsite の作品ページで動くこの拡張機能の content script からの、次の 2 つだけ。
// - DLsite の更新情報の API（GET）
// - Ludifolio へ結果を送る http://127.0.0.1:<port>/api/as-results（POST。AS のページからだけ）
const AS_ORIGINS = ['https://www.anime-sharing.com', 'https://anime-sharing.com'];
/** @param {chrome.runtime.MessageSender} sender @returns {'as' | 'dlsite' | ''} */
function apfPageOf(sender) {
  try {
    if (sender.id !== chrome.runtime.id) return '';
    const u = new URL(sender.url);
    if (AS_ORIGINS.includes(u.origin)) return 'as';
    if (u.origin === 'https://www.dlsite.com') return 'dlsite';
  } catch (_e) { /* 読めない送り元は断る */ }
  return '';
}
/** @param {'as' | 'dlsite'} page @param {ApfFetchRequest} req */
function apfAllowed(page, req) {
  let u;
  try { u = new URL(req.url); } catch (_e) { return false; }
  const headers = Object.keys(req.headers || {});
  if (req.method === 'GET') {
    return u.origin === 'https://www.dlsite.com' && u.pathname === '/api/product/maniax/fetchRevision'
      && req.data == null && headers.length === 0;
  }
  if (req.method === 'POST') {
    const port = Number(u.port);
    return page === 'as' && u.protocol === 'http:' && u.hostname === '127.0.0.1' && port >= 1 && port <= 65535
      && u.pathname === '/api/as-results' && u.search === '' && typeof req.data === 'string'
      && headers.every((h) => h === 'Content-Type' || h === 'X-Owned-Token');
  }
  return false;
}
/** @param {ApfFetchRequest} req @returns {Promise<ApfFetchResponse>} */
async function apfFetch(req) {
  const ctl = new AbortController();
  let timedOut = false;
  const timer = req.timeout > 0 ? setTimeout(() => { timedOut = true; ctl.abort(); }, req.timeout) : null;
  try {
    const r = await fetch(req.url, { method: req.method, headers: req.headers, body: req.data, credentials: 'omit', redirect: 'error', signal: ctl.signal });
    return { status: r.status, responseText: await r.text() };
  } catch (e) {
    return timedOut ? { timeout: true } : { error: String(e) };
  } finally {
    if (timer) clearTimeout(timer);
  }
}

export default defineBackground(() => {
  chrome.runtime.onMessage.addListener((/** @type {ApfFetchRequest | BookmarkRequest | undefined} */ msg, sender, sendResponse) => {
    if (msg && msg.type === 'apf-fetch') {
      const page = apfPageOf(sender);
      if (!page || !apfAllowed(page, msg)) { sendResponse({ error: 'この行き先には送れません' }); return false; }
      apfFetch(msg).then(sendResponse);
      return true;
    }
    // ここから下はブックマーク係（plan・apply だけ。DLsite の maniax のページで #gpt-bookmarks= を読んだ bookmark-panel.content.js から）
    const payload = msg && parsePayload(/** @type {BookmarkRequest} */ (msg).hash);
    if (!fromDlsite(sender) || !payload) return false;
    if (msg.type === 'plan') {
      chrome.bookmarks.getTree().then((t) => sendResponse({ plan: planOps(t, payload) }), (e) => sendResponse({ error: String(e) }));
      return true;
    }
    if (msg.type === 'apply') {
      apply(payload).then(sendResponse, (e) => sendResponse({ error: String(e) }));
      return true;
    }
    return false;
  });
});
