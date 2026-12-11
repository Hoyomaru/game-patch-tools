// 「ライブラリ」の画面：持っている作品の一覧（探す・絞り込む・並べ替える・表とカード）と、起動・表紙・印とメモ
import { el, runJob, isJobBusy, refreshNav } from '../app.js';
import { verText, whenText, sizeText, saveText, limitRows } from '../lib/format.js';
import { asState, filterLibrary, libraryCounts, sortLibrary, coverInitial, markLabel, countText, playText, mergePlay, anyPlaying, LIBRARY_SHOWS, LIBRARY_SORTS } from '../lib/library.js';
import { dlsiteUrl, extLink, openFolder, reportError, tableWrap, moreRows, keepFocus, failedState, searchInput, ROW_LIMIT } from '../ui/common.js';

// 遊んでいる作品があるとき、遊んだ時間を読み直す間
const PLAY_REFRESH_MS = 30000;

// 表とカードのどちらで並べるかを覚える（覚えられなくても動く）
const VIEW_KEY = 'owned-library-view';
const readView = () => { try { return localStorage.getItem(VIEW_KEY) === 'cards' ? 'cards' : 'table'; } catch { return 'table'; } };
const saveView = v => { try { localStorage.setItem(VIEW_KEY, v); } catch { /* 覚えられなくても動く */ } };

