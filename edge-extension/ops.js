// Ludifolio のブックマーク係：何を消す・足す・移すかを決める部分（画面もブラウザも触らない）。
// service worker から importScripts で、テストから require で読む。
'use strict';
/** @param {WindowOrWorkerGlobalScope} root */
(function (root) {
  const PREFIX = '#gpt-bookmarks=';
  const OPS = ['delete', 'add', 'move'];
  const CODE_RE = /(?<![A-Za-z0-9])((?:RJ|VJ|BJ|RE)\d{6,8})(?![0-9])/i;
  const DLSITE_RE = /^https?:\/\/([a-z0-9-]+\.)*dlsite\.com\//i;

  // URL の # の後ろから、Ludifolio が渡した中身を読む。違う・壊れているなら null
  /** @param {unknown} hash @returns {BookmarkPayload | null} */
  function parsePayload(hash) {
    if (typeof hash !== 'string' || !hash.startsWith(PREFIX)) return null;
    /** @type {any} JSON から読んだまま。下で形を確かめる */
    let p;
    try { p = JSON.parse(decodeURIComponent(hash.slice(PREFIX.length))); } catch (_e) { return null; }
    if (!p || typeof p !== 'object' || p.v !== 1 || !OPS.includes(p.op)) return null;
    if (p.codes !== undefined && !Array.isArray(p.codes)) return null;
    if (p.items !== undefined && !Array.isArray(p.items)) return null;
    return {
      v: 1,
      op: p.op,
      folder: typeof p.folder === 'string' ? p.folder : '',
      root: Number.isInteger(p.root) ? p.root : -1,
      codes: (p.codes || []).filter((/** @type {unknown} */ c) => typeof c === 'string'),
      items: (p.items || []).filter((/** @type {unknown} */ x) => x && typeof x === 'object'),
      sub: typeof p.sub === 'string' ? p.sub : '',
    };
  }

  /** @param {unknown} url */
  function codeOf(url) {
    const m = typeof url === 'string' ? url.match(CODE_RE) : null;
    return m ? m[1].toUpperCase() : '';
  }

  // DLsite の作品のブックマークなら、その RJ番号
  /** @param {chrome.bookmarks.BookmarkTreeNode} node */
  function dlsiteCode(node) {
    return node?.url && DLSITE_RE.test(node.url) ? codeOf(node.url) : '';
  }

  /** @param {chrome.bookmarks.BookmarkTreeNode} n */
  const isFolder = (n) => n && !n.url && Array.isArray(n.children);

  // 「ルートの名前 / a / b」のフォルダを探す（Ludifolio の Get-BookmarkFolderNodes と同じく、
  // 同じ道順のフォルダは全部返し、当てはまったフォルダの中はそれ以上探さない）。
  // ルートは名前で、合わなければ rootIndex の位置で。path が空ならルート全部
  /**
   * @param {chrome.bookmarks.BookmarkTreeNode[]} tree
   * @param {string} path
   * @param {number} [rootIndex]
   * @returns {chrome.bookmarks.BookmarkTreeNode[]}
   */
  function findFolders(tree, path, rootIndex) {
    const roots = (tree?.[0]?.children || []).filter(isFolder);
    if (!path) return roots;
    const parts = path.split(' / ');
    let starts = roots.filter((r) => r.title === parts[0]);
    if (starts.length === 0 && Number.isInteger(rootIndex) && rootIndex >= 0 && roots[rootIndex]) starts = [roots[rootIndex]];
    /** @type {chrome.bookmarks.BookmarkTreeNode[]} */
    const found = [];
    /** @param {chrome.bookmarks.BookmarkTreeNode} node @param {number} depth */
    const walk = (node, depth) => {
      for (const c of node.children || []) {
        if (!isFolder(c) || c.title !== parts[depth]) continue;
        if (depth === parts.length - 1) found.push(c); else walk(c, depth + 1);
      }
    };
    for (const r of starts) {
      if (parts.length === 1) found.push(r); else walk(r, 1);
    }
    return found;
  }

  /**
   * @param {chrome.bookmarks.BookmarkTreeNode} node
   * @param {(b: chrome.bookmarks.BookmarkTreeNode) => void} fn
   * @param {chrome.bookmarks.BookmarkTreeNode} [skip] このフォルダの中は見ない
   */
  function eachBookmark(node, fn, skip) {
    for (const c of node.children || []) {
      if (c === skip) continue;
      if (isFolder(c)) eachBookmark(c, fn, skip); else fn(c);
    }
  }

  // 何をするかを決める。書き換えはしない
  // names: パネルに出す対象の名前（押す前に、何が変わるか確かめられるように）
  /**
   * @param {chrome.bookmarks.BookmarkTreeNode[]} tree
   * @param {BookmarkPayload} payload
   * @returns {BookmarkPlan}
   */
  function planOps(tree, payload) {
    /** @type {BookmarkPlan} */
    const out = { folderLabel: payload.folder || '（ブックマーク全体）', remove: [], add: [], move: [], createSub: false, names: [] };
    const folders = findFolders(tree, payload.folder, payload.root);
    if (folders.length === 0) { out.error = `フォルダ「${payload.folder}」が見つかりません。何も変えていません。`; return out; }
    const codes = new Set((payload.codes || []).map((c) => String(c).toUpperCase()));

    if (payload.op === 'delete') {
      for (const f of folders) eachBookmark(f, (b) => { if (codes.has(dlsiteCode(b))) { out.remove.push(b.id); out.names.push(String(b.title || b.url)); } });
      return out;
    }

    const target = folders[0];
    out.parentId = target.id;

    if (payload.op === 'add') {
      /** @type {Set<string>} */
      const have = new Set();
      eachBookmark(target, (b) => { const c = codeOf(b.url); if (c) have.add(c); });
      for (const it of payload.items || []) {
        const c = codeOf(it.code);
        if (!c || have.has(c) || typeof it.url !== 'string' || !DLSITE_RE.test(it.url) || codeOf(it.url) !== c) continue;
        have.add(c);
        out.add.push({ title: String(it.title || c), url: it.url });
        out.names.push(String(it.title || c));
      }
      return out;
    }

    // move
    const subName = (payload.sub || '').trim();
    if (!subName) { out.error = 'まとめる先のフォルダ名が空です。何も変えていません。'; return out; }
    out.sub = subName;
    const sub = (target.children || []).find((c) => isFolder(c) && c.title === subName);
    /** @type {Set<string>} */
    const have = new Set();
    if (sub) { out.subId = sub.id; eachBookmark(sub, (b) => { const c = codeOf(b.url); if (c) have.add(c); }); } else out.createSub = true;
    eachBookmark(target, (b) => {
      const c = dlsiteCode(b);
      if (c && codes.has(c) && !have.has(c)) { have.add(c); out.move.push(b.id); out.names.push(String(b.title || b.url)); }
    }, sub);
    return out;
  }

  // パネルに出す名前：最初の limit 件と、残りの数
  /** @param {string[]} names @param {number} [limit] */
  function namesText(names, limit = 5) {
    const list = (names || []).slice(0, limit).map((n) => `・${n}`);
    if ((names || []).length > limit) list.push(`…ほか ${names.length - limit} 件`);
    return list.join('\n');
  }

  // 書き換えたあとの一言（Ludifolio の画面のボタン「済んだ」に合わせる）
  /** @param {BookmarkPayload['op']} op @param {BookmarkDone} done @param {BookmarkPlan} plan */
  function resultText(op, done, plan) {
    const parts = [];
    if (op === 'delete') parts.push(`${done.removed} 件を消しました。`);
    if (op === 'add') parts.push(`${done.added} 件を足しました。`);
    if (op === 'move') parts.push(`${done.moved} 件を「${plan.sub}」に移しました。`);
    if (done.failed) parts.push(`${done.failed} 件はできませんでした。`);
    parts.push('Ludifolio の画面に戻って「済んだ」を押してください。');
    return parts.join('\n');
  }

  // この拡張機能の content script で、Ludifolio が開く www.dlsite.com/maniax/ のページからの頼みか
  /** @param {chrome.runtime.MessageSender} sender @param {string} extensionId */
  function isTrustedSender(sender, extensionId) {
    try {
      const u = new URL(sender.url);
      return sender.id === extensionId && u.origin === 'https://www.dlsite.com' && u.pathname.startsWith('/maniax/');
    } catch (_e) { return false; }
  }

  /** @type {GptBookmarkOpsApi} */
  const api = { parsePayload, codeOf, findFolders, planOps, namesText, resultText, isTrustedSender };
  if (typeof module !== 'undefined' && module.exports) module.exports = api;
  else root.GptBookmarkOps = api;
})(typeof self !== 'undefined' ? self : /** @type {any} テストの require では module の this */ (this));
