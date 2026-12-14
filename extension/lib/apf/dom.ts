// AS Patch Finder の画面の小さな部品（要素を作る・バッジ・見た目）と、AS のページを読むときの決まり。
import { dayOf } from './parse';

// AS のページを読むとき、答えるまで待つ長さ
export const FETCH_TIMEOUT_MS = 30000;

// el() に渡す属性。on〜 は出来事を受ける関数（target は入力の欄。input・select・textarea）、そのほかは属性の値
export type ElHandler = (e: Event & { target: HTMLInputElement }) => void;
export interface ElAttrs {
  [name: string]: string | number | boolean | ElHandler | null | undefined;
  [name: `on${string}`]: ElHandler;
}
export type ElKid = Node | string | null | undefined;

// 要素を作る。attrs の class は className、on〜 は addEventListener、そのほかは属性。kids は中に入れる（null は飛ばす）
export function el(tag: string, attrs?: ElAttrs, ...kids: (ElKid | ElKid[])[]): HTMLElement {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (k === 'class') e.className = String(v);
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v as EventListener);
    else if (v != null) e.setAttribute(k, String(v));
  }
  for (const k of kids.flat()) if (k != null) e.append(k);
  return e;
}

// バッジ・整理バーなどの見た目（検索結果の整理・自動検索・フォーラム・DLsite で共用）
const css = `
  .apf-bar{display:flex;flex-wrap:wrap;gap:8px;align-items:center;padding:8px 10px;margin:0 0 10px;
    border:1px solid rgba(127,127,127,.35);border-radius:6px;font-size:13px}
  .apf-bar b{margin-right:4px}
  .apf-bar button,.apf-bar select{font:inherit;padding:3px 8px;border-radius:4px;cursor:pointer;
    border:1px solid rgba(127,127,127,.5);background:transparent;color:inherit}
  .apf-bar label{display:inline-flex;gap:4px;align-items:center;cursor:pointer}
  .apf-bar input[type=text]{font:inherit;padding:3px 6px;border-radius:4px;border:1px solid rgba(127,127,127,.5);
    background:transparent;color:inherit;min-width:160px}
  .apf-status{opacity:.75}
  .apf-badges{display:flex;flex-wrap:wrap;gap:4px;margin:4px 0 2px}
  .apf-b{font-size:11px;line-height:1.6;padding:0 6px;border-radius:3px;border:1px solid rgba(127,127,127,.45);white-space:nowrap}
  .apf-ver{background:#1d4ed8;color:#fff;border-color:#1d4ed8}
  .apf-nover{opacity:.7}
  .apf-latest{background:#15803d;color:#fff;border-color:#15803d;font-weight:bold}
  .apf-old{background:#9ca3af33}
  .apf-own{background:#7c3aed;color:#fff;border-color:#7c3aed}
  .apf-wish{background:#0e7490;color:#fff;border-color:#0e7490}
  .apf-cmp-newer{background:#c2410c;color:#fff;border-color:#c2410c;font-weight:bold}
  .apf-mk{font-size:11px;line-height:1.6;padding:0 6px;border-radius:3px;cursor:pointer;
    border:1px solid rgba(127,127,127,.5);background:transparent;color:inherit}
  .apf-mk.apf-on{background:#475569;color:#fff;border-color:#475569}
  .apf-row-latest{box-shadow:inset 4px 0 0 #16a34a}
  .apf-dim{opacity:.35}
  .apf-hidden{display:none !important}
  .apf-group-head{list-style:none;padding:6px 10px;font-size:12px;font-weight:bold;
    border-top:2px solid rgba(127,127,127,.4);background:rgba(127,127,127,.08)}
`;

let styled = false;
export function addStyle(): void {
  if (styled) return;
  styled = true;
  addCss(css);
}
// ページに見た目を足す
export function addCss(text: string): void {
  const s = document.createElement('style');
  s.textContent = text;
  document.head.appendChild(s);
}

export function badge(text: string, cls?: string): HTMLSpanElement {
  const span = document.createElement('span');
  span.className = 'apf-b ' + (cls || '');
  span.textContent = text;
  return span;
}

// ts は秒
export const fmtDate = (ts: number): string => (ts ? dayOf(ts) : '');

// 検索結果の次のページ（なければ null）
export function nextPageUrl(doc: Document): string | null {
  const href = doc.querySelector('.pageNav-jump--next')?.getAttribute('href');
  return href != null ? new URL(href, location.origin).href : null;
}
