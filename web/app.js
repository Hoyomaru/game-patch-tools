// 所持チェック（Web の画面）の骨組み：合言葉・API・メニュー・知らせ・進み具合・合図・明るい／暗い

// ---------- 合言葉 ----------
// 起動の URL の #token=… で受け取り、このタブの sessionStorage に置いて URL から消す
const TOKEN_KEY = 'owned-token';
const store = {
  get(k, area = sessionStorage) { try { return area.getItem(k); } catch { return null; } },
  set(k, v, area = sessionStorage) { try { area.setItem(k, v); } catch { /* 保存できなくても動く */ } },
};
let token = '';
{
  const m = location.hash.match(/^#token=([0-9a-f]+)/);
  if (m) {
    token = m[1];
    store.set(TOKEN_KEY, token);
    history.replaceState(null, '', location.pathname + '#/updates');
  } else {
    token = store.get(TOKEN_KEY) || '';
  }
}

// ---------- 小さな部品 ----------

// el('div', { class: 'x', onclick }, '文字', 子要素…)
export function el(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === null || v === undefined || v === false) continue;
    if (k.startsWith('on') && typeof v === 'function') e.addEventListener(k.slice(2), v);
    else if (k === 'class') e.className = v;
    else if (v === true) e.setAttribute(k, '');
    else e.setAttribute(k, v);
  }
  for (const c of children.flat()) if (c !== null && c !== undefined && c !== false) e.append(c instanceof Node ? c : String(c));
  return e;
}

export function toast(text, kind = 'info') {
  const box = document.getElementById('toasts');
  const t = el('div', { class: `toast ${kind}`, role: kind === 'error' ? 'alert' : 'status' },
    el('div', { class: 'text' }, text),
    el('button', { type: 'button', class: 'close', 'aria-label': '閉じる', onclick: () => t.remove() }, '×'));
  box.append(t);
  if (kind !== 'error') setTimeout(() => t.remove(), kind === 'warn' ? 8000 : 4000);
  return t;
}

// 画面の上の帯。key が同じ帯は 1 つだけ（出し直すと入れ替える）。戻り値で消せる
export function banner(text, kind = 'info', { key = '', closable = true } = {}) {
  const box = document.getElementById('banners');
  if (key) box.querySelector(`[data-key="${CSS.escape(key)}"]`)?.remove();
  const b = el('div', { class: `banner ${kind}`, 'data-key': key || null, role: kind === 'error' ? 'alert' : 'status' },
    el('div', { class: 'text' }, text),
    closable ? el('button', { type: 'button', class: 'close', 'aria-label': '閉じる', onclick: () => b.remove() }, '×') : null);
  box.append(b);
  return () => b.remove();
}
export function clearBanner(key) { document.querySelector(`#banners [data-key="${CSS.escape(key)}"]`)?.remove(); }

// ---------- API ----------

export class ApiError extends Error {
  constructor(message, status) { super(message); this.status = status; }
}

export async function api(method, path, body) {
  let res;
  try {
    res = await fetch(path, {
      method,
      headers: { 'X-Owned-Token': token, ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}) },
      body: body !== undefined ? JSON.stringify(body) : undefined,
      cache: 'no-store',
    });
  } catch {
    lostServer();
    throw new ApiError('所持チェックのサーバーに届きませんでした。', 0);
  }
  const data = res.headers.get('content-type')?.includes('application/json') ? await res.json() : null;
  if (res.status === 403) {
    banner('この画面の合言葉が古くなっています。「所持チェック.bat」で起動し直してください。', 'error', { key: 'token', closable: false });
  }
  if (!res.ok) throw new ApiError(data?.error || `うまくいきませんでした（${res.status}）`, res.status);
  return data;
}

function lostServer() {
  banner('所持チェックのサーバーと連絡が取れません（終了したか、止まっています）。「所持チェック.bat」で起動し直してください。', 'error', { key: 'lost', closable: false });
}

// ---------- 進み具合（裏の処理） ----------

let jobBusy = false;
export const isJobBusy = () => jobBusy;

