// 「ブックマーク」の画面：URL をまとめて追加・バックアップから戻す
import { el, runJob, isJobBusy } from '../app.js';
import { whenText, bookmarkFileLabel } from '../lib/format.js';
import { runBookmarkWrite, makeAsk } from '../ui/bookmark-ops.js';
import { reportError, failedState } from '../ui/common.js';

export function mountBookmarks(root, ctx) {
  const s = { backups: null };
  const opBox = el('div');
  const ask = makeAsk(opBox, ctx.signal);

  // 書き込み先（ブックマークが複数あるときだけ選ぶ）
  function targetSelect(targets) {
    if (targets.length < 2) return null;
    return el('select', { class: 'input', 'aria-label': '書き込み先のブックマーク' }, ...targets.map(t => el('option', { value: t }, bookmarkFileLabel(t))));
  }

  // ---------- まとめて追加 ----------

  function addCard(targets) {
    const text = el('textarea', { class: 'input', rows: '8', style: 'width:100%;font-family:ui-monospace,Consolas,monospace;font-size:13px', 'aria-label': '追加する DLsite の作品URL',
      placeholder: 'DLsite の作品URLを貼り付けてください（1 行に 1 つ。ほかの文字が混ざっていても大丈夫です）' });
    const file = el('input', { type: 'file', accept: '.json,.csv,.txt,.html,.htm', hidden: true });
    file.addEventListener('change', async () => {
      const f = file.files?.[0]; file.value = '';
      if (f) text.value += (text.value && !text.value.endsWith('\n') ? '\n' : '') + await f.text() + '\n';
    });
    const fetchTitles = el('input', { type: 'checkbox', checked: true });
    const skip = el('input', { type: 'checkbox', checked: true });
    const target = targetSelect(targets);
    // 下見→確認→（Edge なら「済んだ」まで）の間に、もう一度押しても 2 つ目は動かさない
    const go = ctx.guard(async () => {
      if (isJobBusy()) { ctx.toast('ほかの処理が動いています。終わるのを待ってください。', 'warn'); return; }
      try {
        const p = await runJob('/api/bulk-add/preview', { text: text.value, fetchTitles: fetchTitles.checked, skipOwned: skip.checked, target: target?.value || '' }, { title: '下見しています…' });
        const lines = [
          p.skippedInFolder ? `フォルダにすでにある ${p.skippedInFolder} 作品は追加しません。` : '',
          p.owned ? `すでに持っている ${p.owned} 作品は追加しません。` : '',
          p.noTitle ? `作品名がわからない ${p.noTitle} 作品は、RJ番号を名前にして追加します。` : '',
          p.titleFailed ? `DLsite に接続できず、${p.titleFailed} 作品の作品名を取れませんでした（${p.titleError}）。` : '',
          p.missingDirs?.length ? `見つからないゲームフォルダ ${p.missingDirs.length} か所は飛ばしました（その中の作品は「持っている」と判定されません）。` : '',
          '追加の前にバックアップを取ります。',
        ].filter(Boolean);
        if (!p.added) { ctx.banner(['追加するものはありません。', ...lines.slice(0, -1)].join('\n'), 'info', { key: 'bulk' }); return; }
        const ok = await ask(`「${p.folder}」に ${p.added} 作品を追加します`, lines, [['追加する', true, true], ['やめる', false]]);
        if (!ok) return;
        const { report, anyChange } = await runBookmarkWrite(() => ctx.api('POST', '/api/bulk-add/apply', { planId: p.planId }), opBox, '追加しました', ctx.signal);
        if (report.length) ctx.banner(report.join('\n'), anyChange ? 'info' : 'warn', { key: 'bulk' });
        if (anyChange) text.value = '';
        await loadBackups();
      } catch (e) { opBox.replaceChildren(); reportError(ctx, e); }
    });
    return el('section', { class: 'card' },
      el('h2', {}, 'URL をまとめて追加'),
      el('p', { class: 'help' }, '貼り付けた DLsite の作品を、設定で選んだブックマークのフォルダに追加します。Session Buddy のエクスポートなどは「ファイルから読み込む」でも入れられます。'),
      text, file,
      el('div', { class: 'buttons' },
        el('label', { class: 'check' }, fetchTitles, ' 作品名がわからないものは DLsite から取ってくる（送るのは RJ番号だけ）'),
        el('label', { class: 'check' }, skip, ' すでに持っている作品は追加しない（ゲームフォルダで判定）')),
      el('div', { class: 'buttons' },
        el('button', { type: 'button', class: 'btn primary', onclick: go }, '下見して追加する…'),
        el('button', { type: 'button', class: 'btn', onclick: () => file.click() }, 'ファイルから読み込む…'),
        target ? el('label', { class: 'field' }, el('span', { class: 'label' }, '書き込み先'), target) : null));
  }

  // ---------- バックアップから戻す ----------

  const isEdge = f => /\\Microsoft\\Edge\\/i.test(f || '');

  const restore = ctx.guard(async (b, target) => {
    const file = target?.value || s.backups.targets[0] || '';
    const ok = await ask('このバックアップでブックマークを上書きします', [
      `バックアップ：${b.name}（${whenText(b.at)}）`,
      `戻し先：${bookmarkFileLabel(file)}`,
      isEdge(file)
        ? 'Edge のブックマークは、Edge を全部閉じたときに戻します（この画面も Edge なので、いっしょに閉じます）。窓を全部閉じても Edge が裏で動き続けるときは、終わらせてよいか聞きます。今のブックマークも念のためバックアップしてから戻します。'
        : '今のブックマークも念のためバックアップしてから戻します。ブラウザは終了しておいてください。',
    ], [['戻す', true, true], ['やめる', false]]);
    if (!ok) return;
    try {
      const r = await ctx.api('POST', '/api/backups/restore', { name: b.name, target: target?.value || '' });
      if (r.kind === 'browserRunning') ctx.banner(`ブラウザ（${r.browsers.join(' / ')}）が起動中なので戻していません。終了してから、もう一度押してください。`, 'warn', { key: 'bulk' });
      else if (r.kind === 'edgeWaiting') ctx.banner([
        'Edge を全部閉じると、ブックマークを戻します（この画面も閉じてください）。',
        '窓を全部閉じても Edge が裏で動き続けるとき（スタートアップ ブーストなど）は、少しして「裏の Edge を終わらせて戻しますか？」と聞きます。',
        `${r.timeoutMinutes} 分たっても Edge が終わらなければ、戻さずにやめます。戻し終わると知らせが出ます。`,
      ].join('\n'), 'info', { key: 'bulk' });
      else ctx.banner(`戻しました（戻す前の分は ${r.before} に残してあります）。ブラウザを起動して確かめてください。`, 'info', { key: 'bulk' });
      await loadBackups();
    } catch (e) { reportError(ctx, e); }
  });

  // Edge のブックマークを戻す別プロセスの状態（待っている・前回の結果）
  const restoreWords = { done: '戻しました', timeout: 'Edge が終わらなかったので、戻していません', failed: '戻せませんでした', cancelled: 'やめたので、戻していません' };
  let stopRestorePoll = null;
  function restoreState(st) {
    stopRestorePoll?.(); stopRestorePoll = null;
    if (!st) return null;
    if (st.state === 'waiting' || st.state === 'starting') {
      // 待っている間は 3 秒ごとに状態だけ確かめ、変わったときだけ作り直す（押そうとしたボタンが入れ替わらないように）
      const was = JSON.stringify(st);
      stopRestorePoll = ctx.every(3000, async () => {
        const now = (await ctx.api('GET', '/api/backups')).restore;
        if (JSON.stringify(now) !== was) loadBackups();
      });
      return el('div', { class: 'panel-confirm', role: 'status' },
        el('p', {}, `Edge が全部終わるのを待っています。終わったら ${st.source} で戻します。`),
        el('div', { class: 'buttons' }, el('button', { type: 'button', class: 'btn', onclick: ctx.guard(async () => {
          try { await ctx.api('POST', '/api/backups/restore-cancel'); await loadBackups(); } catch (e) { reportError(ctx, e); }
        }) }, '戻すのをやめる')));
    }
    const word = restoreWords[st.state];
    if (!word) return null;
    return el('p', { class: 'help', style: st.state === 'done' ? null : 'color:var(--warn)' },
      `前回の Edge のブックマークの戻し（${whenText(st.at)}、${st.source}）：${word}。` +
      (st.before ? `戻す前の分は ${st.before} に残してあります。` : '') + (st.state === 'failed' && st.message ? st.message : ''));
  }

  const backupBox = el('section', { class: 'card' });
  async function loadBackups() {
    try { s.backups = await ctx.api('GET', '/api/backups'); } catch (e) { reportError(ctx, e); return false; }
    const target = targetSelect(s.backups.targets);
    const items = s.backups.items;
    // null を渡すと「null」という文字になるので外す
    backupBox.replaceChildren(...[
      el('h2', {}, 'バックアップから戻す'),
      el('p', { class: 'help' }, '消す・追加する・まとめる前に取ったバックアップで、ブックマークを元に戻します。Edge のブックマークは、Edge を全部閉じたときに戻します。同期がオンの Edge では戻せません（同期で今の状態に戻されるため。Edge の「お気に入り」→「削除したお気に入りの復元」を使ってください）。'),
      restoreState(s.backups.restore),
      target ? el('label', { class: 'field', style: 'margin-bottom:12px' }, el('span', { class: 'label' }, '戻し先'), target) : null,
      items.length ? el('ul', { class: 'path-list' }, ...items.slice(0, 30).map(b => el('li', {},
        el('span', {}, `${whenText(b.at)}　${b.name}`),
        el('button', { type: 'button', class: 'btn small', 'aria-label': `${whenText(b.at)}の「${b.name}」で戻す`, onclick: () => restore(b, target) }, '戻す…'))))
        : el('p', { class: 'faint', style: 'margin:0 0 12px' }, 'バックアップはまだありません。'),
      items.length > 30 ? el('p', { class: 'faint' }, `ほかに ${items.length - 30} 件あります（フォルダを開くと見られます）。`) : null,
      el('div', { class: 'buttons' }, el('button', { type: 'button', class: 'btn', onclick: () => ctx.api('POST', '/api/backups/open-folder').catch(e => reportError(ctx, e)) }, 'バックアップのフォルダを開く')),
    ].filter(Boolean));
    return true;
  }

  async function start() {
    if (!(await loadBackups())) { if (ctx.alive) root.replaceChildren(failedState('バックアップの一覧を読めませんでした。', start)); return; }
    root.replaceChildren(
      el('div', { class: 'page-head' }, el('h1', {}, 'ブックマーク')),
      opBox, addCard(s.backups.targets), backupBox);
  }

  start();
}
