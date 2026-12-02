// 「重なった作品」の画面：同じ作品のフォルダ・アーカイブが 2 つ以上あるものを片付ける（組の中で 1 つは必ず残す）
import { el, api, runJob, toast, banner, clearBanner, isJobBusy } from '../app.js';
import { sizeText, canMarkDelete } from '../lib/format.js';
import { makeAsk } from '../ui/bookmark-ops.js';

export function mountDedupe(root) {
  const code = (location.hash.match(/[?&]code=([^&]+)/) || [])[1] || '';
  const s = { data: null, marked: new Set(), alive: true };
  const opBox = el('div');
  const ask = makeAsk(opBox);
  let listBox = null, barBox = null;

  async function load() {
    try {
      s.data = await api('GET', `/api/dedupe${code ? `?code=${encodeURIComponent(code)}` : ''}`);
      s.marked = new Set(s.data.groups.flatMap(g => g.items.filter(it => it.delete).map(it => it.id)));
      render();
    } catch (e) { root.replaceChildren(el('div', { class: 'empty' }, el('p', {}, e.message))); }
  }

  async function collect() {
    if (isJobBusy()) { toast('ほかの処理が動いています。終わるのを待ってください。', 'warn'); return; }
    try { await runJob('/api/dedupe/collect', {}, { title: '重なった作品を探しています…' }); await load(); }
    catch (e) { if (e.status !== 'cancelled') toast(e.message, 'error'); }
  }

  function allItems() { return s.data.groups.flatMap(g => g.items); }

  async function remove() {
    const sel = allItems().filter(it => s.marked.has(it.id));
    const sum = sel.reduce((a, it) => a + Math.max(0, it.size), 0);
    const hard = sel.filter(it => !it.canRecycle);
    const ok = await ask(`${sel.length} 件を消します（空く容量 ${sizeText(sum)}）`, [
      `ごみ箱へ送るもの ${sel.length - hard.length} 件。ゲームを起動中のものは消せません。閉じてから進めてください。`,
      '消した記録を残します（ごみ箱へ送ったものは、ごみ箱から戻せます）。',
    ], [['消す', true, true], ['やめる', false]]);
    if (!ok) { opBox.replaceChildren(); return; }
    let hardAns = 'yes';
    if (hard.length) {
      hardAns = await ask(`次の ${hard.length} 件はごみ箱が使えない場所にあるので、消すと元に戻せません`, [
        hard.slice(0, 10).map(it => `・${it.path}`).join('\n') + (hard.length > 10 ? `\n…ほか ${hard.length - 10} 件` : ''),
      ], [['これらも消す', 'yes'], ['これらは消さず、ほかだけ消す', 'no', true], ['やめる', 'cancel']]);
      if (hardAns === 'cancel') { opBox.replaceChildren(); return; }
    }
    opBox.replaceChildren();
    try {
      const r = await runJob('/api/dedupe/delete', { deletes: sel.map(it => it.id), hard: hardAns, gen: s.data.gen }, { title: '消しています…' });
      const lines = [`${r.done} 件を消しました（空いた容量 ${sizeText(r.freed)}）。` + (r.log ? `記録：${r.log.split(/[\\/]/).pop()}` : '')];
      for (const f of r.failed.slice(0, 10)) lines.push(`・${f.name} → ${f.reason}`);
      banner(lines.join('\n'), r.failed.length ? 'warn' : 'info', { key: 'dedupe' });
      await load();
    } catch (e) { if (e.status !== 'cancelled') toast(e.message, 'error'); await load(); }
  }

  async function openFolder(path) {
    try { await api('POST', '/api/open-folder', { path }); } catch (e) { toast(e.message, 'error'); }
  }

  function render() {
    if (!s.alive) return;
    const d = s.data;
    listBox = el('div'); barBox = el('div', { class: 'delete-bar-box' });
    const head = el('div', { class: 'page-head' },
      el('h1', {}, '重なった作品'),
      d.collected ? el('span', { class: 'meta' }, `${d.groups.length} 組`) : null,
      el('span', { class: 'grow' }),
      el('button', { type: 'button', class: 'btn primary', onclick: collect }, d.collected ? '探し直す' : '探す'));
    const intro = el('p', { class: 'settings-line', style: 'margin-top:-8px' },
      '同じ作品のフォルダ・アーカイブが 2 つ以上あるものです（番号が同じか、作品名が完全に同じもの。翻訳パッチなどは入れていません）。最初は、版が新しいもの（同じならフォルダ、更新日時が新しいもの）を 1 つ残すように選んであります。',
      code ? el('span', {}, `　いまは ${code} の組だけを出しています。`, el('a', { href: '#/dedupe' }, '全部を見る')) : null);
    const parts = [head, intro, opBox];
    if (!d.collected) parts.push(el('div', { class: 'empty' }, el('p', {}, '「探す」を押すと、ゲームフォルダの中で重なっている作品を探します。'),
      el('button', { type: 'button', class: 'btn primary', onclick: collect }, '探す')));
    else if (!d.groups.length) parts.push(el('div', { class: 'empty' }, el('p', { style: 'margin:0' }, code ? `${code} の重なりはありません（「探し直す」で新しく探せます）。` : '重なっている作品はありません。')));
    else parts.push(listBox, barBox);
    root.replaceChildren(...parts);
    if (d.collected && d.groups.length) { renderList(); renderBar(); }
  }

  function renderList() {
    listBox.replaceChildren(...s.data.groups.map(g => el('section', { class: 'card group' },
      el('h2', {}, g.items[0]?.name || g.key, el('span', { class: 'faint', style: 'font-weight:400;font-size:13px;margin-left:8px' }, g.items[0]?.how || '')),
      el('table', { class: 'table dedupe' },
        el('thead', {}, el('tr', {}, el('th', { class: 'del' }, '消す'), el('th', {}, '場所'), el('th', {}, '版'), el('th', {}, '大きさ'), el('th', {}, ''))),
        el('tbody', {}, ...g.items.map(it => {
          const box = el('input', { type: 'checkbox', 'aria-label': `${it.path} を消す`, checked: s.marked.has(it.id) || null,
            onchange: e => {
              if (e.target.checked && !canMarkDelete(g, s.marked, it.id)) {
                e.target.checked = false;
                toast('組の中で 1 つは残します。ほかのものを残したいときは、先にそちらのチェックを外してください。', 'warn');
                return;
              }
              e.target.checked ? s.marked.add(it.id) : s.marked.delete(it.id);
              renderBar();
            } });
          return el('tr', { class: s.marked.has(it.id) ? 'marked' : null },
            el('td', { class: 'del' }, box),
            el('td', { class: 'path' }, el('button', { type: 'button', class: 'btn link', title: '場所を開く', onclick: () => openFolder(it.path) }, it.path)),
            el('td', { class: 'num' }, it.version || ''),
            el('td', { class: 'num' }, sizeText(it.size)),
            el('td', { class: 'faint' }, it.canRecycle ? '' : '（ごみ箱なし）'));
        }))))));
  }

  function renderBar() {
    const sel = allItems().filter(it => s.marked.has(it.id));
    const sum = sel.reduce((a, it) => a + Math.max(0, it.size), 0);
    barBox.replaceChildren(el('div', { class: 'delete-bar' },
      el('span', {}, `消す ${sel.length} 件　・　空く容量 ${sizeText(sum)}`), el('span', { class: 'grow' }),
      el('button', { type: 'button', class: 'btn primary', disabled: !sel.length || null, onclick: remove }, '消す…')));
  }

  load();
  return () => { s.alive = false; clearBanner('dedupe'); };
}
