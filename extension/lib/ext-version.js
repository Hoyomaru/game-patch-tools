// Ludifolio：拡張機能の版を比べる・# から外す（entrypoints/ext-version.content.js とテストが使う）。

const RE = /&gpt-ext=(\d+(?:\.\d+){0,3})$/;

// 版を比べる（a が新しければ 1、同じなら 0、古ければ -1）
/** @param {string} a @param {string} b @returns {number} */
export function compareVersions(a, b) {
  const pa = String(a).split('.').map(Number), pb = String(b).split('.').map(Number);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const x = pa[i] || 0, y = pb[i] || 0;
    if (x !== y) return x > y ? 1 : -1;
  }
  return 0;
}

// # から版を取り出す。{ hash: 外したあとの #, want: 版 | null }
/** @param {string} hash @returns {{ hash: string, want: string | null }} */
export function splitExt(hash) {
  const m = String(hash || '').match(RE);
  return m ? { hash: hash.slice(0, m.index), want: m[1] } : { hash, want: null };
}