// 処理を始め、終わるまで画面の上に進み具合と「やめる」を出す。結果を返す。やめたときは ApiError（status 'cancelled'）
export async function runJob(path, body = {}, { title = '' } = {}) {
  if (jobBusy) throw new ApiError('ほかの処理が動いています。終わるのを待ってください。', 409);
  jobBusy = true;
  const box = document.getElementById('progress');
  const msg = document.getElementById('progress-msg');
  const count = document.getElementById('progress-count');
  const bar = box.querySelector('.progress-bar');
  const fill = document.getElementById('progress-fill');
  const cancel = document.getElementById('progress-cancel');
  msg.textContent = title || '処理しています…'; count.textContent = ''; fill.style.width = '0';
  bar.classList.add('indeterminate'); cancel.disabled = false; box.hidden = false;
  let id = null;
  cancel.onclick = async () => {
    cancel.disabled = true; msg.textContent = 'やめています…';
    if (id) { try { await api('POST', `/api/jobs/${id}/cancel`); } catch { /* 終わっていれば何もしない */ } }
  };
  try {
    id = (await api('POST', path, body)).id;
    for (;;) {
      await new Promise(r => setTimeout(r, 500));
      const j = await api('GET', `/api/jobs/${id}`);
      if (j.message && !cancel.disabled) msg.textContent = j.message;
      if (j.total) {
        bar.classList.remove('indeterminate');
        fill.style.width = `${Math.round(100 * j.done / j.total)}%`;
        count.textContent = `${j.done} / ${j.total}`;
      }
      if (j.state === 'done') return j.result;
      if (j.state === 'cancelled') throw new ApiError('やめました。', 'cancelled');
      if (j.state === 'failed') throw new ApiError(j.error || 'うまくいきませんでした。', 'failed');
    }
  } finally {
    box.hidden = true; cancel.onclick = null; jobBusy = false;
  }
}

// ---------- 明るい／暗い ----------
// 最初は Windows の設定に合わせる。切り替えたら覚える（覚えられなくても動く）

const THEME_KEY = 'owned-theme';
const themeButton = document.getElementById('theme-toggle');
const systemDark = () => matchMedia('(prefers-color-scheme: dark)').matches;
function currentTheme() { return document.documentElement.dataset.theme || (systemDark() ? 'dark' : 'light'); }
function applyTheme(t) {
  if (t) document.documentElement.dataset.theme = t;
  themeButton.textContent = currentTheme() === 'dark' ? '明るい表示にする' : '暗い表示にする';
}
applyTheme(store.get(THEME_KEY, localStorage));
themeButton.addEventListener('click', () => {
  const next = currentTheme() === 'dark' ? 'light' : 'dark';
  store.set(THEME_KEY, next, localStorage);
  applyTheme(next);
});
matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => applyTheme(document.documentElement.dataset.theme));

// ---------- 終了と合図 ----------

document.getElementById('quit').addEventListener('click', async () => {
  // 処理の途中なら、区切りまで進めてから終わることを伝える（消している途中などで打ち切らない）
  if (jobBusy && !confirm('処理が動いています。区切りのよいところで止めてから終了します（消す・名前を変えるなどの途中なら、最後まで済ませてから終わります）。\n\n終了しますか？')) return;
  let waiting = false;
  try { waiting = !!(await api('POST', '/api/quit')).waiting; } catch { /* もう止まっていてもよい */ }
  clearInterval(pingTimer);
  document.getElementById('page').replaceChildren(
    el('div', { class: 'empty' }, el('p', {}, waiting
      ? '処理が区切りまで進んだら、所持チェックを終了します。この窓は閉じてかまいません。'
      : '所持チェックを終了しました。この窓は閉じてかまいません。')));
  document.getElementById('banners').replaceChildren();
});

const pingTimer = setInterval(async () => {
  try { await api('GET', '/api/ping'); clearBanner('lost'); } catch { /* lostServer が帯を出す */ }
}, 30000);
api('GET', '/api/ping').catch(() => {});

// ---------- 画面の切り替え ----------

const pages = {
  updates: () => import('./pages/updates.js').then(m => m.mountUpdates),
  check: () => import('./pages/check.js').then(m => m.mountCheck),
  rename: () => import('./pages/rename.js').then(m => m.mountRename),
  dedupe: () => import('./pages/dedupe.js').then(m => m.mountDedupe),
  bookmarks: () => import('./pages/bookmarks.js').then(m => m.mountBookmarks),
  settings: () => import('./pages/settings.js').then(m => m.mountSettings),
};
let unmount = null;

async function route() {
  const name = (location.hash.match(/^#\/(\w+)/) || [])[1] || 'updates';
  const key = pages[name] ? name : 'updates';
  for (const a of document.querySelectorAll('#nav a')) {
    if (a.dataset.route === key) a.setAttribute('aria-current', 'page'); else a.removeAttribute('aria-current');
  }
  if (typeof unmount === 'function') unmount();
  const root = document.getElementById('page');
  root.replaceChildren();
  try {
    const mount = await pages[key]();
    unmount = mount(root) || null;
  } catch (e) {
    // 画面のファイルが読めないときなど。真っ白にせず理由を出す
    unmount = null;
    root.replaceChildren(el('div', { class: 'empty' }, el('p', {}, `この画面を開けませんでした（${e.message}）。所持チェックを起動し直してください。`)));
  }
}

if (!token) banner('合言葉がありません。「所持チェック.bat」から開いてください。', 'error', { key: 'token', closable: false });
addEventListener('hashchange', route);
route();
