// 所持チェック（Web の画面）の骨組み：合言葉・API・知らせ・裏の処理・ページの寿命・メニュー・合図・明るい／暗い
import { followJob } from './lib/job.js';
import { routeName } from './lib/format.js';

// ---------- 合言葉 ----------
// 起動の URL の #token=… で受け取り、このタブの sessionStorage に置いて URL から消す
const TOKEN_KEY = 'owned-token';
const store = {
  get(k, area = sessionStorage) { try { return area.getItem(k); } catch { return null; } },
  set(k, v, area = sessionStorage) { try { area.setItem(k, v); } catch { /* 保存できなくても動く */ } },
};
let token = '';
{
  // &go=/画面 があれば、その画面を開く（GPUI の画面から、まだ移していない画面を開くとき）
  const m = location.hash.match(/^#token=([0-9a-f]+)(?:&go=(\/[\w?=&%.-]*)$)?/);
  if (m) {
    token = m[1];
    store.set(TOKEN_KEY, token);
    history.replaceState(null, '', location.pathname + '#' + (m[2] || '/library'));
  } else {
    token = store.get(TOKEN_KEY) || '';
  }
}

// 終了を押したあと（サーバーに届かないのは当たり前なので、「連絡が取れません」を出さない）
let quitting = false;
const RESTART = 'デスクトップの「所持チェック」で起動し直してください。';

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

// 右下の知らせ。エラーは閉じるまで残す。ほかは少しして消える（マウスやフォーカスが乗っている間は消さない）
export function toast(text, kind = 'info') {
  const box = document.getElementById('toasts');
  const t = el('div', { class: `toast ${kind}`, role: kind === 'error' ? 'alert' : 'status' },
    el('div', { class: 'text' }, text),
    el('button', { type: 'button', class: 'close', 'aria-label': '閉じる', onclick: () => t.remove() }, '×'));
  box.append(t);
  if (kind !== 'error') {
    const ms = kind === 'warn' ? 8000 : 5000;
    let timer = 0;
    const arm = () => { clearTimeout(timer); timer = setTimeout(() => t.remove(), ms); };
    const hold = () => clearTimeout(timer);
    t.addEventListener('mouseenter', hold); t.addEventListener('mouseleave', arm);
    t.addEventListener('focusin', hold); t.addEventListener('focusout', arm);
    arm();
  }
  return t;
}

// 画面の上の帯。key が同じ帯は 1 つだけ（出し直すと入れ替える）。戻り値で消せる。text には要素も渡せる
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

// はじめの案内：ゲームフォルダがまだないと、ライブラリ・更新・フォルダ名・重なった作品は動かない。
// 押してからエラーを出すのでなく、先に帯で知らせる。設定を読んだ・保存したときに呼ぶ（足したら帯を消す）
export function noteSettings(s) {
  if (!s || !Array.isArray(s.gameDirs)) return;
  if (s.gameDirs.length) { clearBanner('setup'); return; }
  if (document.querySelector('#banners [data-key="setup"]')) return;
  banner(['まだゲームフォルダが入っていません。', el('a', { href: '#/settings' }, '設定'),
    'の「ゲームフォルダ」に、ゲームを置いているフォルダを足してください（ライブラリ・更新・フォルダ名・重なった作品は、それから使えます）。'], 'info', { key: 'setup' });
}

// ---------- API ----------

export class ApiError extends Error {
  constructor(message, status) { super(message); this.status = status; }
}
// ページを閉じたので打ち切った要求（知らせは出さない）
export const isAborted = e => e?.status === 'aborted';

export async function api(method, path, body, { signal } = {}) {
  let res;
  try {
    res = await fetch(path, {
      method,
      headers: { 'X-Owned-Token': token, ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}) },
      body: body !== undefined ? JSON.stringify(body) : undefined,
      cache: 'no-store',
      signal,
    });
  } catch {
    if (signal?.aborted) throw new ApiError('', 'aborted');
    lostServer();
    throw new ApiError('所持チェックのサーバーに届きませんでした。', 0);
  }
  let data = null;
  if (res.headers.get('content-type')?.includes('application/json')) {
    try { data = await res.json(); } catch {
      if (signal?.aborted) throw new ApiError('', 'aborted');
      throw new ApiError(`サーバーの答えを読めませんでした（${res.status}）。`, res.status);
    }
  }
  if (res.status === 403) {
    // 403 は合言葉のほか、開いた場所（Host）や、ほかのページからの要求でも返る。合言葉のときだけ「起動し直して」と言う
    if (data?.error === '合言葉が違います') banner(`この画面の合言葉が古くなっています。${RESTART}`, 'error', { key: 'token', closable: false });
    else banner(`所持チェックのサーバーに断られました（${data?.error || '403'}）。${RESTART}`, 'error', { key: 'token', closable: false });
  }
  if (!res.ok) throw new ApiError(data?.error || `うまくいきませんでした（${res.status}）`, res.status);
  clearBanner('lost');
  return data;
}

