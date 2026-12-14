// Ludifolio：拡張機能が古いままになっていないかを確かめる。
// Ludifolio は AS・DLsite を開く URL の # の後ろに「&gpt-ext=<Ludifolio の中にある拡張機能の版>」を付ける。
// document_start で、ページ（AS Patch Finder・ブックマーク係）が # を読む前にそれを外し、自分の版より新しければ
// 「edge://extensions で再読み込みを押してください」と出す（展開して読み込んだ拡張機能は、ファイルを新しくしても自動では変わらない）。
'use strict';
/** @param {WindowOrWorkerGlobalScope} root */
(function (root) {
  const RE = /&gpt-ext=(\d+(?:\.\d+){0,3})$/;

  // 版を比べる（a が新しければ 1、同じなら 0、古ければ -1）
  /** @param {string} a @param {string} b @returns {number} */
  function compareVersions(a, b) {
    const pa = String(a).split('.').map(Number), pb = String(b).split('.').map(Number);
    for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
      const x = pa[i] || 0, y = pb[i] || 0;
      if (x !== y) return x > y ? 1 : -1;
    }
    return 0;
  }

  // # から版を取り出す。{ hash: 外したあとの #, want: 版 | null }
  /** @param {string} hash @returns {{ hash: string, want: string | null }} */
  function splitExt(hash) {
    const m = String(hash || '').match(RE);
    return m ? { hash: hash.slice(0, m.index), want: m[1] } : { hash, want: null };
  }

  root.GptExtVersion = { compareVersions, splitExt };
  if (typeof document === 'undefined') return;

  const { hash, want } = splitExt(location.hash);
  if (!want) return;
  history.replaceState(history.state, '', location.pathname + location.search + hash);
  const have = chrome.runtime.getManifest().version;
  if (compareVersions(want, have) <= 0) return;

  const show = () => {
    const host = document.createElement('div');
    const sh = host.attachShadow({ mode: 'closed' });
    const box = document.createElement('div');
    box.setAttribute('style', 'position:fixed;left:50%;top:12px;transform:translateX(-50%);z-index:2147483002;max-width:620px;' +
      'padding:10px 14px;background:#fffbeb;color:#111;border:2px solid #d97706;border-radius:8px;box-shadow:0 4px 16px rgba(0,0,0,.25);' +
      'font:13px/1.6 system-ui,"Yu Gothic UI",sans-serif');
    const t = document.createElement('div');
    t.textContent = `拡張機能「Ludifolio」が古いままです（入っているのは ${have}、Ludifolio の中にあるのは ${want}）。` +
      'アドレスバーに edge://extensions と入れて開き、「Ludifolio」の「再読み込み」を押してから、Ludifolio からもう一度開いてください。';
    const b = document.createElement('button');
    b.type = 'button';
    b.textContent = '閉じる';
    b.setAttribute('style', 'margin-top:6px;font:inherit;padding:2px 12px;cursor:pointer');
    b.addEventListener('click', () => host.remove());
    box.append(t, b);
    sh.appendChild(box);
    document.documentElement.appendChild(host);
  };
  if (document.body) show(); else document.addEventListener('DOMContentLoaded', show, { once: true });
})(self);
