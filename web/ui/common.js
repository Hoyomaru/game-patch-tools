// ページで共通に使う部品：フォルダを開く・DLsite のリンク・TSV の読み込み・表の入れ物・長い一覧・フォーカスを保つ描き直し・
// 読み込めなかったとき・絞り込みの入力
import { el, isAborted } from '../app.js';
import { safeUrl } from '../lib/format.js';

export const ROW_LIMIT = 300;

export const dlsiteUrl = code => `https://www.dlsite.com/maniax/work/=/product_id/${encodeURIComponent(code)}.html`;

// 新しいタブで開くリンク（http・https 以外の URL なら作らない）
export function extLink(url, label, cls = 'btn small') {
  const href = safeUrl(url);
  return href ? el('a', { class: cls, href, target: '_blank', rel: 'noopener noreferrer' }, label) : null;
}

export async function openFolder(ctx, path) {
  try { await ctx.api('POST', '/api/open-folder', { path }); }
  catch (e) { if (!isAborted(e)) ctx.toast(e.message, 'error'); }
}

// 失敗を知らせる（ページを閉じて打ち切ったものは知らせない）
export function reportError(ctx, e) {
  if (isAborted(e) || e?.status === 'cancelled') return;
  ctx.toast(e.message, 'error');
}

// TSV（AS Patch Finder で保存した結果）を選ぶ、見えない入力。onText(名前, 中身) を呼ぶ
export function tsvInput(onText) {
  const input = el('input', { type: 'file', accept: '.tsv,text/tab-separated-values,text/plain', hidden: true });
  input.addEventListener('change', async () => {
    const f = input.files?.[0];
    input.value = '';
    if (f) await onText(f.name, await f.text());
  });
  return input;
}

// 表を横にはみ出させない入れ物（狭い窓では表だけを横に送る）
export const tableWrap = table => el('div', { class: 'table-wrap' }, table);

// 長い一覧の「残り N 件も表示」
export function moreRows(rest, onMore) {
  if (!rest) return null;
  return el('div', { class: 'more-rows' },
    el('button', { type: 'button', class: 'btn', 'data-focus': 'more-rows', onclick: onMore }, `残り ${rest} 件も表示`));
}

// 描き直しても、フォーカスのあった部品（data-focus の鍵が同じもの）にフォーカスを戻す
export function keepFocus(fn) {
  const key = document.activeElement?.dataset?.focus;
  fn();
  if (!key) return;
  const again = document.querySelector(`[data-focus="${CSS.escape(key)}"]`);
  if (again && again !== document.activeElement) again.focus({ preventScroll: true });
}

// 読み込めなかったとき（理由と「もう一度読む」）
export function failedState(message, retry) {
  return el('div', { class: 'empty', role: 'alert' },
    el('p', {}, message),
    retry ? el('button', { type: 'button', class: 'btn', onclick: retry }, 'もう一度読む') : null);
}

// 絞り込みの欄。打ち終わるのを少し待ってから onChange(文字) を呼ぶ（長い一覧を 1 文字ごとに描き直さない）。
// value は描き直すときの今の言葉（描き直しで欄だけ空になり、一覧は絞り込まれたまま、にならないように）
export function searchInput(ctx, onChange, label = '作品名・RJ 番号で絞り込む', value = '') {
  const input = el('input', { class: 'input search', type: 'search', placeholder: `${label}（/ キー）`, 'aria-label': label, 'aria-keyshortcuts': '/' });
  input.value = value;
  let cancel = null;
  input.addEventListener('input', () => { cancel?.(); cancel = ctx.after(150, () => onChange(input.value)); });
  // 「/」でこの欄へ移る（文字を入れている欄・確認の欄にいるときは、ふつうに「/」を入れる）
  const onKey = e => {
    // 画面に出ていない欄（描き直して外れたもの・まだ出していないもの）は動かない
    if (e.key !== '/' || e.ctrlKey || e.altKey || e.metaKey || e.defaultPrevented || !input.isConnected) return;
    const t = e.target;
    if (t instanceof Element && (t.closest('input, textarea, select, [contenteditable=""], [contenteditable="true"]'))) return;
    e.preventDefault();
    input.focus();
    input.select();
  };
  document.addEventListener('keydown', onKey);
  ctx.onClose(() => document.removeEventListener('keydown', onKey));
  return input;
}