function lostServer() {
  if (quitting) return;
  banner(`所持チェックのサーバーと連絡が取れません（終了したか、止まっています）。${RESTART}`, 'error', { key: 'lost', closable: false });
}

// ---------- 裏の処理（進み具合と「やめる」） ----------
// 処理の様子はサーバーが持つ。画面は聞きに行くだけなので、ページを移っても、読み込み直しても続きから出せる

const JOB_TITLES = {
  owned: 'ゲームフォルダを調べています…',
  check: '照らし合わせています…',
  'rename-collect': '名前を変えるフォルダを集めています…',
  'rename-search': 'DLsite で検索しています…',
  'rename-titles': '作品名を取っています…',
  'dedupe-collect': '重なった作品を探しています…',
  'dedupe-delete': '消しています…',
  'new-version': '新しい版を取り込んでいます…',
  'bulk-preview': '下見しています…',
  'library-collect': '作品を集めています…',
  'library-covers': 'お店から表紙を取っています…',
};

const progress = {
  box: document.getElementById('progress'),
  msg: document.getElementById('progress-msg'),
  count: document.getElementById('progress-count'),
  bar: document.querySelector('#progress .progress-bar'),
  fill: document.getElementById('progress-fill'),
  cancel: document.getElementById('progress-cancel'),
};
let currentJob = null;
export const isJobBusy = () => !!currentJob;

function track(opts, title) {
  const p = progress;
  p.msg.textContent = title; p.count.textContent = ''; p.fill.style.width = '0';
  p.bar.classList.add('indeterminate'); p.bar.removeAttribute('aria-valuenow');
  p.cancel.disabled = false; p.box.hidden = false;
  const job = followJob({
    ...opts,
    get: id => api('GET', `/api/jobs/${id}`),
    cancel: id => api('POST', `/api/jobs/${id}/cancel`),
    sleep: ms => new Promise(r => setTimeout(r, ms)),
    onUpdate: j => {
      if (j.message && !job.cancelRequested()) p.msg.textContent = j.message;
      if (j.total) {
        const pct = Math.round(100 * j.done / j.total);
        p.bar.classList.remove('indeterminate');
        p.fill.style.width = `${pct}%`;
        p.bar.setAttribute('aria-valuenow', String(pct));
        p.count.textContent = `${j.done} / ${j.total}`;
      }
    },
  });
  currentJob = job;
  // id が届く前に押しても、届いた時点で「やめる」を送る
  p.cancel.onclick = () => { p.cancel.disabled = true; p.msg.textContent = 'やめています…'; job.requestCancel(); };
  return job.promise.finally(() => {
    if (currentJob === job) currentJob = null;
    p.box.hidden = true; p.cancel.onclick = null;
  });
}

// 処理を始め、終わるまで画面の上に進み具合と「やめる」を出す。結果を返す。
// やめたときは status 'cancelled'、失敗は 'failed'、サーバーと連絡が取れなくなったら 'lost' の失敗
export function runJob(path, body = {}, { title = '' } = {}) {
  if (currentJob) return Promise.reject(new ApiError('ほかの処理が動いています。終わるのを待ってください。', 409));
  return track({ start: async () => (await api('POST', path, body)).id }, title || '処理しています…');
}

// 起動したとき（読み込み直したとき）に、動いている処理があれば進み具合を出し直し、終わったら今のページを開き直す
async function resumeJob() {
  let j = null;
  try { j = (await api('GET', '/api/jobs/current')).job; } catch { return; }
  if (!j || currentJob) return;
  let result = null;
  try {
    result = await track({ id: j.id }, j.message || JOB_TITLES[j.kind] || '処理しています…');
    toast('裏で動いていた処理が終わりました。', 'ok');
  } catch (e) {
    toast(e.status === 'cancelled' ? 'やめました。' : e.message, e.status === 'cancelled' ? 'info' : 'error');
  }
  // 「AS で更新を調べる」などは、終わったら開くページがある（押した操作がないので自動では開かず、リンクを出す）
  if (typeof result?.url === 'string' && /^https:\/\//.test(result.url)) {
    banner(['処理が終わりました。続きは ', el('a', { href: result.url, target: '_blank', rel: 'noopener noreferrer' }, 'こちらのページ'), ' で進めてください。'], 'info', { key: 'resumed' });
  }
  route({ focus: false });
}