export function mountLibrary(root, ctx) {
  const s = {
    data: null,                 // GET /api/library の中身
    text: '', show: 'all', mark: '', sort: 'title',
    view: readView(),
    limit: ROW_LIMIT,
    edit: null,                 // 印・メモを直している作品の key
    choose: null,               // 起動する exe を選んでいる作品 { key, list }
  };
  let listBox = null, countBox = null, showSelect = null;
  let stopPlayWatch = null;     // 遊んだ時間の読み直しを止める

  async function load() {
    try {
      s.data = await ctx.api('GET', '/api/library');
      render();
      watchPlay();
    } catch (e) { if (ctx.alive) root.replaceChildren(failedState(e.message, load)); }
  }

  // 遊んでいる作品がある間、遊んだ時間だけを読み直す（印・メモの欄や exe の選択を開いているときは次に回す）
  function watchPlay() {
    if (stopPlayWatch || !s.data || !anyPlaying(s.data.items)) return;
    stopPlayWatch = ctx.every(PLAY_REFRESH_MS, async () => {
      if (s.edit || s.choose) return;
      const d = await ctx.api('GET', '/api/library');
      const still = mergePlay(s.data.items, d.items);
      refreshCounts();
      keepFocus(refreshList);
      if (!still) { stopPlayWatch?.(); stopPlayWatch = null; }
    });
  }

  const busy = () => { if (isJobBusy()) { ctx.toast('ほかの処理が動いています。終わるのを待ってください。', 'warn'); return true; } return false; };

  const collect = ctx.guard(async () => {
    if (busy()) return;
    try {
      const r = await runJob('/api/library/collect', {}, { title: '作品を集めています…' });
      ctx.toast(`${r.count} 作品を集めました。`, 'ok');
      await load();
    } catch (e) { reportError(ctx, e); }
  });

  const getCovers = ctx.guard(async () => {
    if (busy()) return;
    try {
      const r = await runJob('/api/library/covers', {}, { title: 'お店から表紙を取っています…' });
      const parts = [`表紙を ${r.got} 件取りました。`];
      if (r.missing) parts.push(`お店に表紙のない作品 ${r.missing} 件は、次から飛ばします。`);
      if (r.failed) parts.push(`${r.failed} 件は取れませんでした（${r.error}）。もう一度押すと取り直します。`);
      ctx.toast(parts.join('\n'), r.failed ? 'warn' : 'ok');
      await load();
    } catch (e) { reportError(ctx, e); }
  });

  // ---------- 起動 ----------

  const launch = ctx.guard(async (it, exe = '') => {
    try {
      const r = await ctx.api('POST', '/api/library/launch', { path: it.path, exe });
      if (r.launched) {
        if (exe) it.exe = r.exe;
        it.playing = true;
        s.choose = null;
        ctx.toast(`「${it.title}」を起動しました（${r.exe}）。終わるまでの時間を数えます。`, 'ok');
        refreshNav();
        refreshCounts();
        keepFocus(refreshList);
        focusKey(`launch-${it.key}`);
        watchPlay();
      } else {
        s.choose = { key: it.key, list: r.choose };
        s.edit = null;
        refreshList();
        focusKey(`choose-${it.key}-0`);
      }
    } catch (e) { reportError(ctx, e); }
  });

  function chooser(it) {
    const close = () => { s.choose = null; refreshList(); focusKey(`launch-${it.key}`); };
    return el('div', { class: 'chooser lib-chooser', role: 'group', 'aria-label': `「${it.title}」で起動する exe`,
      onkeydown: e => { if (e.key === 'Escape') { e.preventDefault(); close(); } } },
      el('div', { class: 'label' }, '起動する exe を選んでください（次からはこれを起動します）'),
      s.choose.list.map((x, i) => el('button', { type: 'button', class: 'btn small', 'data-focus': `choose-${it.key}-${i}`, onclick: () => launch(it, x) }, x)),
      el('button', { type: 'button', class: 'btn ghost small', onclick: close }, 'やめる'));
  }

  // ---------- 印とメモ ----------

  const saveNote = ctx.guard(async (it, mark, memo) => {
    try {
      await ctx.api('PUT', '/api/library/note', { key: it.key, mark, memo });
      it.mark = mark;
      it.memo = memo.replace(/[\r\n]+/g, ' ').trim();
      s.edit = null;
      refreshCounts();
      refreshList();
      focusKey(`note-${it.key}`);
    } catch (e) { reportError(ctx, e); }
  });

  function noteEditor(it) {
    const marks = s.data.marks || [];
    const markSel = el('select', { class: 'input', 'aria-label': '印', 'data-focus': `edit-mark-${it.key}` },
      el('option', { value: '' }, '印なし'),
      marks.map(m => el('option', { value: m.value, selected: m.value === it.mark }, m.label)));
    const memo = el('input', { class: 'input lib-memo-input', type: 'text', maxlength: '500', value: it.memo, 'aria-label': 'メモ（500 字まで）', placeholder: 'メモ（例：2 章の途中・翻訳パッチ待ち）' });
    const save = () => saveNote(it, markSel.value, memo.value);
    const close = () => { s.edit = null; refreshList(); focusKey(`note-${it.key}`); };
    memo.addEventListener('keydown', e => { if (e.key === 'Enter') { e.preventDefault(); save(); } });
    return el('div', { class: 'lib-editor', role: 'group', 'aria-label': `「${it.title}」の印とメモ`,
      onkeydown: e => { if (e.key === 'Escape') { e.preventDefault(); close(); } } },
      markSel, memo,
      el('button', { type: 'button', class: 'btn primary small', onclick: save }, '保存'),
      el('button', { type: 'button', class: 'btn ghost small', onclick: close }, 'やめる'));
  }

  const openEditor = it => { s.edit = s.edit === it.key ? null : it.key; s.choose = null; refreshList(); if (s.edit) focusKey(`edit-mark-${it.key}`); };

  // ---------- 部品 ----------

  function focusKey(key) {
    const e = root.querySelector(`[data-focus="${CSS.escape(key)}"]`);
    e?.focus({ preventScroll: false });
  }

  function cover(it, size) {
    const src = typeof it.cover === 'string' && it.cover.startsWith('/covers/') ? it.cover : null;
    return src
      ? el('img', { class: `lib-cover ${size}`, src, alt: '', loading: 'lazy', decoding: 'async' })
      : el('div', { class: `lib-cover ${size} none`, 'aria-hidden': 'true' }, coverInitial(it.title));
  }

  function badges(it) {
    const a = asState(it);
    const mark = markLabel(s.data.marks, it.mark);
    return [
      !it.exists ? el('span', { class: 'tag lib-missing' }, '見つかりません（集め直してください）') : null,
      it.playing ? el('span', { class: 'tag lib-playing' }, '遊んでいます') : null,
      it.isArchive ? el('span', { class: 'tag lib-plain' }, 'アーカイブ') : null,
      a.key ? el('span', { class: `tag lib-as ${a.key}` }, a.label) : null,
      a.patch ? el('span', { class: 'tag lib-patch' }, '翻訳あり') : null,
      mark ? el('span', { class: `tag lib-mark ${it.mark}` }, mark) : null,
    ].filter(Boolean);
  }

  // DLsite・AS・ほかの画面へのリンク
  function links(it) {
    const a = asState(it);
    return [
      it.code ? extLink(dlsiteUrl(it.code), 'DLsite', 'btn link') : null,
      it.as?.url ? extLink(it.as.url, 'AS', 'btn link') : null,
      a.key === 'new' ? el('a', { class: 'btn link', href: '#/updates' }, '更新の画面へ') : null,
      it.code ? el('a', { class: 'btn link', href: `#/dedupe?code=${encodeURIComponent(it.code)}` }, '重なりを見る') : null,
    ].filter(Boolean);
  }

  function actions(it) {
    return [
      !it.isArchive && it.exists
        ? el('button', { type: 'button', class: 'btn small', 'data-focus': `launch-${it.key}`, onclick: () => launch(it), 'aria-label': `「${it.title}」を起動` }, '起動')
        : null,
      it.exists ? el('button', { type: 'button', class: 'btn small', onclick: () => openFolder(ctx, it.path), 'aria-label': `「${it.title}」のフォルダを開く` }, 'フォルダ') : null,
      el('button', { type: 'button', class: 'btn small', 'data-focus': `note-${it.key}`, 'aria-expanded': String(s.edit === it.key), onclick: () => openEditor(it), 'aria-label': `「${it.title}」の印・メモ` }, '印・メモ'),
    ].filter(Boolean);
  }

  const subLine = it => [it.code, verText(it.version), it.title !== it.name ? it.name : ''].filter(Boolean).join(' ・ ');

  // ---------- 表 ----------

  function tableView(rows) {
    const body = [];
    for (const it of rows) {
      body.push(el('tr', { class: !it.exists ? 'muted-row' : null },
        el('td', { class: 'cover-cell' }, cover(it, 'thumb')),
        el('td', { class: 'work' },
          el('div', { class: 'lib-title' }, it.title),
          el('div', { class: 'lib-sub muted' }, subLine(it)),
          it.memo ? el('div', { class: 'lib-memo' }, it.memo) : null,
          el('div', { class: 'lib-links' }, links(it))),
        el('td', { class: 'lib-badges' }, badges(it)),
        el('td', { class: 'lib-facts' },
          el('div', { class: 'num' }, it.size >= 0 ? sizeText(it.size) : '—'),
          el('div', { class: it.saves ? null : 'faint' }, it.saves ? `セーブ ${saveText(it.saves)}` : 'セーブなし'),
          playText(it).split('・').map(t => el('div', { class: `lib-play${it.playCount || it.playing ? '' : ' faint'}` }, t))),
        el('td', { class: 'actions' }, el('div', { class: 'lib-actions' }, actions(it)))));
      if (s.edit === it.key) body.push(el('tr', { class: 'detail' }, el('td', { colspan: '5' }, noteEditor(it))));
      if (s.choose?.key === it.key) body.push(el('tr', { class: 'detail' }, el('td', { colspan: '5' }, chooser(it))));
    }
    return tableWrap(el('table', { class: 'table library' },
      el('thead', {}, el('tr', {},
        el('th', {}, el('span', { class: 'sr-only' }, '表紙')), el('th', {}, '作品'), el('th', {}, 'AS・印'),
        el('th', {}, '大きさ・セーブ・遊んだ時間'), el('th', {}, el('span', { class: 'sr-only' }, '操作')))),
      el('tbody', {}, body)));
  }

  // ---------- カード ----------

  function cardView(rows) {
    return el('ul', { class: 'lib-cards' }, rows.map(it => el('li', { class: `lib-card${!it.exists ? ' gone' : ''}` },
      cover(it, 'large'),
      el('div', { class: 'lib-card-body' },
        el('h3', { class: 'lib-title' }, it.title),
        el('div', { class: 'lib-sub muted' }, subLine(it)),
        el('div', { class: 'lib-badges' }, badges(it)),
        el('div', { class: 'lib-facts muted' },
          `${it.size >= 0 ? sizeText(it.size) : '大きさ —'}`, saveText(it.saves) ? ` ・ セーブ ${saveText(it.saves)}` : ''),
        el('div', { class: 'lib-facts lib-play muted' }, playText(it)),
        it.memo ? el('p', { class: 'lib-memo' }, it.memo) : null,
        el('div', { class: 'buttons' }, actions(it)),
        el('div', { class: 'lib-links' }, links(it)),
        s.edit === it.key ? noteEditor(it) : null,
        s.choose?.key === it.key ? chooser(it) : null))));
  }

  // ---------- 描く ----------

  function visible() {
    return sortLibrary(filterLibrary(s.data.items, { text: s.text, show: s.show, mark: s.mark }), s.sort);
  }

  function refreshList() {
    if (!listBox) return;
    const all = visible();
    countBox.textContent = countText(all.length, s.data.items.length);
    if (!all.length) {
      // 集めた作品が 0 件なのと、絞り込みで 0 件なのとで、することが違う
      const text = s.data.items.length
        ? '当てはまる作品はありません。言葉や絞り込みを変えてください。'
        : 'ゲームフォルダに作品が見つかりませんでした。設定のゲームフォルダが合っているか確かめて、「集め直す」を押してください。';
      listBox.replaceChildren(el('div', { class: 'empty' }, el('p', {}, text)));
      return;
    }
    const { shown, rest } = limitRows(all, s.limit);
    const more = moreRows(rest, () => { s.limit += ROW_LIMIT; keepFocus(refreshList); });
    listBox.replaceChildren(s.view === 'cards' ? cardView(shown) : tableView(shown), ...(more ? [more] : []));
  }

  // 絞り込みの選択肢の数（印やメモを変えたあと）
  function refreshCounts() {
    if (!showSelect) return;
    const n = libraryCounts(s.data.items);
    for (const o of showSelect.options) o.textContent = `${LIBRARY_SHOWS.find(([k]) => k === o.value)[1]}（${n[o.value]}）`;
  }

  const select = (label, options, value, onChange) => {
    const sel = el('select', { class: 'input', 'aria-label': label },
      options.map(([v, text]) => el('option', { value: v, selected: v === value }, text)));
    sel.addEventListener('change', () => { onChange(sel.value); s.limit = ROW_LIMIT; refreshList(); });
    return sel;
  };

  function render() {
    const d = s.data;
    const head = el('div', { class: 'page-head' },
      el('h1', {}, 'ライブラリ'),
      d.scannedAt ? el('span', { class: 'meta' }, `${d.items.length} 作品 ・ ${whenText(d.scannedAt)} に集めました`) : null,
      el('div', { class: 'grow' }),
      d.scannedAt ? el('button', { type: 'button', class: 'btn', onclick: getCovers }, '表紙を取る') : null,
      d.scannedAt ? el('button', { type: 'button', class: 'btn', onclick: collect }, '集め直す') : null);

    if (!d.scannedAt) {
      listBox = null;
      root.replaceChildren(head, el('div', { class: 'empty' },
        el('p', {}, 'まだ作品を集めていません。「作品を集める」で、設定のゲームフォルダから持っている作品を集めます（番号のない作品やアーカイブも入ります）。'),
        el('button', { type: 'button', class: 'btn primary', onclick: collect }, '作品を集める')));
      return;
    }

    const notes = [];
    if (d.missingDirs?.length) notes.push(el('p', { class: 'settings-line' }, `集めたときに見つからなかったゲームフォルダ：${d.missingDirs.join('、')}`));
    if (d.unreadableDirs?.length) {
      const bad = d.unreadableDirs;
      const shown = bad.slice(0, 10).join('、') + (bad.length > 10 ? `、ほか ${bad.length - 10} か所` : '');
      notes.push(el('p', { class: 'settings-line' }, `集めたときに開けなかったフォルダ（この中の作品は出ていません）：${shown}`));
    }
    if (!d.asReceivedAt) notes.push(el('p', { class: 'settings-line' }, 'AS の結果はまだありません（「更新」の画面で「AS で更新を調べる」を押すと、新しい版・翻訳の有無が出ます）。'));

    const n = libraryCounts(d.items);
    showSelect = select('絞り込み', LIBRARY_SHOWS.map(([k, label]) => [k, `${label}（${n[k]}）`]), s.show, v => { s.show = v; });
    const markOptions = [['', 'すべての印'], ['none', '印なし'], ...(d.marks || []).map(m => [m.value, m.label])];
    const viewButtons = ['table', 'cards'].map(v => el('button', {
      type: 'button', class: 'chip', 'aria-pressed': String(s.view === v),
      onclick: () => {
        s.view = v; saveView(v);
        for (const b of viewButtons) b.setAttribute('aria-pressed', String(b.dataset.view === v));
        keepFocus(refreshList);
      },
      'data-view': v,
    }, v === 'table' ? '表' : 'カード'));
    countBox = el('span', { class: 'muted lib-count', role: 'status' });
    const tools = el('div', { class: 'lib-tools' },
      searchInput(ctx, v => { s.text = v; s.limit = ROW_LIMIT; refreshList(); }, '作品名・RJ 番号・メモで探す', s.text),
      showSelect,
      select('印', markOptions, s.mark, v => { s.mark = v; }),
      select('並べ替え', LIBRARY_SORTS, s.sort, v => { s.sort = v; }),
      el('div', { class: 'lib-view', role: 'group', 'aria-label': '並べ方' }, viewButtons),
      countBox);

    listBox = el('div', { class: 'lib-list' });
    root.replaceChildren(head, ...notes, tools, listBox);
    refreshList();
  }

  load();
}
