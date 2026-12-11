// 「設定」の画面：気になるリスト・ブックマークのフォルダ・ゲームフォルダ・見る深さ・判定の厳しさ
// 変えたらすぐ保存する（owned-gui-settings.json）
import { el, noteSettings } from '../app.js';
import { serial } from '../lib/serial.js';
import { reportError, keepFocus, failedState } from '../ui/common.js';

export function mountSettings(root, ctx) {
  let s = null;          // GET /api/settings の中身
  let folders = null;    // ブックマークのフォルダの一覧（{ source, folders } か { source, error }。保存のたびに取り直さない）

  // 保存は 1 つずつ順に送る。patch に関数を渡すと、送る直前の最新の設定（cur）から中身を作る。
  // 一覧（気になるリスト・ゲームフォルダ）を足す・外すときは関数で渡す：手元の古い s から一覧を作ると、
  // 先の保存が終わる前の 2 つ目の保存（フォルダを選ぶ窓を続けて開いたときなど）で、先に足したものが消える。
  // 失敗したら描き直さない（打ち込んだパスなどを消さない）
  const inOrder = serial();
  function save(patch, okText = '保存しました') {
    return inOrder(async () => {
      try {
        s = await ctx.api('PUT', '/api/settings', typeof patch === 'function' ? patch(s) : patch);
        noteSettings(s);
        ctx.toast(okText, 'ok');
        render();
        return true;
      } catch (e) { reportError(ctx, e); return false; }
    });
  }

  const isBookmarks = p => /[\\/]Bookmarks$/i.test(p);

  // ---------- 一覧（パス＋外す） ----------

  function pathList(items, onRemove, emptyText) {
    if (!items.length) return el('p', { class: 'faint', style: 'margin:0 0 12px' }, emptyText);
    return el('ul', { class: 'path-list' }, ...items.map(p =>
      el('li', {}, el('span', { class: 'path' }, p),
        el('button', { type: 'button', class: 'btn small ghost', 'aria-label': `${p} を外す`, onclick: () => onRemove(p) }, '外す'))));
  }

  // ---------- 気になるリスト ----------

  const chooser = el('div', { class: 'chooser', hidden: true });

  async function showBrowserBookmarks() {
    try {
      const r = await ctx.api('GET', '/api/browser-bookmarks');
      const left = r.items.filter(i => !s.sources.some(p => p.toLowerCase() === i.path.toLowerCase()));
      chooser.replaceChildren(
        el('div', { class: 'label' }, left.length ? '足すブラウザを選んでください' : 'このPCのブラウザのブックマークは、もう全部入っています。'),
        ...left.map(i => el('button', { type: 'button', class: 'btn small', title: i.path, onclick: () => { chooser.hidden = true; save(cur => ({ sources: [...cur.sources, i.path] }), `${i.label} を足しました`); } }, i.label)),
        el('button', { type: 'button', class: 'btn small ghost', onclick: () => { chooser.hidden = true; } }, '閉じる'));
      chooser.hidden = false;
      chooser.querySelector('button')?.focus();
    } catch (e) { reportError(ctx, e); }
  }

  async function pick(kind, title) {
    try { return (await ctx.api('POST', kind === 'folder' ? '/api/pick-folder' : '/api/pick-file', { title })).path; }
    catch (e) { reportError(ctx, e); return null; }
  }

  function sourcesCard() {
    return el('section', { class: 'card' },
      el('h2', {}, '気になるリスト'),
      el('p', { class: 'help' }, 'DLsite の作品 URL を読む場所です。ブラウザのブックマーク（Bookmarks ファイル）か、Session Buddy などのエクスポートしたファイルを足せます。'),
      pathList(s.sources, p => save(cur => ({ sources: cur.sources.filter(x => x !== p) }), '外しました'), 'まだありません。'),
      el('div', { class: 'buttons' },
        el('button', { type: 'button', class: 'btn', 'data-focus': 'add-browser', onclick: showBrowserBookmarks }, 'ブラウザのブックマークを足す'),
        el('button', { type: 'button', class: 'btn', 'data-focus': 'add-source-file', onclick: async () => {
          const p = await pick('file', '気になるリストのファイルを選ぶ');
          if (p) save(cur => ({ sources: [...cur.sources, p] }), '足しました');
        } }, 'ファイルを足す…')),
      chooser);
  }

  // ---------- ブックマークのフォルダ ----------

  function folderCard() {
    const src = s.sources.find(isBookmarks);
    const card = el('section', { class: 'card' },
      el('h2', {}, 'ブックマークのフォルダ'),
      el('p', { class: 'help' }, '気になる作品を入れているフォルダです。選ぶと、そのフォルダの中だけを読み、消すのもその中だけになります。'));
    if (!src) { card.append(el('p', { class: 'faint', style: 'margin:0' }, '気になるリストにブラウザのブックマークを足すと選べます。')); return card; }
    const select = el('select', { class: 'input', 'aria-label': 'ブックマークのフォルダ', 'data-focus': 'bookmark-folder', style: 'min-width:280px' }, el('option', { value: '' }, 'ブックマーク全体'));
    if (s.bookmarkFolder) select.append(el('option', { value: s.bookmarkFolder, selected: true }, s.bookmarkFolder));
    select.addEventListener('change', () => save({ bookmarkFolder: select.value }));
    card.append(select);
    const fill = f => {
      if (f.error) { card.append(el('p', { class: 'error-text', style: 'margin:8px 0 0' }, f.error)); return; }
      for (const name of f.folders) if (name !== s.bookmarkFolder) select.append(el('option', { value: name }, name));
      if (s.bookmarkFolder && !f.folders.includes(s.bookmarkFolder)) {
        card.append(el('p', { class: 'error-text', style: 'margin:8px 0 0' }, `選んでいるフォルダ「${s.bookmarkFolder}」が、今のブックマークに見つかりません。`));
      }
    };
    if (folders?.source === src) fill(folders);
    else {
      ctx.api('GET', `/api/bookmark-folders?source=${encodeURIComponent(src)}`)
        .then(r => { folders = { source: src, folders: r.folders }; fill(folders); })
        .catch(e => { if (e.status !== 'aborted') fill({ error: e.message }); });
    }
    return card;
  }

  // ---------- ゲームフォルダ ----------

  function gameDirsCard() {
    const input = el('input', { class: 'input', type: 'text', placeholder: 'フォルダのパスを貼り付けて「足す」', 'aria-label': 'ゲームフォルダのパス', 'data-focus': 'game-dir-input', style: 'flex:1;min-width:200px' });
    const addTyped = () => {
      const v = input.value.trim().replace(/^"|"$/g, '');
      if (v) save(cur => ({ gameDirs: [...cur.gameDirs, v] }), '足しました');
    };
    input.addEventListener('keydown', e => { if (e.key === 'Enter') addTyped(); });
    return el('section', { class: 'card' },
      el('h2', {}, 'ゲームフォルダ'),
      el('p', { class: 'help' }, '手元のゲームを置いているフォルダです。この中のフォルダ名・ファイル名と照らし合わせます。'),
      pathList(s.gameDirs, p => save(cur => ({ gameDirs: cur.gameDirs.filter(x => x !== p) }), '外しました'), 'まだありません。「更新」を使うには 1 つ以上足してください。'),
      el('div', { class: 'buttons' },
        el('button', { type: 'button', class: 'btn', 'data-focus': 'pick-game-dir', onclick: async () => {
          const p = await pick('folder', 'ゲームフォルダを選ぶ');
          if (p) save(cur => ({ gameDirs: [...cur.gameDirs, p] }), '足しました');
        } }, 'フォルダを選んで足す…'),
        input,
        el('button', { type: 'button', class: 'btn', 'data-focus': 'add-game-dir', onclick: addTyped }, '足す')));
  }

  // ---------- 判定 ----------

  function numberField({ label, help, value, min, max, step, key, format = v => v }) {
    const input = el('input', { class: 'input num', type: 'number', value: format(value), min, max, step, 'data-focus': `num:${key}`, style: 'width:96px' });
    const err = el('span', { class: 'error-text', 'aria-live': 'polite' });
    input.addEventListener('change', () => {
      const v = Number(input.value);
      if (!Number.isFinite(v) || v < min || v > max) { err.textContent = `${min}〜${max} で入れてください`; return; }
      err.textContent = '';
      save({ [key]: v });
    });
    return el('label', { class: 'field', style: 'margin-bottom:12px' },
      el('span', {}, label), el('span', { style: 'display:flex;gap:12px;align-items:center' }, input, err),
      el('span', { class: 'faint', style: 'font-size:13px' }, help));
  }

  function judgeCard() {
    return el('section', { class: 'card' },
      el('h2', {}, '判定'),
      numberField({ label: '見る深さ', key: 'depth', value: s.depth, min: 1, max: 6, step: 1,
        help: 'ゲームフォルダの何階層下まで作品を探すか。深いほど時間がかかります。' }),
      numberField({ label: '判定の厳しさ', key: 'threshold', value: s.threshold, min: 0.3, max: 0.95, step: 0.05, format: v => Number(v).toFixed(2),
        help: '高いほど、名前がよく似ていないと「持っている」とみなしません。ふつうは 0.60。' }));
  }

  function render() {
    if (!s) return;
    keepFocus(() => root.replaceChildren(
      el('div', { class: 'page-head' }, el('h1', {}, '設定'), el('span', { class: 'meta' }, '変えるとすぐ保存します。')),
      sourcesCard(), folderCard(), gameDirsCard(), judgeCard()));
  }

  async function load() {
    try { s = await ctx.api('GET', '/api/settings'); noteSettings(s); render(); }
    catch (e) { if (ctx.alive) root.replaceChildren(failedState(e.message, load)); }
  }
  load();
}