// ---------- ページの寿命 ----------
// ページは mount(root, ctx) で開く。root はそのページだけの入れ物（閉じたあとに書いても画面には出ない）。
// ctx の api・帯・知らせ・待ち・確認の欄は、ページを閉じると止まる（打ち切る・消す・「やめる」で答える）

let pageSeq = 0;
function makeCtx(root) {
  const ac = new AbortController();
  const keys = new Set(), timers = new Set(), closers = [];
  let alive = true;
  const ctx = {
    root,
    signal: ac.signal,
    get alive() { return alive; },
    api: (method, path, body) => api(method, path, body, { signal: ac.signal }),
    banner(text, kind, opts = {}) {
      if (!alive) return () => {};
      const key = opts.key || `page-${++pageSeq}`;
      keys.add(key);
      return banner(text, kind, { ...opts, key });
    },
    clearBanner,
    toast: (text, kind) => (alive ? toast(text, kind) : null),
    // ms のあとに 1 回。閉じたら動かない。戻り値で取り消せる
    after(ms, fn) {
      const id = setTimeout(() => { timers.delete(id); if (alive) fn(); }, ms);
      timers.add(id);
      return () => { clearTimeout(id); timers.delete(id); };
    },
    // 終わってから ms 待って次（応答が遅くても重ならない）。戻り値で止める
    every(ms, fn) {
      let stopped = false, cancel = null;
      const next = () => { cancel = ctx.after(ms, async () => { try { await fn(); } catch { /* 次で確かめる */ } if (!stopped) next(); }); };
      next();
      return () => { stopped = true; cancel?.(); };
    },
    // 流れ（下見→確認→書き換え）の途中にもう一度押されても、2 つ目は動かさない
    guard(fn) {
      let running = false;
      return async (...args) => {
        if (running) { ctx.toast('いまの操作が終わるのを待ってください。', 'warn'); return undefined; }
        running = true;
        try { return await fn(...args); } finally { running = false; }
      };
    },
    onClose(fn) { closers.push(fn); },
  };
  ctx.close = () => {
    if (!alive) return;
    alive = false;
    ac.abort();
    for (const id of timers) clearTimeout(id);
    timers.clear();
    for (const k of keys) clearBanner(k);
    for (const f of closers) { try { f(); } catch { /* 片付けの失敗で止めない */ } }
  };
  return ctx;
}

// ---------- 明るい／暗い ----------
// 最初は Windows の設定に合わせる。切り替えたら覚える（覚えられなくても動く）。描く前に当てるのは theme-init.js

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

// ---------- 画面の切り替え ----------

const pages = {
  library: () => import('./pages/library.js').then(m => m.mountLibrary),
  updates: () => import('./pages/updates.js').then(m => m.mountUpdates),
  check: () => import('./pages/check.js').then(m => m.mountCheck),
  rename: () => import('./pages/rename.js').then(m => m.mountRename),
  dedupe: () => import('./pages/dedupe.js').then(m => m.mountDedupe),
  bookmarks: () => import('./pages/bookmarks.js').then(m => m.mountBookmarks),
  settings: () => import('./pages/settings.js').then(m => m.mountSettings),
};
const TITLES = { library: 'ライブラリ', updates: '更新', check: '照らし合わせ', rename: 'フォルダ名', dedupe: '重なった作品', bookmarks: 'ブックマーク', settings: '設定' };

let routeSeq = 0;
let active = null;   // { ctx, unmount }

function closeActive() {
  if (!active) return;
  try { active.unmount?.(); } catch { /* 片付けの失敗で止めない */ }
  active.ctx.close();
  active = null;
}

