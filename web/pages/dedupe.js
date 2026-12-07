// 「重なった作品」の画面：同じ作品のフォルダ・アーカイブが 2 つ以上あるものを片付ける（組の中で 1 つは必ず残す）
import { el, runJob, isJobBusy } from '../app.js';
import { sizeText, canMarkDelete, freedSize, hashParam, saveText, saveSummary, saveResultLines, limitRows } from '../lib/format.js';
import { makeAsk } from '../ui/bookmark-ops.js';
import { openFolder, reportError, tableWrap, keepFocus, failedState, moreRows } from '../ui/common.js';

// 一度に描く組の数（組が多いと描くのが重くなる。残りは「残り N 件も表示」で出す）
const GROUP_LIMIT = 100;

export function mountDedupe(root, ctx) {
  const code = hashParam(location.hash, 'code');
  const s = { data: null, marked: new Set(), limit: GROUP_LIMIT };
  const opBox = el('div');
  const ask = makeAsk(opBox, ctx.signal);
  let listBox = null, barBox = null;

  async function load() {
    try {
      s.data = await ctx.api('GET', `/api/dedupe${code ? `?code=${encodeURIComponent(code)}` : ''}`);
      s.marked = new Set(s.data.groups.flatMap(g => g.items.filter(it => it.delete).map(it => it.id)));
      render();
    } catch (e) { if (ctx.alive) root.replaceChildren(failedState(e.message, load)); }
  }

  const collect = ctx.guard(async () => {
    if (isJobBusy()) { ctx.toast('ほかの処理が動いています。終わるのを待ってください。', 'warn'); return; }
    try { await runJob('/api/dedupe/collect', {}, { title: '重なった作品を探しています…' }); await load(); }
    catch (e) { reportError(ctx, e); }
  });

  // 消す対象にするのは、画面に出している組だけ（出していない組の、はじめから付いているチェックで消さないように）
  function allItems() { return limitRows(s.data.groups, s.limit).shown.flatMap(g => g.items); }

  const remove = ctx.guard(async () => {
    const sel = allItems().filter(it => s.marked.has(it.id));
    const sum = freedSize(sel, s.marked);
    const hard = sel.filter(it => !it.canRecycle);
    const saves = saveSummary(sel, s.marked);
    const saveLines = [];
    if (saves.withSaves) saveLines.push(`セーブのあるもの ${saves.withSaves} 件：消す前に、セーブを save-backups へ退避します。「写してから消す」では、残すほうにセーブがなければ、一番新しいセーブを残すほうへ写します。`);
    if (saves.tooBig) saveLines.push(`セーブが多すぎるもの ${saves.tooBig} 件は消しません（中を確かめてから、手で消してください）。`);
    // セーブのないときは今までどおり「消す / やめる」
    const choices = saves.withSaves
      ? [['写してから消す', 'copy', true], ['退避だけして消す', 'backup'], ['やめる', false]]
      : [['消す', 'copy', true], ['やめる', false]];
    const saveMode = await ask(`${sel.length} 件を消します（空く容量 ${sizeText(sum)}）`, [
      `ごみ箱へ送るもの ${sel.length - hard.length} 件。ゲームを起動中のものは消せません。閉じてから進めてください。`,
      ...saveLines,
      '消した記録を残します（ごみ箱へ送ったものは、ごみ箱から戻せます）。',
    ], choices);
    if (!saveMode) return;
    let hardAns = 'yes';
    if (hard.length) {
      hardAns = await ask(`次の ${hard.length} 件はごみ箱が使えない場所にあるので、消すと元に戻せません`, [
        hard.slice(0, 10).map(it => `・${it.path}`).join('\n') + (hard.length > 10 ? `\n…ほか ${hard.length - 10} 件` : ''),
      ], [['これらも消す', 'yes'], ['これらは消さず、ほかだけ消す', 'no', true], ['やめる', 'cancel']]);
      if (hardAns === 'cancel') return;
    }
    try {
      const r = await runJob('/api/dedupe/delete', { deletes: sel.map(it => it.id), hard: hardAns, gen: s.data.gen, saves: saveMode }, { title: '消しています…' });
      const lines = [`${r.done} 件を消しました（空いた容量 ${sizeText(r.freed)}）。` + (r.log ? `記録：${r.log.split(/[\\/]/).pop()}` : '')];
      for (const f of r.failed.slice(0, 10)) lines.push(`・${f.name} → ${f.reason}`);
      lines.push(...saveResultLines(r));
      const dir = r.saveBackupDir;
      const open = dir ? el('button', { type: 'button', class: 'btn small', style: 'margin-left:8px',
        onclick: async () => { try { await ctx.api('POST', '/api/save-backups/open-folder', { dir }); } catch (e) { reportError(ctx, e); } } }, '退避先を開く') : null;
      ctx.banner([lines.join('\n'), open], r.failed.length || r.saveNotes?.length ? 'warn' : 'info', { key: 'dedupe' });
      await load();
    } catch (e) { reportError(ctx, e); await load(); }
  });

  function render() {
    const d = s.data;
    listBox = el('div'); barBox = el('div', { class: 'delete-bar-box' });
    const head = el('div', { class: 'page-head' },
      el('h1', {}, '重なった作品'),
      d.collected ? el('span', { class: 'meta' }, `${d.groups.length} 組`) : null,
      el('span', { class: 'grow' }),
      el('button', { type: 'button', class: 'btn primary', 'data-focus': 'collect', onclick: collect }, d.collected ? '探し直す' : '探す'));
    const intro = el('p', { class: 'settings-line', style: 'margin-top:-8px' },
      '同じ作品のフォルダ・アーカイブが 2 つ以上あるものです（番号が同じか、作品名が完全に同じもの。翻訳パッチなどは入れていません）。最初は、版が新しいもの（同じならフォルダ、更新日時が新しいもの）を 1 つ残すように選んであります。セーブのあるものは、消す前にセーブを退避し、残すほうにセーブがなければ写します。',
      code ? el('span', {}, `　いまは ${code} の組だけを出しています。`, el('a', { href: '#/dedupe' }, '全部を見る')) : null);
    const parts = [head, intro, opBox];
    if (!d.collected) parts.push(el('div', { class: 'empty' }, el('p', {}, '「探す」を押すと、ゲームフォルダの中で重なっている作品を探します。'),
      el('button', { type: 'button', class: 'btn primary', onclick: collect }, '探す')));
    else if (!d.groups.length) parts.push(el('div', { class: 'empty' }, el('p', { style: 'margin:0' }, code ? `${code} の重なりはありません（「探し直す」で新しく探せます）。` : '重なっている作品はありません。')));
    else parts.push(listBox, barBox);
    keepFocus(() => {
      root.replaceChildren(...parts);
      if (d.collected && d.groups.length) { renderList(); renderBar(); }
    });
  }

  function renderList() {
    const { shown, rest } = limitRows(s.data.groups, s.limit);
    // 出す組が増えると、消す対象（画面に出している組のチェック）も増えるので、下の帯も描き直す
    const more = moreRows(rest, () => { s.limit += GROUP_LIMIT; keepFocus(renderList); renderBar(); });
    listBox.replaceChildren(...shown.map(g => el('section', { class: 'card group' },
      el('h2', {}, g.items[0]?.name || g.key, el('span', { class: 'faint', style: 'font-weight:400;font-size:13px;margin-left:8px' }, g.items[0]?.how || '')),
      tableWrap(el('table', { class: 'table dedupe' },
        el('thead', {}, el('tr', {}, el('th', { class: 'del' }, '消す'), el('th', {}, '場所'), el('th', {}, '版'), el('th', {}, '大きさ'), el('th', {}, 'セーブ'), el('th', {}, ''))),
        el('tbody', {}, ...g.items.map(it => {
          const box = el('input', { type: 'checkbox', 'aria-label': `${it.path} を消す`, checked: s.marked.has(it.id) || null,
            onchange: e => {
              if (e.target.checked && !canMarkDelete(g, s.marked, it.id)) {
                e.target.checked = false;
                ctx.toast('組の中で 1 つは残します。ほかのものを残したいときは、先にそちらのチェックを外してください。', 'warn');
                return;
              }
              e.target.checked ? s.marked.add(it.id) : s.marked.delete(it.id);
              e.target.closest('tr')?.classList.toggle('marked', e.target.checked);
              renderBar();
            } });
          return el('tr', { class: s.marked.has(it.id) ? 'marked' : null },
            el('td', { class: 'del' }, box),
            el('td', { class: 'path' }, el('button', { type: 'button', class: 'btn link', title: '場所を開く', onclick: () => openFolder(ctx, it.path) }, it.path)),
            el('td', { class: 'num' }, it.version || ''),
            el('td', { class: 'num' }, sizeText(it.size)),
            el('td', { class: it.saves?.tooBig ? 'saves save-warn' : 'saves' }, saveText(it.saves)),
            el('td', { class: 'faint' }, it.canRecycle ? '' : '（ごみ箱なし）'));
        })))))), ...[more].filter(Boolean));
  }

  function renderBar() {
    const sel = allItems().filter(it => s.marked.has(it.id));
    keepFocus(() => barBox.replaceChildren(el('div', { class: 'delete-bar' },
      el('span', {}, `消す ${sel.length} 件　・　空く容量 ${sizeText(freedSize(sel, s.marked))}`), el('span', { class: 'grow' }),
      el('button', { type: 'button', class: 'btn primary', 'data-focus': 'remove', disabled: !sel.length || null, onclick: remove }, '消す…'))));
  }

  load();
}
