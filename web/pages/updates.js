// 「更新」の画面：持っている作品のうち、AS に手元より新しい版があるもの
import { el, runJob, isJobBusy } from '../app.js';
import { verText, versionArrow, fixLabel, whenText, filterRows, sortRows, updatesView, limitRows } from '../lib/format.js';
import { dlsiteUrl, extLink, openFolder, reportError, tsvInput, tableWrap, moreRows, keepFocus, failedState, searchInput, ROW_LIMIT } from '../ui/common.js';

const POLL_MS = 5000;

export function mountUpdates(root, ctx) {
  const s = {
    data: null,          // GET /api/updates の中身
    view: '',            // updatesView の出し分け
    filter: '',
    limit: ROW_LIMIT,    // 一覧に出す行の数（「残りも表示」で増やす）
    open: null,          // 詳しい欄を開いている作品の code
    edit: null,          // 版を直している作品の code
    stopPoll: null, lastReceived: null,
  };

  async function load() {
    try {
      s.data = await ctx.api('GET', '/api/updates');
      render();
      showMissing();
      // AS で調べている途中なら（別の画面から戻ってきたときも）、届くのを待ち続ける
      if (s.data.checking) startPolling(); else stopPolling();
    } catch (e) {
      if (ctx.alive) root.replaceChildren(failedState(e.message, load));
    }
  }

  // ---------- AS で調べる ----------

  const check = ctx.guard(async () => {
    if (isJobBusy()) { ctx.toast('ほかの処理が動いています。終わるのを待ってください。', 'warn'); return; }
    // 結果を待ってから開くと、ブラウザに「勝手に開いた窓」として止められるので、押した時点で窓を用意しておく
    const w = window.open('', '_blank');
    let result;
    try {
      result = await runJob('/api/updates/check', {}, { title: 'ゲームフォルダを調べています…' });
    } catch (e) {
      w?.close();
      reportError(ctx, e);
      await load();
      return;
    }
    if (w) { w.opener = null; w.location.href = result.url; } else { location.assign(result.url); }
    ctx.banner(`持っている ${result.ownedCount} 作品（フォルダ名に版があるもの ${result.withVersion} 作品）を AS Patch Finder に渡しました。\n開いた AS のページで「開始」を押してください。検索が進むと、結果がここに届きます。`,
      'info', { key: 'waiting' });
    await load();
  });

  // 調べている途中は結果が届くのを待つ。サーバーが「調べ終わった」と言うまで続ける（サーバーは 24 時間で途中扱いをやめる）。
  // 応答を待ってから次を待つので、遅くても重ならない。ページを閉じると止まる
  function startPolling() {
    if (s.stopPoll) return;
    s.lastReceived = s.data?.receivedAt ?? null;
    s.stopPoll = ctx.every(POLL_MS, async () => {
      if (s.edit) return;                      // 版を入れている途中は描き直さない
      const d = await ctx.api('GET', '/api/updates');
      const changed = d.receivedAt && d.receivedAt !== s.lastReceived;
      if (changed) {
        s.lastReceived = d.receivedAt;
        s.data = d;
        refresh();
      }
      if (!d.checking) {
        stopPolling();
        s.data = d; refresh();
        if (d.done) {
          const n = (d.rows || []).filter(r => !r.fixed).length;
          ctx.banner(`調べ終わりました（${whenText(d.doneAt)}）。新しい版がある作品は ${n} です。`, 'info', { key: 'waiting' });
        } else ctx.clearBanner('waiting');
      } else if (changed) {
        ctx.banner(`AS から結果が届きました（${whenText(d.receivedAt)}）。検索が続いている間は、届くたびに新しくなります。`, 'info', { key: 'waiting' });
      }
    });
  }
  function stopPolling() { s.stopPoll?.(); s.stopPoll = null; }

  // ---------- TSV を読み込む（AS から直接届かなかったとき） ----------

  const fileInput = tsvInput(async (name, text) => {
    try {
      const r = await ctx.api('POST', '/api/updates/import', { text });
      ctx.toast(`${name} を読み込みました（${r.count} 作品）。`, 'ok');
      await load();
    } catch (e) { reportError(ctx, e); }
  });

  // ---------- 版を直す・戻す ----------

  async function rename(code, version) {
    const r = await ctx.api('POST', '/api/updates/rename', { code, version });
    s.edit = null;
    ctx.toast(`名前を変えました：${r.newName}`, 'ok');
    await load();
  }

  const undo = ctx.guard(async row => {
    try {
      const r = await ctx.api('POST', '/api/updates/undo', { log: row.undoLog });
      if (r.done) ctx.toast('名前を元に戻しました。', 'ok');
      else ctx.toast(`戻せませんでした：${r.skipped.map(x => x.reason).join('、') || '理由が分かりません'}`, 'error');
      await load();
    } catch (e) { reportError(ctx, e); }
  });

  // ---------- 描く ----------

  function head() {
    return el('div', { class: 'page-head' }, headTitle, headMeta, el('span', { class: 'grow' }),
      s.view === 'list' ? search : null,
      el('button', { type: 'button', class: 'btn primary', 'data-focus': 'check', onclick: check }, 'AS で更新を調べる'));
  }

  // 見出しの文字だけを今のデータに合わせる（絞り込みの欄は作り直さない：入力中に描き直しても続けて打てるように）
  const headTitle = el('h1');
  const headMeta = el('span', { class: 'meta' });
  const search = searchInput(ctx, v => { s.filter = v; s.limit = ROW_LIMIT; renderTable(); });
  function updateHead() {
    const d = s.data;
    const todo = (d.rows || []).filter(r => !r.fixed).length;
    headTitle.textContent = s.view === 'list' || s.view === 'none' ? `新しい版がある作品 ${todo}` : '更新';
    headMeta.textContent = [
      d.receivedAt ? `AS で調べた ${whenText(d.receivedAt)}` : null,
      d.ownedCount ? `持っている作品 ${d.ownedCount}` : null,
    ].filter(Boolean).join('　・　');
  }

  function emptyState() {
    return el('div', { class: 'empty' },
      el('p', {}, '「AS で更新を調べる」を押すと、ゲームフォルダから持っている作品を集めて AS Patch Finder に渡し、AS で新しい版を探します。結果は自動でここに届きます。'),
      el('button', { type: 'button', class: 'btn primary', onclick: check }, 'AS で更新を調べる'),
      el('p', { class: 'faint', style: 'margin:16px 0 0' },
        'AS Patch Finder で保存した結果のファイルがあれば ',
        el('button', { type: 'button', class: 'btn link', onclick: () => fileInput.click() }, 'TSV を読み込む'),
        ' こともできます。'));
  }

  let tableBox = null;

  // 結果はあるが、持っている作品をまだ集めていない（TSV を先に読み込んだなど）
  function needOwnedState() {
    return el('div', { class: 'empty' },
      el('p', {}, 'AS の結果はありますが、手元の持っている作品をまだ集めていません。「AS で更新を調べる」を押すと、ゲームフォルダを調べて新しい版がある作品を出します。'),
      el('button', { type: 'button', class: 'btn primary', onclick: check }, 'AS で更新を調べる'));
  }

  // 見つからないゲームフォルダの帯（画面を開いたとき・調べ直したときだけ。届くたびには出し直さない）
  function showMissing() {
    const d = s.data;
    if (d.missingDirs?.length) {
      ctx.banner(`見つからないゲームフォルダ ${d.missingDirs.length} か所を飛ばしました。ドライブがつながっているか確かめてください。\n${d.missingDirs.join('\n')}`, 'warn', { key: 'missing' });
    } else ctx.clearBanner('missing');
  }

  function render() {
    s.view = updatesView(s.data);
    updateHead();
    tableBox = el('div');
    const parts = [head()];
    if (s.view === 'start') parts.push(emptyState());
    else if (s.view === 'needOwned') parts.push(needOwnedState());
    else parts.push(tableBox, el('p', { class: 'faint', style: 'margin-top:12px;font-size:13px' },
      'AS から結果が届かないときは、AS Patch Finder で保存した結果を ',
      el('button', { type: 'button', class: 'btn link', onclick: () => fileInput.click() }, 'TSV で読み込めます'), '。'));
    keepFocus(() => {
      root.replaceChildren(...parts, fileInput);
      if (s.view === 'list' || s.view === 'none') renderTable();
    });
  }

  // 届いた結果で描き直す。出し分けが変わらなければ、見出しの文字と一覧だけ
  function refresh() {
    if (updatesView(s.data) !== s.view) { render(); return; }
    updateHead();
    renderTable();
  }

  function renderTable() {
    if (!tableBox) return;
    const all = s.data.rows || [];
    if (!all.length) {
      tableBox.replaceChildren(el('div', { class: 'empty' }, el('p', { style: 'margin:0' }, '手元より新しい版がある作品はありません。')));
      return;
    }
    const rows = sortRows(filterRows(all, s.filter));
    if (!rows.length) {
      tableBox.replaceChildren(el('div', { class: 'empty' }, el('p', { style: 'margin:0' }, `「${s.filter}」に当てはまる作品はありません。`)));
      return;
    }
    const { shown, rest } = limitRows(rows, s.limit);
    const body = el('tbody');
    for (const r of shown) body.append(...rowEls(r));
    keepFocus(() => tableBox.replaceChildren(tableWrap(el('table', { class: 'table updates' },
      el('thead', {}, el('tr', {}, el('th', {}, '作品'), el('th', {}, '手元 → AS の最新'), el('th', { class: 'actions' }, el('span', { class: 'sr-only' }, '操作')))),
      body)), moreRows(rest, () => { s.limit = Infinity; renderTable(); })));
  }

  function rowEls(r) {
    const isOpen = s.open === r.code;
    const isEdit = s.edit === r.code;
    const toggle = () => { s.open = isOpen ? null : r.code; if (s.edit && s.edit !== s.open) s.edit = null; renderTable(); };
    const title = el('button', { type: 'button', class: 'row-toggle', 'aria-expanded': String(isOpen), 'data-focus': `t:${r.code}`, onclick: toggle },
      el('span', { class: 'chev', 'aria-hidden': 'true' }, isOpen ? '▾' : '▸'),
      el('span', { class: 'title' }, r.title || r.name), el('span', { class: 'code faint' }, r.code));
    const actions = r.fixed
      ? [el('span', { class: 'tag done' }, '直した'),
         r.undoLog ? el('button', { type: 'button', class: 'btn small', 'data-focus': `u:${r.code}`, onclick: () => undo(r) }, '戻す') : null]
      : [extLink(r.url, 'スレッド'),
         el('button', { type: 'button', class: 'btn small primary', 'data-focus': `f:${r.code}`, onclick: () => { s.open = r.code; s.edit = r.code; renderTable(); } }, fixLabel(r.suggested))];
    const tr = el('tr', { class: [r.fixed ? 'fixed' : '', isOpen ? 'open' : ''].join(' ').trim() || null },
      el('td', {}, title),
      el('td', { class: 'num ver' }, versionArrow(r.folderVer || r.localVer, r.latest)),
      el('td', { class: 'actions' }, ...actions));
    if (!isOpen) return [tr];
    return [tr, el('tr', { class: 'detail' }, el('td', { colspan: '3' }, isEdit ? editor(r) : detail(r)))];
  }

  function detail(r) {
    return el('div', { class: 'detail-grid' },
      el('div', {},
        el('div', { class: 'label' }, '場所'),
        el('div', { class: 'path' }, r.path),
        el('div', { class: 'buttons' },
          el('button', { type: 'button', class: 'btn small', onclick: () => openFolder(ctx, r.path) }, r.isArchive ? 'ファイルの場所を開く' : 'フォルダを開く'),
          extLink(dlsiteUrl(r.code), 'DLsite'),
          extLink(r.url, 'スレッド'))),
      el('div', {},
        el('div', { class: 'label' }, '版'),
        el('div', { class: 'num' }, `フォルダ名 ${verText(r.folderVer) || 'なし'}　・　AS の最新 ${r.latest || '不明'}`),
        r.fixed ? el('p', { class: 'faint', style: 'margin:4px 0 0' }, 'フォルダ名の版は AS の最新と同じです。') : null,
        el('div', { class: 'label', style: 'margin-top:12px' }, '新しい版を別のフォルダに落としたとき'),
        el('div', { class: 'buttons', style: 'margin-top:4px' },
          el('a', { class: 'btn small', href: `#/dedupe?code=${encodeURIComponent(r.code)}` }, '古いほうを片付ける…'),
          el('a', { class: 'btn small', href: '#/rename' }, '新しいほうの名前をそろえる…'))));
  }

  function editor(r) {
    const input = el('input', { class: 'input num', type: 'text', value: r.suggested || '', 'aria-label': '新しい版', placeholder: 'v1.10 / 2023-11-13 など', style: 'width:180px' });
    const preview = el('div', { class: 'preview', 'aria-live': 'polite' });
    const ok = el('button', { type: 'button', class: 'btn primary small' }, '名前を変える');
    const close = () => { s.edit = null; renderTable(); };
    const cancel = el('button', { type: 'button', class: 'btn small', onclick: close }, 'やめる');
    // shown：下見して名前を確かめた版。打ち込んだらすぐ消し、下見が済むまで「名前を変える」を押せなくする
    //（打ち込んでから下見の 300ms の間に Enter を押すと、前の下見のまま、まだ確かめていない版で名前を変えていた）
    let cancelTimer = null, seq = 0, shown = null;
    const invalidate = () => { seq++; shown = null; ok.disabled = true; };
    const showPreview = async () => {
      invalidate();
      const my = seq;
      if (!input.value.trim()) { preview.replaceChildren(el('span', { class: 'faint' }, '新しい版を入れてください。')); return; }
      try {
        const p = await ctx.api('POST', '/api/updates/preview', { code: r.code, version: input.value });
        if (my !== seq) return;
        shown = input.value; ok.disabled = false;
        preview.replaceChildren(el('div', { class: 'faint' }, p.oldName), el('div', {}, '↓ ', el('strong', {}, p.newName)));
      } catch (e) {
        if (my !== seq) return;
        preview.replaceChildren(el('span', { class: 'error-text' }, e.message));
      }
    };
    input.addEventListener('input', () => { invalidate(); cancelTimer?.(); cancelTimer = ctx.after(300, showPreview); });
    input.addEventListener('keydown', e => {
      if (e.key === 'Enter' && shown !== null && shown === input.value) ok.click();
      if (e.key === 'Escape') cancel.click();
    });
    ok.addEventListener('click', async () => {
      // 下見した版と今の欄が違えば、名前は変えずに下見し直す
      if (shown === null || shown !== input.value) { showPreview(); return; }
      const version = shown;
      ok.disabled = true;
      try { await rename(r.code, version); }
      catch (e) { preview.replaceChildren(el('span', { class: 'error-text' }, e.message)); ok.disabled = false; }
    });
    queueMicrotask(() => { input.focus(); input.select(); showPreview(); });
    return el('div', { class: 'editor' },
      el('label', { class: 'field' }, el('span', { class: 'label' }, 'フォルダ名の版を書き換える'), input),
      preview,
      el('div', { class: 'buttons' }, ok, cancel),
      el('p', { class: 'faint', style: 'margin:0;font-size:13px' }, '名前を変えたあとも、この画面の「戻す」で元に戻せます。ゲームを起動中だと変えられません。'));
  }

  load();
}
