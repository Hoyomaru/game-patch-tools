// Ludifolio：AS Patch Finder（apf.js）のための、Tampermonkey の GM_* の代わり。
// - 保存：起動時に chrome.storage.local の apf-* を手元の写しに読み込み、GM_getValue はその写しから、すぐに返す。
//   GM_setValue は写しと chrome.storage.local の両方に書く。ほかのタブの書き込みは chrome.storage.onChanged で写しに取り込む。
// - 通信：GM_xmlhttpRequest は service worker（background.js）に頼んで fetch してもらう。
//   行き先は DLsite の更新情報の API と、Ludifolio（127.0.0.1）の /api/as-results だけ（ほかは background.js が断る）。
// entrypoints/apf.content.js が、apf.js より先に installApfShim(self) を呼ぶ。
/** @param {WindowOrWorkerGlobalScope} root */
export function installApfShim(root) {
  const PREFIX = 'apf-';
  /** @type {Record<string, unknown>} */
  const copy = {};
  // 自分で書いて、まだ onChanged で戻ってきていない値（キーごとに書いた順）
  /** @type {Record<string, unknown[]>} */
  const pending = {};

  // 読めなかったら始めない（空の写しのまま書くと、保存してある結果を消してしまう）
  const ready = chrome.storage.local.get(null).then((all) => {
    for (const [k, v] of Object.entries(all)) if (k.startsWith(PREFIX)) copy[k] = v;
  });

  // ほかのタブの書き込みを写しに取り込む。
  // 自分の書き込みがまだ戻ってきていない間は、写しのほうが新しい（その書き込みがあとで保存を上書きする）ので取り込まない
  chrome.storage.onChanged.addListener((changes, area) => {
    if (area !== 'local') return;
    for (const [k, c] of Object.entries(changes)) {
      if (!k.startsWith(PREFIX)) continue;
      const mine = pending[k];
      if (mine && mine.length) {
        const i = mine.indexOf(c.newValue);
        if (i >= 0) mine.splice(0, i + 1);
        if (mine.length) continue;
      }
      if ('newValue' in c) copy[k] = c.newValue; else delete copy[k];
    }
  });

  /** @param {string} key @param {any} [def] @returns {any} */
  function GM_getValue(key, def) {
    return Object.prototype.hasOwnProperty.call(copy, key) ? copy[key] : def;
  }

  /** @param {string} key @param {unknown} value */
  function GM_setValue(key, value) {
    copy[key] = value;
    if (!pending[key]) pending[key] = [];
    pending[key].push(value);
    chrome.storage.local.set({ [key]: value }).catch((e) => {
      const mine = pending[key], i = mine ? mine.indexOf(value) : -1;
      if (i >= 0) mine.splice(i, 1);
      console.error('[Ludifolio] 保存に失敗しました', key, e);
    });
  }

  // Tampermonkey と同じ形で受けて、同じ形で返す（onload に { status, responseText }、onerror・ontimeout）
  /** @param {GmRequest} o */
  function GM_xmlhttpRequest(o) {
    /** @type {ApfFetchRequest} */
    const req = { type: 'apf-fetch', method: o.method || 'GET', url: o.url, headers: o.headers || {}, data: o.data == null ? null : String(o.data), timeout: o.timeout || 0 };
    /** @param {ApfFetchResponse | undefined} r */
    const fail = (r) => { try { o.onerror && o.onerror(r || {}); } catch (e) { console.error(e); } };
    /** @type {Promise<ApfFetchResponse | undefined>} */
    let p;
    try { p = chrome.runtime.sendMessage(req); } catch (e) { fail({ error: String(e) }); return; }
    p.then((r) => {
      if (r && r.timeout) { if (o.ontimeout) o.ontimeout(r); else fail(r); }
      else if (r && typeof r.status === 'number') { if (o.onload) o.onload({ status: r.status, responseText: r.responseText || '' }); }
      else fail(r);
    }, (e) => fail({ error: String(e) }));
  }

  root.GM_getValue = GM_getValue;
  root.GM_setValue = GM_setValue;
  root.GM_xmlhttpRequest = GM_xmlhttpRequest;
  root.GptApfShim = { ready };
}
