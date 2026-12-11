// 「フォルダ名」の画面：手元のフォルダ・ファイルの名前を「RJ番号 正式な作品名 v版」にそろえる。変えた記録から戻す
import { el, runJob, isJobBusy } from '../app.js';
import { whenText, limitRows, searchUrls } from '../lib/format.js';
import { makeAsk } from '../ui/bookmark-ops.js';
import { openFolder, reportError, tableWrap, moreRows, keepFocus, failedState, extLink, ROW_LIMIT } from '../ui/common.js';

const ORDER = { ok: 0, nocode: 1 };
const collator = new Intl.Collator('ja');
const byStateAndName = (a, b) => ((ORDER[a.state] ?? 2) - (ORDER[b.state] ?? 2)) || collator.compare(a.oldName, b.oldName);

export function mountRename(root, ctx) {
  const s = { data: null, sorted: [], chosen: new Set(), edit: null, limit: ROW_LIMIT };
  const opBox = el('div');
  const ask = makeAsk(opBox, ctx.signal);
  let tableBox = null, barBox = null;

  function setData(d) { s.data = d; s.sorted = [...d.rows].sort(byStateAndName); }

  async function load(resetChoice = false) {
    try {
      setData(await ctx.api('GET', '/api/rename'));
      if (resetChoice) s.chosen = new Set(s.data.rows.filter(r => r.state === 'ok' && r.auto).map(r => r.id));
      else s.chosen = new Set([...s.chosen].filter(id => s.data.rows.some(r => r.id === id && r.state === 'ok')));
      render();
    } catch (e) { if (ctx.alive) root.replaceChildren(failedState(e.message, () => load(resetChoice))); }
  }

  // 対象を集める → （要れば）DLsite で検索 → （要れば）作品名を取る
  const collect = ctx.guard(async () => {
    if (isJobBusy()) { ctx.toast('ほかの処理が動いています。終わるのを待ってください。', 'warn'); return; }
    try {
      const c = await runJob('/api/rename/collect', {}, { title: '名前を変えるフォルダを集めています…' });
      if (!c.count) {
        await load(true);
        ctx.banner('名前を変えられるフォルダはありません（名前に RJ番号が入っていない作品が見つかりませんでした。「たぶん持っている」は、照らし合わせで確かめると対象になります）。', 'info', { key: 'rename' });
        return;
      }
      let needTitles = c.needTitles;
      if (c.searchTerms) {
        const go = await ask(`RJ番号がわからない ${c.searchTerms} 件を DLsite で検索しますか`, [
          'ブックマークにない作品のうち、RJ番号がわからないものを DLsite で検索して、候補を出します。',
          '送るのは検索する言葉（ゲームの中の作品名か、フォルダ名を整えたもの）だけです。1 件に 1 秒ほどかかり、途中で止められます。',
          '検索しなくても、一覧で自分で番号を入れられます。',
        ], [['検索する', true, true], ['検索しない', false]]);
        if (go) {
          const r = await runJob('/api/rename/search', {}, { title: 'DLsite で検索しています…' });
          needTitles = r.needTitles;
          if (r.gaveUp) ctx.banner(`DLsite につながらないことが続いたので、検索を止めました（${r.searched} 件まで調べました）。ネットにつながっているか確かめてから、もう一度「対象を集める」を押すと、残りを検索します。`, 'warn', { key: 'rename' });
        }
      }
      if (needTitles && ctx.alive) {
        const go = await ask(`正式な作品名を取るため、番号 ${needTitles} 件を送ります`, [
          '新しい名前に使う正式な作品名を、DLsite（Steam・FANZA・BOOTH・Getchu・DiGiket の作品はそのお店）から取ります。送るのは番号だけです。',
        ], [['送る', true, true], ['送らない', false]]);
        if (go) {
          const t = await runJob('/api/rename/titles', {}, { title: '作品名を取っています…' });
          if (t.failed) ctx.banner(`${t.failed} 件はお店から作品名を取れませんでした（ネットにつながっているか確かめてください）。`, 'warn', { key: 'rename-titles' });
        }
      }
      await load(true);
    } catch (e) {
      reportError(ctx, e);
      await load(true);
    }
  });

  // ---------- 番号を決める・作品名を入れる ----------

  // 作品名は裏の処理で取る（お店が遅くても画面が止まらない。進み具合と「やめる」が出る）。取れなかったら false
  async function fetchTitle(code) {
    s.edit = null; render();
    let ok = false;
    try {
      const t = await runJob('/api/rename/titles', { code }, { title: `${code} の作品名を取っています…（送るのは番号だけ）` });
      ok = !t.failed;
    } catch (e) {
      if (ctx.alive) ctx.toast(e.status === 'cancelled' ? '作品名を取るのをやめました。' : e.message, 'warn');
    }
    // 取れても取れなくても一覧を読み直す（状態が「作品名を取っていない」から変わる）
    try { if (ctx.alive) setData(await ctx.api('GET', '/api/rename')); } catch { /* 次に開いたときに読み直す */ }
    return ok;
  }

  const setCode = ctx.guard(async (row, text) => {
    try {
      const r = await ctx.api('POST', `/api/rename/${row.id}/code`, { text, gen: s.data.gen });
      setData(r.list);
      let needTitle = r.needTitle;
      if (r.fetchTitle) needTitle = !(await fetchTitle(r.code)) && !!r.store;
      if (!ctx.alive) return;
      if (needTitle) { s.edit = { id: row.id, mode: 'manual', store: r.store, note: `${r.store} の作品名をお店から取れませんでした。作品名を入れてください。` }; }
      else { s.edit = null; const nr = s.data.rows.find(x => x.id === row.id); if (nr?.state === 'ok') s.chosen.add(row.id); }
      render();
    } catch (e) {
      if (!ctx.alive) return;
      s.edit = { id: row.id, mode: 'manual', store: '', note: '番号やお店の URL ではなかったので、作品名を入れてください（ほかのお店で買った作品など）。' };
      ctx.toast(e.message, 'warn');
      render();
    }
  });

  const setManual = ctx.guard(async (row, store, title) => {
    try {
      setData((await ctx.api('POST', `/api/rename/${row.id}/manual`, { store, title, gen: s.data.gen })).list);
      s.edit = null;
      const nr = s.data.rows.find(x => x.id === row.id); if (nr?.state === 'ok') s.chosen.add(row.id);
      render();
    } catch (e) { reportError(ctx, e); }
  });

  // 自分で調べるための手がかり（フォルダ名・ゲームの中の作品名・exe の名前）。コピーと、ブラウザで検索
  async function copyText(text) {
    try { await navigator.clipboard.writeText(text); ctx.toast(`「${text}」をコピーしました。`, 'info'); }
    catch { ctx.toast('コピーできませんでした。', 'warn'); }
  }

  function wordsBox(r) {
    const words = r.words || [];
    if (!words.length) return null;
    return el('div', { class: 'rename-words' },
      el('div', { class: 'label' }, '調べるための手がかり（検索で作品ページを見つけたら、その URL を下に貼ってください）'),
      el('ul', { class: 'path-list' }, ...words.map(w => {
        const u = searchUrls(w.term);
        return el('li', {},
          el('span', {}, el('span', { class: 'faint' }, `${w.kind}　`), w.text),
          el('span', { class: 'buttons', style: 'margin-top:0' },
            el('button', { type: 'button', class: 'btn small', 'aria-label': `${w.kind}「${w.text}」をコピー`, onclick: () => copyText(w.text) }, 'コピー'),
            u ? extLink(u.dlsite, 'DLsite で検索') : null,
            u ? extLink(u.google, 'Google で検索') : null));
      })));
  }

  function editorRow(r) {
    const e = s.edit;
    const close = () => { s.edit = null; render(); };
    if (e.mode === 'code') {
      const input = el('input', { class: 'input', type: 'text', value: r.code && !r.code.startsWith('Manual:') ? r.code : '', placeholder: 'RJ01234567 か、DLsite・Steam・FANZA・BOOTH・Getchu・DiGiket の作品ページの URL', 'aria-label': '番号か URL', style: 'flex:1;min-width:260px' });
      const ok = () => {
        if (input.value.trim()) return setCode(r, input.value);
        s.edit = { id: r.id, mode: 'manual', store: '', note: '' };
        return render();
      };
      input.addEventListener('keydown', ev => { if (ev.key === 'Enter') ok(); if (ev.key === 'Escape') close(); });
      queueMicrotask(() => input.focus());
      return el('div', { class: 'editor' },
        wordsBox(r),
        el('div', { class: 'label' }, `「${r.oldName}」の RJ番号か、作品ページの URL（DLsite・Steam・FANZA・BOOTH・Getchu・DiGiket）`),
        el('div', { class: 'buttons', style: 'margin-top:0' }, input,
          el('button', { type: 'button', class: 'btn primary small', onclick: ok }, '決める'),
          el('button', { type: 'button', class: 'btn small', onclick: () => { s.edit = { id: r.id, mode: 'manual', store: '', note: '' }; render(); } }, 'ほかのお店（作品名を入れる）'),
          el('button', { type: 'button', class: 'btn small', onclick: close }, 'やめる')));
    }
    const store = el('input', { class: 'input', type: 'text', value: e.store || '', placeholder: '例：Steam 123456・DMM など（空でもよい）', 'aria-label': 'お店の名前', style: 'width:220px' });
    const title = el('input', { class: 'input', type: 'text', placeholder: '正式な作品名', 'aria-label': '正式な作品名', style: 'flex:1;min-width:220px' });
    const ok = () => setManual(r, store.value, title.value);
    title.addEventListener('keydown', ev => { if (ev.key === 'Enter') ok(); if (ev.key === 'Escape') close(); });
    store.addEventListener('keydown', ev => { if (ev.key === 'Escape') close(); });
    queueMicrotask(() => title.focus());
    return el('div', { class: 'editor' },
      e.note ? el('p', { style: 'margin:0' }, e.note) : null,
      el('div', { class: 'buttons', style: 'margin-top:0' },
        el('label', { class: 'field' }, el('span', { class: 'label' }, 'お店の名前（フォルダ名の頭に付けます）'), store),
        el('label', { class: 'field', style: 'flex:1' }, el('span', { class: 'label' }, '正式な作品名'), title)),
      el('div', { class: 'buttons' },
        el('button', { type: 'button', class: 'btn primary small', onclick: ok }, '決める'),
        el('button', { type: 'button', class: 'btn small', onclick: close }, 'やめる')));
  }

  // ---------- 名前を変える・戻す ----------

  const apply = ctx.guard(async () => {
    const ids = [...s.chosen];
    const ok = await ask(`${ids.length} 件のフォルダ・ファイルの名前を変えます`, [
      'ゲームを起動中のものは変えられません。閉じてから進めてください。',
      '変えた記録を残すので、この画面の下の「戻す」で元に戻せます。',
    ], [['名前を変える', true, true], ['やめる', false]]);
    if (!ok) return;
    try {
      const r = await ctx.api('POST', '/api/rename/apply', { ids, gen: s.data.gen });
      const lines = [`${r.done} 件の名前を変えました。` + (r.log ? `（記録：${r.log.split(/[\\/]/).pop()}。下の「戻す」で戻せます）` : '')];
      for (const f of r.failed.slice(0, 10)) lines.push(`・${f.oldName} → ${f.reason}`);
      if (r.failed.length > 10) lines.push(`…ほか ${r.failed.length - 10} 件`);
      ctx.banner(lines.join('\n'), r.failed.length ? 'warn' : 'info', { key: 'rename' });
      await load(true);
    } catch (e) { reportError(ctx, e); await load(true); }
  });

  const undo = ctx.guard(async log => {
    const ok = await ask(`「${log.name}」の ${log.count} 件を元の名前に戻します`, ['ゲームを起動中のものは戻せません。'], [['戻す', true, true], ['やめる', false]]);
    if (!ok) return;
    try {
      const r = await ctx.api('POST', '/api/rename/undo', { log: log.path });
      const lines = [`${r.done} 件を元の名前に戻しました。`];
      for (const x of (r.skipped || []).slice(0, 10)) lines.push(`・${x.name} → ${x.reason}`);
      ctx.banner(lines.join('\n'), (r.skipped || []).length ? 'warn' : 'info', { key: 'rename' });
      await load(true);
    } catch (e) { reportError(ctx, e); }
  });

  // ---------- 描く ----------

  function render() {
    if (!s.data) return;
    const d = s.data;
    tableBox = el('div'); barBox = el('div', { class: 'delete-bar-box' });
    const head = el('div', { class: 'page-head' },
      el('h1', {}, 'フォルダ名をそろえる'),
      d.collected ? el('span', { class: 'meta' }, `対象 ${d.rows.length} 件　・　変えられる ${d.rows.filter(r => r.state === 'ok').length} 件`) : null,
      el('span', { class: 'grow' }),
      el('button', { type: 'button', class: 'btn primary', 'data-focus': 'collect', onclick: collect }, d.collected ? '集め直す' : '対象を集める'));
    const intro = el('p', { class: 'settings-line', style: 'margin-top:-8px' },
      '持っている作品のフォルダ・ファイルの名前を「RJ番号 正式な作品名 v版」に変えます（版は今の名前から読めたときだけ）。最初からチェックが付くのは、手がかりが確かなものだけです。');
    const parts = [head, intro, opBox];
    if (!d.collected) parts.push(el('div', { class: 'empty' }, el('p', {}, '「対象を集める」を押すと、名前を変えられるフォルダ・ファイルを集めます。'),
      el('button', { type: 'button', class: 'btn primary', onclick: collect }, '対象を集める')));
    else parts.push(tableBox, barBox);
    parts.push(logsSection());
    keepFocus(() => {
      root.replaceChildren(...parts);
      if (d.collected) { renderTable(); renderBar(); }
    });
  }

  function renderTable() {
    const rows = s.sorted;
    if (!rows.length) { tableBox.replaceChildren(el('div', { class: 'empty' }, el('p', { style: 'margin:0' }, '名前を変えられるフォルダはありません。'))); return; }
    // 開いている入力の行は、残りの中にあっても出す
    let { shown, rest } = limitRows(rows, s.limit);
    if (s.edit && !shown.some(r => r.id === s.edit.id)) {
      const er = rows.find(r => r.id === s.edit.id);
      if (er) { shown = [...shown, er]; rest--; }
    }
    const body = el('tbody');
    for (const r of shown) {
      const ok = r.state === 'ok';
      const box = el('input', { type: 'checkbox', 'aria-label': `${r.oldName} の名前を変える`, 'data-focus': `c:${r.id}`, checked: (ok && s.chosen.has(r.id)) || null, disabled: !ok || null,
        onchange: e => { e.target.checked ? s.chosen.add(r.id) : s.chosen.delete(r.id); renderBar(); } });
      let codeCell;
      if (r.canEditCode && (r.choices.length > 1 || (!r.code && r.choices.length))) {
        const sel = el('select', { class: 'input', 'aria-label': `${r.oldName} の番号`, 'data-focus': `s:${r.id}` },
          r.code ? null : el('option', { value: '' }, '（選ぶ）'),
          ...r.choices.map(c => el('option', { value: c.code, selected: c.code === r.code || null }, c.label)));
        sel.addEventListener('change', () => { if (sel.value) setCode(r, sel.value); });
        codeCell = sel;
      } else codeCell = el('span', {}, r.codeLabel || (r.choices[0]?.label ?? '—'));
      const tr = el('tr', { class: ok ? null : 'muted-row' },
        el('td', { class: 'del' }, box),
        el('td', { class: 'path' }, el('button', { type: 'button', class: 'btn link', title: 'フォルダの場所を開く', onclick: () => openFolder(ctx, r.path) }, r.oldName)),
        el('td', {}, codeCell, r.canEditCode ? el('button', { type: 'button', class: 'btn small ghost', 'aria-label': `${r.oldName} の番号を入れる`, 'data-focus': `e:${r.id}`, onclick: () => { s.edit = { id: r.id, mode: 'code' }; render(); } }, '入れる…') : null),
        el('td', { class: 'path' }, r.newName || ''),
        el('td', { class: 'faint' }, r.clueText || ''),
        el('td', { class: 'faint' }, r.how || ''),
        el('td', {}, el('span', { class: `tag ${ok ? 'status owned' : r.state === 'nocode' ? 'status maybe' : 'status notowned'}` }, r.stateText)));
      body.append(tr);
      if (s.edit?.id === r.id) body.append(el('tr', { class: 'detail' }, el('td', { colspan: '7' }, editorRow(r))));
    }
    keepFocus(() => tableBox.replaceChildren(tableWrap(el('table', { class: 'table rename' },
      el('thead', {}, el('tr', {}, el('th', { class: 'del' }, '変える'), el('th', {}, '今の名前'), el('th', {}, '番号'), el('th', {}, '新しい名前'), el('th', {}, '手がかり'), el('th', {}, '決め手'), el('th', {}, '状態'))),
      body)), ...[moreRows(rest, () => { s.limit = Infinity; renderTable(); })].filter(Boolean)));
  }

  function renderBar() {
    const n = s.chosen.size;
    keepFocus(() => barBox.replaceChildren(n ? el('div', { class: 'delete-bar' },
      el('span', {}, `チェックした ${n} 件`), el('span', { class: 'grow' }),
      el('button', { type: 'button', class: 'btn primary', 'data-focus': 'apply', onclick: apply }, '名前を変える…')) : ''));
  }

  function logsSection() {
    const logs = s.data.logs || [];
    return el('section', { class: 'card', style: 'margin-top:24px' },
      el('h2', {}, 'フォルダ名を戻す'),
      el('p', { class: 'help' }, '名前を変えた記録から、元の名前に戻します（更新の画面で版を直したものも入っています）。'),
      logs.length ? el('ul', { class: 'path-list' }, ...logs.map(l => el('li', {},
        el('span', {}, `${whenText(l.at)}　${l.name}`, el('span', { class: 'faint' }, `（戻せるもの ${l.count} 件）`)),
        el('button', { type: 'button', class: 'btn small', 'aria-label': `${whenText(l.at)}の「${l.name}」を戻す`, 'data-focus': `undo:${l.path}`, disabled: !l.count || null, onclick: () => undo(l) }, '戻す…'))))
        : el('p', { class: 'faint', style: 'margin:0' }, '名前を変えた記録はまだありません。'));
  }

  load(true);
}
