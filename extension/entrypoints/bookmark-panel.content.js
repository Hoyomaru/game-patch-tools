// Ludifolio のブックマーク係：DLsite のページで、Ludifolio から渡された中身を読み、
// 右下に「何をするか」（対象の作品名つき）と「実行する」ボタンを出す。押されたときだけ書き換えを頼む。
import { parsePayload, namesText, resultText } from '../lib/bookmark-ops.js';

export default defineContentScript({
  matches: ['https://www.dlsite.com/maniax/*'],
  runAt: 'document_idle',
  // WXT が「始まった」をページへ postMessage で知らせるのをやめる（ページのスクリプトに拡張機能の ID を見せない）
  noScriptStartedPostMessage: true,
  main() {
    const hash = location.hash;
    const payload = parsePayload(hash);
    if (!payload) return;
    // ページを再読み込みしても、もう一度出ないように # を消す
    history.replaceState(null, '', location.pathname + location.search);

    // ページのスクリプトから触れないように、閉じた shadow root の中に出す
    const host = document.createElement('div');
    host.style.cssText = 'position:fixed;right:16px;bottom:16px;z-index:2147483647;';
    const shadow = host.attachShadow({ mode: 'closed' });
    shadow.innerHTML = `
      <style>
        :host { color-scheme: light dark; }
        .box { font: 14px/1.6 "Yu Gothic UI", "Meiryo", sans-serif; color: light-dark(#1f2328, #e5e7eb); background: light-dark(#fff, #161a20);
          border: 1px solid light-dark(#8c959f, #4b5563); border-radius: 8px; box-shadow: 0 4px 16px rgba(0,0,0,.25);
          padding: 12px 14px; width: 360px; }
        .title { font-weight: bold; margin-bottom: 6px; }
        .msg { white-space: pre-wrap; margin-bottom: 8px; }
        .names { white-space: pre-wrap; margin: 0 0 10px; padding: 6px 8px; border-radius: 6px; background: light-dark(#f6f8fa, #1b2028);
          max-height: 9.6em; overflow: auto; font-size: 13px; }
        .names:empty { display: none; }
        .err { color: light-dark(#cf222e, #fca5a5); }
        .row { display: flex; gap: 8px; justify-content: flex-end; }
        button { font: inherit; padding: 4px 14px; border-radius: 6px; border: 1px solid light-dark(#8c959f, #4b5563);
          background: light-dark(#f6f8fa, #1b2028); color: inherit; cursor: pointer; }
        button.go { background: #1f6feb; border-color: #1f6feb; color: #fff; }
        button:focus-visible { outline: 2px solid #8cc4ff; outline-offset: 2px; }
        button[hidden] { display: none; }
      </style>
      <div class="box" role="dialog" aria-labelledby="t">
        <div class="title" id="t">Ludifolio：ブックマーク係</div>
        <div class="msg" role="status">お気に入りを調べています…</div>
        <div class="names"></div>
        <div class="row"><button class="go" hidden>実行する</button><button class="no">やめる</button></div>
      </div>`;
    const msg = /** @type {HTMLElement} */ (shadow.querySelector('.msg'));
    const names = /** @type {HTMLElement} */ (shadow.querySelector('.names'));
    const go = /** @type {HTMLButtonElement} */ (shadow.querySelector('.go'));
    const no = /** @type {HTMLButtonElement} */ (shadow.querySelector('.no'));
    document.documentElement.appendChild(host);

    const close = () => host.remove();
    /** @param {string} text @param {boolean} [isErr] */
    const show = (text, isErr) => { msg.textContent = text; msg.classList.toggle('err', !!isErr); };
    no.addEventListener('click', (e) => { if (e.isTrusted) close(); });

    /** @param {BookmarkPlan} p @returns {[number, string]} 対象の数と、パネルに出す文 */
    const describe = (p) => {
      const where = `お気に入り「${p.folderLabel}」`;
      if (payload.op === 'delete') return [p.remove.length, `${where}から次の ${p.remove.length} 件を消します。`];
      if (payload.op === 'add') return [p.add.length, `${where}に次の ${p.add.length} 件を足します。`];
      return [p.move.length, `${where}の中の次の ${p.move.length} 件を「${p.sub}」に移します。` + (p.createSub ? `\n（「${p.sub}」は新しく作ります）` : '')];
    };

    chrome.runtime.sendMessage({ type: 'plan', hash }, (/** @type {BookmarkResponse | undefined} */ res) => {
      if (chrome.runtime.lastError || !res || res.error) { show('お気に入りを読めませんでした。何も変えていません。', true); no.textContent = '閉じる'; return; }
      const p = res.plan;
      if (p.error) { show(p.error, true); no.textContent = '閉じる'; return; }
      const [n, text] = describe(p);
      if (n === 0) { show(`お気に入り「${p.folderLabel}」に当てはまるものはありません。何も変えていません。`); no.textContent = '閉じる'; return; }
      show(text + '\n押すまでは何も変わりません。');
      names.textContent = namesText(p.names);
      go.hidden = false;
      go.focus();
    });

    go.addEventListener('click', (e) => {
      if (!e.isTrusted) return; // ページのスクリプトからの「押した」は受け付けない
      go.hidden = true; no.hidden = true;
      show('書き換えています…');
      chrome.runtime.sendMessage({ type: 'apply', hash }, (/** @type {BookmarkResponse | undefined} */ res) => {
        no.hidden = false; no.textContent = '閉じる';
        names.textContent = '';
        if (chrome.runtime.lastError || !res || res.error) { show('書き換えられませんでした。', true); no.focus(); return; }
        if (res.plan.error) { show(res.plan.error, true); no.focus(); return; }
        show(resultText(payload.op, res.done, res.plan), res.done.failed > 0);
        no.focus();
      });
    });
  },
});
