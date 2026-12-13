// ページの中の確認の欄と、ブックマークを書き換える流れ（消す・足す・移す）の共通部分。
// サーバーの結果（needExtension / edge / done / skipped / browserRunning）を受けて、
// 拡張機能の入れ方・Edge で「実行する」までの手順・結果の一言を、ページの中の欄で進める。
import { el, api, toast } from '../app.js';
import { bookmarkFileLabel, bookmarkResultLine } from '../lib/format.js';

// ページの中の、答えを待つ欄。押されたボタンの値を返す。choices は [ラベル, 値, 主ボタンか]、最後のものを「やめる」とみなす。
// - 出したら見出しにフォーカスを移し、Esc で「やめる」。閉じたら、出す前にフォーカスのあった場所へ戻す
// - 同じ欄に次の確認を出すと、前の確認は「やめる」で答える（待ったまま取り残さない）
// - signal（ページの寿命）が止まったら「やめる」で答え、欄を空にする
export function makeAsk(box, signal) {
  let pending = null;   // { resolve, cancelValue }
  const settle = (value, restore) => {
    if (!pending) return;
    const { resolve, back } = pending;
    pending = null;
    box.replaceChildren();
    resolve(value);
    if (restore && back?.isConnected) back.focus({ preventScroll: true });
  };
  signal?.addEventListener('abort', () => settle(pending?.cancelValue, false));
  return (title, lines, choices) => new Promise(resolve => {
    if (pending) settle(pending.cancelValue, false);
    if (signal?.aborted) { resolve(choices[choices.length - 1][1]); return; }
    const cancelValue = choices[choices.length - 1][1];
    pending = { resolve, cancelValue, back: document.activeElement };
    const head = el('h2', { tabindex: '-1' }, title);
    const panel = el('div', { class: 'panel-confirm', role: 'group', 'aria-label': title,
      onkeydown: e => { if (e.key === 'Escape') { e.preventDefault(); settle(cancelValue, true); } } },
      head,
      ...lines.map(t => el('p', {}, t)),
      el('div', { class: 'buttons' }, ...choices.map(([label, value, primary]) =>
        el('button', { type: 'button', class: primary ? 'btn primary' : 'btn', onclick: () => settle(value, true) }, label))));
    box.replaceChildren(panel);
    box.scrollIntoView({ block: 'nearest' });
    head.focus({ preventScroll: true });
  });
}

// call(): 書き換えを頼む API を呼び、{ results } を返す（拡張機能を入れたと答えたら、もう一度呼ぶ）
// verb: 「消しました」「足しました」「移しました」。signal: ページの寿命（閉じたら Edge の手順をそれ以上進めない）
// 戻り値: { report: [一言…], anyChange, cancelled }
export async function runBookmarkWrite(call, box, verb, signal) {
  const ask = makeAsk(box, signal);
  const report = [];
  let anyChange = false;
  try {
    let res = (await call()).results;
    const need = res.find(x => x.kind === 'needExtension');
    if (need) {
      const ok = await ask('Edge の拡張機能を入れてください（最初の 1 回だけ）', [
        'Edge のブックマークは、Edge の拡張機能「Game Patch Tools」に書き換えてもらいます（所持チェックが直接書き換えると、同期で元に戻されてしまうため）。',
        '1. Edge のアドレス欄に edge://extensions と入れて開く　2. 左の「開発者モード」をオンにする　3. 「展開して読み込み」を押し、次のフォルダを選ぶ',
        need.extensionDir,
      ], [['入れました', true, true], ['やめる', false]]);
      if (!ok) return { report: ['やめたので、何も変えていません。'], anyChange: false, cancelled: true };
      await api('PUT', '/api/settings', { extensionReady: true });
      res = (await call()).results;
    }
    for (const x of res) {
      const line = bookmarkResultLine(x, verb);
      if (line !== null) {
        report.push(line);
        if (x.kind === 'done' && (x.removed ?? x.count ?? 0)) anyChange = true;
        continue;
      }
      if (x.kind !== 'edge') continue;
      const name = bookmarkFileLabel(x.file);
      let changed = false, stopped = false;
      for (let i = 0; i < x.steps; i++) {
        await api('POST', `/api/bookmark-ops/${x.id}/open`, { step: i });
        const part = x.steps > 1 ? `（${i + 1} / ${x.steps} 回目）` : '';
        const go = await ask(`Edge で DLsite のページを開きました${part}`, [
          'ページの右下に出る内容を確かめて「実行する」を押し、結果が出たら、ここの「済んだ」を押してください。',
          'ページに何も出ないときは、拡張機能が入っているか確かめてください。',
        ], [['済んだ', true, true], ['やめる', false]]);
        if (!go) { stopped = true; break; }
        box.replaceChildren(el('div', { class: 'panel-confirm', role: 'status' }, el('p', {}, 'Edge がブックマークを書き出すのを待っています…')));
        if ((await api('POST', `/api/bookmark-ops/${x.id}/done`, { step: i })).changed) changed = true;
      }
      if (changed) { anyChange = true; report.push(`${name}：Edge の拡張機能で${verb}${stopped ? '（途中でやめたので、一部だけ）' : ''}（数は Edge のページに出ています）`); }
      else report.push(`${name}：${stopped ? 'やめたので、変えていません' : 'ブックマークのファイルが書き換わっていません。「実行する」を押していなければ、何も変わっていません。'}`);
    }
  } catch (e) {
    report.push(e.message);
  } finally {
    box.replaceChildren();
  }
  // 途中でほかの画面へ移ったときは、ページの帯は出せないので、ここまでの結果を知らせで伝える
  if (signal?.aborted && report.length) toast(['ほかの画面へ移ったので、ブックマークの書き換えをここで止めました。', ...report].join('\n'), 'warn');
  return { report, anyChange, cancelled: false };
}
