// ブックマークを書き換える流れ（消す・足す・移す）の共通部分。
// サーバーの結果（needExtension / edge / done / skipped / browserRunning）を受けて、
// 拡張機能の入れ方・Edge で「実行する」までの手順・結果の一言を、ページの中の欄で進める。
import { el, api } from '../app.js';
import { bookmarkFileLabel } from '../lib/format.js';

// ページの中の、答えを待つ欄。押されたボタンの値を返す
export function makeAsk(box) {
  return (title, lines, choices) => new Promise(resolve => {
    box.replaceChildren(el('div', { class: 'panel-confirm', role: 'group', 'aria-label': title },
      el('h2', {}, title),
      ...lines.map(t => el('p', {}, t)),
      el('div', { class: 'buttons' }, ...choices.map(([label, value, primary]) =>
        el('button', { type: 'button', class: primary ? 'btn primary' : 'btn', onclick: e => { e.currentTarget.disabled = true; resolve(value); } }, label)))));
    box.scrollIntoView({ block: 'nearest' });
  });
}

// call(): 書き換えを頼む API を呼び、{ results } を返す（拡張機能を入れたと答えたら、もう一度呼ぶ）
// verb: 「消しました」「足しました」「移しました」
// 戻り値: { report: [一言…], anyChange, cancelled }
export async function runBookmarkWrite(call, box, verb) {
  const ask = makeAsk(box);
  const report = [];
  let anyChange = false;
  try {
    let res = (await call()).results;
    const need = res.find(x => x.kind === 'needExtension');
    if (need) {
      const ok = await ask('Edge の拡張機能を入れてください（最初の 1 回だけ）', [
        'Edge のブックマークは、Edge の拡張機能「所持チェック ブックマーク係」に書き換えてもらいます（所持チェックが直接書き換えると、同期で元に戻されてしまうため）。',
        '1. Edge のアドレス欄に edge://extensions と入れて開く　2. 左の「開発者モード」をオンにする　3. 「展開して読み込み」を押し、次のフォルダを選ぶ',
        need.extensionDir,
      ], [['入れました', true, true], ['やめる', false]]);
      if (!ok) return { report: ['やめたので、何も変えていません。'], anyChange: false, cancelled: true };
      await api('PUT', '/api/settings', { extensionReady: true });
      res = (await call()).results;
    }
    for (const x of res) {
      const name = bookmarkFileLabel(x.file);
      if (x.kind === 'done') {
        const n = x.removed ?? x.count ?? 0;
        report.push(`${name}：${n} 件${verb}` + (x.backup ? `（バックアップ：${x.backup.split(/[\\/]/).pop()}）` : ''));
        if (n) anyChange = true;
      } else if (x.kind === 'skipped') report.push(`${name}：${x.reason}`);
      else if (x.kind === 'browserRunning') report.push(`${name}：ブラウザ（${x.browsers.join(' / ')}）が起動中なので変えていません。終了してから、もう一度押してください。`);
      else if (x.kind === 'needExtension') report.push(`${name}：拡張機能が入っていないので、変えていません。`);
      else if (x.kind === 'edge') {
        let changed = false, stopped = false;
        for (let i = 0; i < x.steps; i++) {
          await api('POST', `/api/bookmark-ops/${x.id}/open`, { step: i });
          const part = x.steps > 1 ? `（${i + 1} / ${x.steps} 回目）` : '';
          const go = await ask(`Edge で DLsite のページを開きました${part}`, [
            'ページの右下に出る内容を確かめて「実行する」を押し、結果が出たら、ここの「済んだ」を押してください。',
            'ページに何も出ないときは、拡張機能が入っているか確かめてください。',
          ], [['済んだ', true, true], ['やめる', false]]);
          if (!go) { stopped = true; break; }
          box.replaceChildren(el('div', { class: 'panel-confirm' }, el('p', {}, 'Edge がブックマークを書き出すのを待っています…')));
          if ((await api('POST', `/api/bookmark-ops/${x.id}/done`, { step: i })).changed) changed = true;
        }
        if (changed) { anyChange = true; report.push(`${name}：Edge の拡張機能で${verb}${stopped ? '（途中でやめたので、一部だけ）' : ''}（数は Edge のページに出ています）`); }
        else report.push(`${name}：${stopped ? 'やめたので、変えていません' : 'ブックマークのファイルが書き換わっていません。「実行する」を押していなければ、何も変わっていません。'}`);
      }
    }
  } catch (e) {
    report.push(e.message);
  } finally {
    box.replaceChildren();
  }
  return { report, anyChange, cancelled: false };
}
