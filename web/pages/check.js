// 「照らし合わせ」の画面：気になるリストとゲームフォルダを照らし合わせ、持っている作品のブックマークを消す
import { el, api, runJob, toast, banner, clearBanner, isJobBusy } from '../app.js';
import { statusLabel, scoreWord, checkSummary, sortCheckRows, filterRows, whenText } from '../lib/format.js';
import { runBookmarkWrite, makeAsk } from '../ui/bookmark-ops.js';

const dlsiteUrl = code => `https://www.dlsite.com/maniax/work/=/product_id/${encodeURIComponent(code)}.html`;

export function mountCheck(root) {
  const s = {
    data: null,              // GET /api/check の中身
    filter: '', only: null,  // 作品名の絞り込み・判定の絞り込み（null なら全部）
    open: null,              // 詳しい欄を開いている作品
    del: new Set(),          // 消すチェックの付いた作品
    busy: false,             // 消している途中
    alive: true,
  };

  // 照らし合わせの結果を受け取る。keepFrom（前の結果）があれば、判定が変わらなかった作品のチェックを残す
  function setData(d, keepFrom = null) {
    const prev = keepFrom ? new Map(keepFrom.rows.map(r => [r.code, r.status])) : null;
    const prevDel = new Set(s.del);
    s.data = d;
    s.del = new Set(d.rows.filter(r => r.status !== 'notowned' &&
      (prev ? (prev.get(r.code) === r.status ? prevDel.has(r.code) : r.defaultDelete) : r.defaultDelete)).map(r => r.code));
  }

  async function load() {
    try { setData(await api('GET', '/api/check')); render(); }
    catch (e) { root.replaceChildren(el('div', { class: 'empty' }, el('p', {}, e.message))); }
  }

  async function run(reuse = false, keep = false) {
    if (isJobBusy()) { toast('ほかの処理が動いています。終わるのを待ってください。', 'warn'); return false; }
    const before = s.data;
    try {
      const r = await runJob('/api/check/run', { reuse }, { title: reuse ? '照らし合わせ直しています…' : '気になるリストを読んでいます…' });
      setData(await api('GET', '/api/check'), keep ? before : null);
      if (r.missingDirs?.length) {
        banner(`見つからないゲームフォルダ ${r.missingDirs.length} か所を飛ばしました。ドライブがつながっているか確かめてください（この中の作品は「持っていない」になっています）。\n${r.missingDirs.join('\n')}`, 'warn', { key: 'check-missing' });
      } else clearBanner('check-missing');
      render();
      return true;
    } catch (e) {
      if (e.status !== 'cancelled') toast(e.message, 'error');
      return false;
    }
  }

  async function link(code, same) {
    try {
      const before = s.data;
      setData(await api('POST', '/api/check/link', { code, same }), before);
      toast(same ? 'この候補で合っていると覚えました。' : '別の作品だと覚えました。', 'ok');
      render();
    } catch (e) { toast(e.message, 'error'); }
  }

  async function openFolder(path) {
    try { await api('POST', '/api/open-folder', { path }); } catch (e) { toast(e.message, 'error'); }
  }

  // ---------- 持っていない作品を AS で検索 ----------
  // 「RJ番号<TAB>作品名」をクリップボードへ（AS Patch Finder の「RJ番号を貼り付け…」で作品名でも探せる）。AS は新しいタブで
  async function searchNotOwned() {
    const rows = s.data.rows.filter(r => r.status === 'notowned');
    if (!rows.length) { toast('「持っていない」作品がありません。', 'warn'); return; }
    // 先にコピーする（新しいタブを開くとこのページがフォーカスを失い、クリップボードに書けなくなるため）
    let copied = true;
    try {
      await navigator.clipboard.writeText(rows.map(r => (r.title && r.title !== '(タイトル不明)') ? `${r.code}\t${r.title.replace(/[\t\r\n]+/g, ' ')}` : r.code).join('\r\n'));
    } catch { copied = false; }
    const w = window.open(`https://www.anime-sharing.com/search/#apf-auto=${rows.map(r => r.code).join(',')}`, '_blank');
    if (w) w.opener = null;
    banner(`「持っていない」${rows.length} 作品を AS で順番に検索します。開いた AS のページの上に出る「自動検索」の「開始」を押してください。` +
      (copied ? '\nRJ番号で見つからない作品を作品名でも探すときは、開始の前に「RJ番号を貼り付け…」を押して Ctrl+V で貼り付け、「このリストにする」を押してください（作品名をクリップボードにコピーしてあります）。' : '\n（作品名をクリップボードにコピーできませんでした。RJ番号だけで検索します）') +
      (w ? '' : '\n新しいタブが開かなかったときは、ブラウザのポップアップの設定を確かめてください。'),
      'info', { key: 'as-search' });
  }

  // ---------- 描く ----------

  const search = el('input', { class: 'input search', type: 'search', placeholder: '作品名・RJ 番号で絞り込む', 'aria-label': '作品名・RJ 番号で絞り込む' });
  search.addEventListener('input', () => { s.filter = search.value; renderTable(); });
  let tableBox = null, barBox = null;
  // 書き換えの確認・「済んだ／やめる」を出す欄。描き直しても同じものを使う（作り直すと、待っている欄が画面から外れて押せなくなる）
  const opBox = el('div');

  function head() {
    const d = s.data;
    const meta = d.ran ? `${whenText(d.ranAt)}　・　気になるリスト ${d.wishCount} 作品　・　手元 ${d.candCount} 件` : '';
    return el('div', { class: 'page-head' },
      el('h1', {}, '照らし合わせ'),
      meta ? el('span', { class: 'meta' }, meta) : null,
      el('span', { class: 'grow' }),
      d.ran ? search : null,
      el('button', { type: 'button', class: 'btn primary', onclick: () => run(false) }, d.ran ? '照らし合わせ直す' : '照らし合わせる'));
  }

  function settingsLine() {
    const d = s.data;
    return el('p', { class: 'settings-line' },
      `ブックマークのフォルダ：${d.bookmarkFolder || 'ブックマーク全体'}　・　ゲームフォルダ ${d.gameDirCount} か所　・　判定の厳しさ ${Number(d.threshold).toFixed(2)}　`,
      el('a', { href: '#/settings' }, '設定で変える'));
  }

  function chips() {
    const n = checkSummary(s.data.rows);
    const chip = key => el('button', {
      type: 'button', class: `chip ${key}`, 'aria-pressed': String(s.only === key),
      onclick: () => { s.only = s.only === key ? null : key; render(); },
    }, `${statusLabel(key)} ${n[key]}`);
    return el('div', { class: 'chips' }, chip('owned'), chip('maybe'), chip('notowned'),
      el('span', { class: 'grow' }),
      el('button', { type: 'button', class: 'btn', onclick: searchNotOwned, disabled: !n.notowned }, '持っていない作品を AS で検索'),
      el('button', { type: 'button', class: 'btn', onclick: asMoveForm }, 'AS で見つかった作品をまとめる…'));
  }

  function render() {
    if (!s.alive) return;
    const d = s.data;
    if (!d.ran) {
      root.replaceChildren(head(), settingsLine(), el('div', { class: 'empty' },
        el('p', {}, '気になるリスト（ブラウザのブックマークなど）の作品を、ゲームフォルダの中と照らし合わせて、持っているかどうかを判定します。'),
        el('button', { type: 'button', class: 'btn primary', onclick: () => run(false) }, '照らし合わせる')));
      return;
    }
    tableBox = el('div'); barBox = el('div', { class: 'delete-bar-box' });
    root.replaceChildren(head(), settingsLine(), chips(), opBox, tableBox, barBox, asFile);
    renderTable();
    renderBar();
  }

  function visibleRows() {
    const rows = s.only ? s.data.rows.filter(r => r.status === s.only) : s.data.rows;
    return sortCheckRows(filterRows(rows, s.filter));
  }

  function renderTable() {
    if (!tableBox) return;
    const rows = visibleRows();
    if (!rows.length) {
      tableBox.replaceChildren(el('div', { class: 'empty' }, el('p', { style: 'margin:0' }, '当てはまる作品はありません。')));
      return;
    }
    const hasAS = s.data.rows.some(r => r.as);
    const body = el('tbody');
    for (const r of rows) body.append(...rowEls(r, hasAS));
    tableBox.replaceChildren(el('table', { class: 'table check' },
      el('thead', {}, el('tr', {},
        el('th', {}, '判定'), el('th', {}, '作品'), el('th', {}, '手元の候補'), el('th', {}, '似かた'),
        hasAS ? el('th', {}, 'AS') : null, el('th', { class: 'del' }, '消す'))),
      body));
  }

  function rowEls(r, hasAS) {
    const isOpen = s.open === r.code;
    const cand = r.match || r.near;
    const candEl = r.match ? el('span', {}, r.match)
      : r.near ? el('span', { class: 'faint' }, el('span', { class: 'near-label' }, 'いちばん近い '), r.near) : el('span', { class: 'faint' }, '—');
    const box = r.status === 'notowned' ? el('span', { class: 'faint', 'aria-hidden': 'true' }, '')
      : el('input', { type: 'checkbox', 'aria-label': `${r.title} をブックマークから消す`, checked: s.del.has(r.code) || null, disabled: s.busy || null,
          onchange: e => { e.target.checked ? s.del.add(r.code) : s.del.delete(r.code); renderBar(); } });
    const toggle = el('button', { type: 'button', class: 'row-toggle', 'aria-expanded': String(isOpen), onclick: () => { s.open = isOpen ? null : r.code; renderTable(); } },
      el('span', { class: 'chev', 'aria-hidden': 'true' }, isOpen ? '▾' : '▸'),
      el('span', { class: 'title' }, r.title), el('span', { class: 'code faint' }, r.code));
    const tr = el('tr', { class: isOpen ? 'open' : null },
      el('td', {}, el('span', { class: `tag status ${r.status}` }, statusLabel(r.status) + (r.confirmed ? '（確かめた）' : ''))),
      el('td', {}, toggle),
      el('td', { class: 'cand' }, candEl),
      el('td', { class: 'score', title: cand ? `${r.score}（${r.how || ''}）` : null }, cand ? scoreWord(r.score, s.data.threshold) : ''),
      hasAS ? el('td', { class: 'as' }, r.as ? (r.as.found ? `見つかった${r.as.version ? ` ${r.as.version}` : ''}` : r.as.kind) : '') : null,
      el('td', { class: 'del' }, box));
    if (!isOpen) return [tr];
    const path = r.matchPath || r.nearPath;
    return [tr, el('tr', { class: 'detail' }, el('td', { colspan: hasAS ? '6' : '5' },
      el('div', { class: 'detail-grid' },
        el('div', {},
          el('div', { class: 'label' }, r.matchPath ? '手元の候補の場所' : r.nearPath ? 'いちばん近い候補の場所' : '手元の候補'),
          el('div', { class: 'path' }, path || '似た名前のものが見つかりませんでした。'),
          el('div', { class: 'buttons' },
            path ? el('button', { type: 'button', class: 'btn small', onclick: () => openFolder(path) }, 'フォルダを開く') : null,
            el('a', { class: 'btn small', href: r.url || dlsiteUrl(r.code), target: '_blank', rel: 'noopener noreferrer' }, 'DLsite'),
            r.as?.url ? el('a', { class: 'btn small', href: r.as.url, target: '_blank', rel: 'noopener noreferrer' }, 'AS のスレッド') : null)),
        path ? el('div', {},
          el('div', { class: 'label' }, 'この候補は'),
          el('div', { class: 'buttons', style: 'margin-top:0' },
            el('button', { type: 'button', class: 'btn small', onclick: () => link(r.code, true) }, 'この作品で合っている'),
            el('button', { type: 'button', class: 'btn small', onclick: () => link(r.code, false) }, '別の作品')),
          el('p', { class: 'faint', style: 'margin:6px 0 0;font-size:13px' }, `似かた ${r.score}（${r.how || '—'}）。覚えた対応は、次から照らし合わせに使います。`)) : null)))];
  }

  // ---------- 消す ----------

  function renderBar() {
    if (!barBox) return;
    const n = s.del.size;
    if (!n || !s.data.ran) { barBox.replaceChildren(); return; }
    const visible = new Set(visibleRows().map(r => r.code));
    const hidden = [...s.del].filter(c => !visible.has(c)).length;
    barBox.replaceChildren(el('div', { class: 'delete-bar' },
      el('span', {}, `チェックした ${n} 作品` + (hidden ? `（表示していない ${hidden} 作品を含む）` : '')),
      el('span', { class: 'grow' }),
      s.data.canDelete
        ? el('button', { type: 'button', class: 'btn primary', disabled: s.busy || null, onclick: confirmDelete }, 'ブックマークから消す…')
        : el('span', { class: 'faint' }, s.data.deleteNote)));
  }

  function confirmDelete() {
    const codes = [...s.del];
    const rows = s.data.rows.filter(r => s.del.has(r.code));
    const maybe = rows.filter(r => r.status === 'maybe').length;
    const visible = new Set(visibleRows().map(r => r.code));
    const hidden = codes.filter(c => !visible.has(c)).length;
    opBox.replaceChildren(el('div', { class: 'panel-confirm', role: 'group', 'aria-label': '消す前の確認' },
      el('h2', {}, `${codes.length} 作品のブックマークを消します`),
      el('ul', {},
        el('li', {}, `対象：${s.data.bookmarkFolder ? `フォルダ「${s.data.bookmarkFolder}」の中だけ` : 'ブックマーク全体'}`),
        maybe ? el('li', {}, `うち「たぶん持っている」が ${maybe} 作品。この手元の候補で合っていると覚えます。`) : null,
        hidden ? el('li', {}, `うち、表示の絞り込みで今は表に出ていないものが ${hidden} 作品`) : null,
        el('li', {}, '消す前にバックアップを取ります（「バックアップから戻す」で戻せます）。')),
      el('div', { class: 'buttons' },
        el('button', { type: 'button', class: 'btn primary', onclick: e => { e.currentTarget.disabled = true; doDelete(codes); } }, '消す'),
        el('button', { type: 'button', class: 'btn', onclick: () => opBox.replaceChildren() }, 'やめる'))));
    opBox.scrollIntoView({ block: 'nearest' });
  }

  async function doDelete(codes) {
    if (s.busy) return;            // 二度押しで 2 回消さない
    s.busy = true; renderBar(); renderTable();
    const { report, anyChange } = await runBookmarkWrite(() => api('POST', '/api/check/delete', { codes }), opBox, '消しました');
    s.busy = false;
    if (report.length) banner(report.join('\n'), anyChange ? 'info' : 'warn', { key: 'delete-report' });
    // ブックマークだけ読み直す（ゲームフォルダは変わっていないので、前回の候補を使う）
    if (!(await run(true, true))) render();
  }

  // ---------- AS で見つかった作品をフォルダにまとめる ----------
  // 「持っていない作品を AS で検索」の結果（AS Patch Finder で保存した TSV）を読み込み、見つかった作品をサブフォルダへ移す

  const asFile = el('input', { type: 'file', accept: '.tsv,text/tab-separated-values,text/plain', hidden: true });
  asFile.addEventListener('change', async () => {
    const f = asFile.files?.[0];
    asFile.value = '';
    if (!f) return;
    try {
      const r = await api('POST', '/api/check/as-import', { text: await f.text() });
      toast(`${f.name} を読み込みました（${r.count} 作品）。`, 'ok');
      setData(await api('GET', '/api/check'), s.data);
      render();
    } catch (e) { toast(e.message, 'error'); }
  });

  function asMoveForm() {
    const input = el('input', { class: 'input', type: 'text', value: 'ASで見つかった', 'aria-label': 'まとめる先のフォルダ名', style: 'width:220px' });
    const go = async () => {
      try {
        const p = await api('POST', '/api/as-move/preview', { name: input.value });
        const ask = makeAsk(opBox);
        const ok = await ask(`「${p.folder} / ${p.name}」に ${p.moved} 作品のブックマークを移します`, [
          p.created ? 'フォルダはまだないので作ります。' : '',
          p.skippedMark ? `「見送り」の印を付けた ${p.skippedMark} 作品は移しません。` : '',
          '移す前にバックアップを取ります。',
        ].filter(Boolean), [['移す', true, true], ['やめる', false]]);
        if (!ok) { opBox.replaceChildren(); return; }
        const { report, anyChange } = await runBookmarkWrite(() => api('POST', '/api/as-move/apply', { planId: p.planId }), opBox, '移しました');
        if (report.length) banner(report.join('\n'), anyChange ? 'info' : 'warn', { key: 'move-report' });
      } catch (e) { toast(e.message, 'error'); }
    };
    input.addEventListener('keydown', e => { if (e.key === 'Enter') go(); });
    opBox.replaceChildren(el('div', { class: 'panel-confirm' },
      el('h2', {}, 'AS で見つかった作品をフォルダにまとめる'),
      el('p', {}, 'AS で見つかった「持っていない」「たぶん」の作品のブックマークを、ブックマークのフォルダの中のサブフォルダに移します（気になるリストからは外れません）。AS の欄が空なら、先に AS Patch Finder で保存した結果を読み込んでください。'),
      el('div', { class: 'buttons' },
        el('label', { class: 'field' }, el('span', { class: 'label' }, 'まとめる先のフォルダ名'), input),
        el('button', { type: 'button', class: 'btn primary', style: 'align-self:flex-end', onclick: go }, '下見して移す…'),
        el('button', { type: 'button', class: 'btn', style: 'align-self:flex-end', onclick: () => asFile.click() }, 'AS の結果（TSV）を読み込む…'),
        el('button', { type: 'button', class: 'btn ghost', style: 'align-self:flex-end', onclick: () => opBox.replaceChildren() }, '閉じる'))));
    input.focus();
  }

  load();
  return () => { s.alive = false; clearBanner('check-missing'); clearBanner('as-search'); };
}
