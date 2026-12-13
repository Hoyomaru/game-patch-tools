// Game Patch Tools：Tampermonkey の AS Patch Finder（2.1.0）から、保存を拡張機能へ移す。
// - AS のページで、ユーザースクリプトが <html> に data-apf-userscript を付けていたら、ページの下に知らせを出す
// - 「中身を確かめる」を押したら（isTrusted のときだけ）ユーザースクリプトに保存を頼み、件数を見せる
// - 「移す」を押したら（isTrusted のときだけ）chrome.storage.local に入れる
// ページのスクリプトからも偽の中身を渡せるので、押す前に件数を見せ、押したときだけ移す。
// 移すのは結果・印・手元の版・DLsite の更新情報だけで、ブックマークには触らない。
'use strict';
(function (root) {
  const KEYS = ['apf-auto', 'apf-marks', 'apf-local', 'apf-rev'];
  const DONE_KEY = 'gpt-apf-migrated';
  const MAX_CHARS = 64 * 1024 * 1024;
  const WAIT_MS = 5000;

  // 渡された中身（JSON の文字列）を確かめて、保存する値と件数にする。だめなら { error }
  function parseHandover(detail, nonce) {
    const bad = { error: '渡された中身の形が違います' };
    if (typeof detail !== 'string' || detail.length > MAX_CHARS) return bad;
    let o;
    try { o = JSON.parse(detail); } catch { return { error: '渡された中身を読めません' }; }
    if (!o || typeof o !== 'object') return bad;
    if (o.nonce !== nonce) return { error: 'ほかの頼みへの答えです', other: true };
    if (!o.values || typeof o.values !== 'object') return bad;
    const values = {}, parsed = {};
    for (const [k, v] of Object.entries(o.values)) {
      if (!KEYS.includes(k)) continue;   // 知らない種類は移さない
      if (typeof v !== 'string') return bad;
      let p;
      try { p = JSON.parse(v); } catch { return bad; }
      if (!p || typeof p !== 'object' || Array.isArray(p)) return bad;
      values[k] = v;   // apf.js が GM_getValue で読むのと同じ、JSON の文字列のまま入れる
      parsed[k] = p;
    }
    if (!Object.keys(values).length) return { error: 'Tampermonkey の AS Patch Finder に、移す保存がありません' };
    return { values, counts: countsOf(parsed), from: typeof o.from === 'string' ? o.from.slice(0, 20) : '' };
  }

  function countsOf(p) {
    const a = p['apf-auto'] || {};
    const len = (x) => (Array.isArray(x) ? x.length : 0);
    const size = (x) => (x && typeof x === 'object' && !Array.isArray(x) ? Object.keys(x).length : 0);
    return {
      results: size(a.results),
      wish: len(a.lists ? a.lists.wish : a.queue),   // 1.6.0 までのリストは「気になる」
      owned: len(a.lists ? a.lists.owned : null),
      marks: size(p['apf-marks']),
      local: size(p['apf-local']),
      rev: size(p['apf-rev']),
    };
  }

  function countsText(c) {
    return `自動検索の結果 ${c.results}件、気になる作品 ${c.wish}件、持っている作品 ${c.owned}件、` +
      `確認済み・見送りの印 ${c.marks}件、手元の版 ${c.local}件、DLsite の更新情報 ${c.rev}件`;
  }

  root.GptApfMigrate = { parseHandover, countsText, KEYS, DONE_KEY };

  if (typeof document === 'undefined' || !/(^|\.)anime-sharing\.com$/.test(location.hostname)) return;

  // ---------- 画面 ----------
  const html = document.documentElement;
  const scriptVer = () => html.getAttribute('data-apf-userscript');
  let host = null, box = null;

  function bar() {
    if (box) return box;
    host = document.createElement('div');
    const sh = host.attachShadow({ mode: 'closed' });
    const st = document.createElement('style');
    st.textContent = `
      .b{position:fixed;left:12px;bottom:12px;z-index:2147483001;max-width:560px;padding:10px 12px;
        background:#fff;color:#111;border:2px solid #2563eb;border-radius:8px;box-shadow:0 4px 16px rgba(0,0,0,.25);
        font:13px/1.6 system-ui,"Yu Gothic UI",sans-serif}
      .h{font-weight:bold;margin-bottom:4px}
      .r{display:flex;gap:8px;margin-top:8px;flex-wrap:wrap}
      button{font:inherit;padding:3px 12px;cursor:pointer}
      button.p{background:#2563eb;color:#fff;border:1px solid #2563eb;border-radius:4px}
      .w{color:#b45309}`;
    box = document.createElement('div');
    box.className = 'b';
    sh.append(st, box);
    document.body.appendChild(host);
    return box;
  }

  function show(lines, buttons) {
    const b = bar();
    b.replaceChildren();
    const h = document.createElement('div');
    h.className = 'h';
    h.textContent = 'Game Patch Tools：AS Patch Finder の引っ越し';
    b.appendChild(h);
    for (const l of lines) {
      const d = document.createElement('div');
      if (typeof l === 'string') d.textContent = l; else { d.textContent = l.text; d.className = l.cls; }
      b.appendChild(d);
    }
    const r = document.createElement('div');
    r.className = 'r';
    for (const [text, fn, primary] of buttons) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.textContent = text;
      if (primary) btn.className = 'p';
      // ページのスクリプトから押されたもの（isTrusted でない）では動かない
      btn.addEventListener('click', (e) => { if (e.isTrusted) fn(); });
      r.appendChild(btn);
    }
    b.appendChild(r);
  }

  const close = () => { if (host) host.remove(); host = box = null; };

  async function start() {
    let st;
    try { st = await chrome.storage.local.get(null); } catch (e) { console.error('[Game Patch Tools] 保存を読めません', e); return; }
    const done = st[DONE_KEY];
    if (done) {
      show([`拡張機能に移し終えています（${new Date(done.at).toLocaleString()}）。`,
        `Tampermonkey の AS Patch Finder（${scriptVer()}）は、もう使わないので消してください。`],
      [['もう一度移す', ask], ['閉じる', close]]);
    } else {
      show([`Tampermonkey の AS Patch Finder（${scriptVer()}）が入っています。`,
        '保存（自動検索の結果・印・手元の版）を、この拡張機能に移せます。まず中身を確かめます。'],
      [['中身を確かめる', ask, true], ['あとで', close]]);
    }
  }

  // ユーザースクリプトに保存を頼む（答えは apf-migrate-data の detail に JSON の文字列で来る）
  function ask() {
    const nonce = crypto.randomUUID();
    let timer = 0;
    const onData = (e) => {
      const r = parseHandover(e.detail, nonce);
      if (r.other) return;   // 前に頼んだ分の答えなど
      document.removeEventListener('apf-migrate-data', onData);
      clearTimeout(timer);
      if (r.error) show([{ text: r.error, cls: 'w' }], [['閉じる', close]]);
      else confirmMove(r);
    };
    document.addEventListener('apf-migrate-data', onData);
    timer = setTimeout(() => {
      document.removeEventListener('apf-migrate-data', onData);
      show([{ text: 'Tampermonkey の AS Patch Finder から答えがありませんでした。Tampermonkey で 2.1.0 になっているか確かめてください。', cls: 'w' }], [['閉じる', close]]);
    }, WAIT_MS);
    document.dispatchEvent(new CustomEvent('apf-migrate-request', { detail: nonce }));
  }

  async function confirmMove(r) {
    let has = false;
    try { has = Object.keys(await chrome.storage.local.get(Object.keys(r.values))).length > 0; } catch { /* 見せるだけなので、わからなければ出さない */ }
    const lines = [`Tampermonkey の AS Patch Finder（${r.from || '版不明'}）の保存：`, countsText(r.counts) + '。'];
    if (has) lines.push({ text: 'この拡張機能にある同じ種類の保存は、これで置き換わります。', cls: 'w' });
    lines.push('数が合っていれば「移す」を押してください。');
    show(lines, [['移す', () => move(r), true], ['やめる', close]]);
  }

  async function move(r) {
    try {
      await chrome.storage.local.set(Object.assign({}, r.values, { [DONE_KEY]: { at: Date.now(), from: r.from } }));
    } catch (e) {
      show([{ text: '移せませんでした: ' + (e && e.message), cls: 'w' }], [['閉じる', close]]);
      return;
    }
    show(['移しました。', 'Tampermonkey の AS Patch Finder を消して（または止めて）から、ページを読み込み直してください。'],
      [['読み込み直す', () => location.reload(), true]]);
  }

  // ユーザースクリプトは document_idle に動くので、印があとから付くこともある
  if (scriptVer()) start();
  else {
    const mo = new MutationObserver(() => { if (scriptVer()) { mo.disconnect(); start(); } });
    mo.observe(html, { attributes: true, attributeFilter: ['data-apf-userscript'] });
  }
})(self);