async function route({ focus = true } = {}) {
  if (quitting) return;
  const my = ++routeSeq;
  const key = routeName(location.hash, Object.keys(pages));
  for (const a of document.querySelectorAll('#nav a')) {
    if (a.dataset.route === key) a.setAttribute('aria-current', 'page'); else a.removeAttribute('aria-current');
  }
  document.title = `${TITLES[key]} - 所持チェック`;
  refreshNav();
  closeActive();
  const main = document.getElementById('page');
  main.setAttribute('aria-label', TITLES[key]);
  const root = el('div', { class: 'page-root' }, el('p', { class: 'loading', role: 'status' }, '読み込んでいます…'));
  main.replaceChildren(root);
  // メニューで移ったら、ページの入れ物にフォーカスを移す（キーボード・読み上げで、続きをページの頭から辿れる）
  if (focus) main.focus({ preventScroll: true });
  let mount;
  try {
    mount = await pages[key]();
  } catch (e) {
    // 画面のファイルが読めないときなど。真っ白にせず理由を出す
    if (my === routeSeq) root.replaceChildren(el('div', { class: 'empty' }, el('p', {}, `この画面を開けませんでした（${e.message}）。所持チェックを起動し直してください。`)));
    return;
  }
  // 読み込んでいる間に別の画面へ移ったら、古いほうは開かない
  if (my !== routeSeq || quitting) return;
  const ctx = makeCtx(root);
  const unmount = mount(root, ctx);
  active = { ctx, unmount: typeof unmount === 'function' ? unmount : null };
}

// ---------- 終了と合図 ----------

const onHashChange = () => route();
let pingTimer = 0;

document.getElementById('quit').addEventListener('click', async () => {
  // 処理の途中なら、区切りまで進めてから終わることを伝える（消している途中などで打ち切らない）
  if (currentJob && !confirm('処理が動いています。区切りのよいところで止めてから終了します（消す・名前を変えるなどの途中なら、最後まで済ませてから終わります）。\n\n終了しますか？')) return;
  let waiting = false;
  try { waiting = !!(await api('POST', '/api/quit')).waiting; } catch { /* もう止まっていてもよい */ }
  quitting = true;
  clearInterval(pingTimer);
  removeEventListener('hashchange', onHashChange);
  closeActive();
  // メニューと終了のボタンは、もう押せなくする（押してもサーバーがない）
  document.querySelector('.side').inert = true;
  document.getElementById('banners').replaceChildren();
  document.title = '終了しました - 所持チェック';
  document.getElementById('page').replaceChildren(
    el('div', { class: 'empty' }, el('p', { role: 'status' }, waiting
      ? '処理が区切りまで進んだら、所持チェックを終了します。この窓は閉じてかまいません。'
      : '所持チェックを終了しました。この窓は閉じてかまいません。')));
});

// 読めなかった保存ファイル（サーバーが横に写して、空の状態で続けたもの）を帯で知らせる。新しい写しが出たときだけ出し直す
const brokenSeen = new Set();
function showBroken(list) {
  const fresh = (list || []).filter(b => !brokenSeen.has(b.copy));
  if (!fresh.length) return;
  for (const b of fresh) brokenSeen.add(b.copy);
  const all = (list || []).map(b => `・${b.file} → ${b.copy}`);
  banner(['読めなかったファイルがあったので、中身を横に写して、空の状態で続けました（写しはこのツールのフォルダにあります）。', ...all].join('\n'), 'warn', { key: 'broken' });
}
// メニューの数（更新：新しい版があって、まだ直していない作品・ライブラリ：遊んでいる作品）。ページを移るたびと 30 秒ごとに聞き直す
function setNavCount(route, n, label) {
  const a = document.querySelector(`#nav a[data-route="${route}"]`);
  if (!a) return;
  a.querySelector('.nav-count')?.remove();
  if (n > 0) a.append(' ', el('span', { class: `tag nav-count ${route}`, title: label }, el('span', { class: 'sr-only' }, `（${label}）`), el('span', { 'aria-hidden': 'true' }, String(n))));
}
let navSeq = 0;
export async function refreshNav() {
  if (!token || quitting) return;
  const my = ++navSeq;
  let n;
  try { n = await api('GET', '/api/nav'); } catch { return; }
  if (my !== navSeq || quitting) return;
  setNavCount('updates', n.updates, `新しい版がある作品 ${n.updates} 件`);
  setNavCount('library', n.playing, `遊んでいる作品 ${n.playing} 件`);
}

const ping = () => api('GET', '/api/ping').then(r => showBroken(r?.broken)).catch(() => { /* lostServer が帯を出す */ });
pingTimer = setInterval(() => { ping(); refreshNav(); }, 30000);
ping();
if (token) api('GET', '/api/settings').then(noteSettings).catch(() => { /* 帯は api が出す */ });

if (!token) banner(`合言葉がありません。デスクトップの「所持チェック」（か、このツールのフォルダの 所持チェック.exe）から開いてください。`, 'error', { key: 'token', closable: false });
addEventListener('hashchange', onHashChange);
route({ focus: false });
resumeJob();
