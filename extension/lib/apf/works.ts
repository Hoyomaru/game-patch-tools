// 作品ごとの印（どのリストか・確認済み/見送り・手元の版）を、AS・DLsite のどのページでも同じに出すための部品。
import { badge, el } from './dom';
import type { Revisions } from './revisions';
import { type ApfData, MARKS_KEY } from './store';
import { markActive, verLabel } from './parse';
import type { ApfChanges, ApfListName, ApfLocalCmp, ApfMark, ApfRanked, ApfThreadInfo } from './types';

// どのページの部品にも渡すもの（保存と DLsite の更新情報）
export interface ApfContext {
  data: ApfData;
  revs: Revisions;
}

export const LIST_NAMES: Record<ApfListName, string> = { wish: '気になる（持っていない）作品', owned: '持っている作品（更新の確認）' };
export const MARK_TEXT: Record<ApfMark['s'], string> = { done: '✓ 確認済み', skip: '見送り' };
export const CMP_TEXT: Record<ApfLocalCmp, string> = { newer: '新しい版あり', same: '手元と同じ版', older: '手元の方が新しい', unknown: '手元と比べられない' };

// 作品がどのリストに入っているか（持っている方を優先）
export function listOf(ctx: ApfContext, code: string): ApfListName | null {
  const { lists } = ctx.data.auto;
  if (lists.owned.includes(code)) return 'owned';
  if (lists.wish.includes(code)) return 'wish';
  return null;
}
export const markOf = (ctx: ApfContext, code: string): ApfMark['s'] | null =>
  markActive(ctx.data.readMarks()[code], ctx.data.auto.results[code]);
// 手元の版（手で入れたものを優先）
export const localOf = (ctx: ApfContext, code: string): string => ctx.data.readLocals()[code]?.v || '';

// 検索結果・フォーラム・スレッドのページで、作品コードの横に出す印（どのリストか・確認済み/見送り）
export function workBadges(ctx: ApfContext, code: string): HTMLElement[] {
  const out: HTMLElement[] = [];
  const l = listOf(ctx, code);
  if (l === 'owned') out.push(badge('持っている', 'apf-own'));
  else if (l === 'wish') out.push(badge('気になる', 'apf-wish'));
  const m = markOf(ctx, code);
  if (m) out.push(badge(MARK_TEXT[m], 'apf-old'));
  return out;
}

// 「確認済み」「見送り」のボタン。押した印をもう一度押すと外す。cur は今の印、after は押したあと
export function markButtons(ctx: ApfContext, code: string, cur: ApfMark['s'] | null, after: () => void): HTMLElement[] {
  const set = (s: ApfMark['s']) => () => {
    ctx.data.updateMap<ApfMark>(MARKS_KEY, code, cur === s ? null : { s, at: Date.now() });
    after();
  };
  return [
    el('button', { type: 'button', class: 'apf-mk' + (cur === 'done' ? ' apf-on' : ''), title: '見終わった作品。新着・更新が付いたら自動で外れます', onclick: set('done') }, '確認済み'),
    el('button', { type: 'button', class: 'apf-mk' + (cur === 'skip' ? ' apf-on' : ''), title: '入手しない作品。新着・更新が付いても外れません', onclick: set('skip') }, '見送り'),
  ];
}

// 手元の版と最新の比べた結果のバッジ
export function cmpBadge(cmp: ApfLocalCmp | null, local: string, latest: ApfThreadInfo | null): HTMLElement | null {
  if (!cmp) return null;
  const to = latest ? verLabel(latest) : '';
  const text = cmp === 'newer' ? `${CMP_TEXT.newer}（手元 ${local} → ${to}）` : `${CMP_TEXT[cmp]}（手元 ${local}${to ? ' ／ 最新 ' + to : ''}）`;
  return badge(text, cmp === 'newer' ? 'apf-cmp-newer' : 'apf-old');
}

export function latestBadge(rk: ApfRanked): HTMLElement {
  const scope = (rk.byTitle ? '作品名で見つかった' : '') + (rk.patchOnly ? 'パッチ/翻訳' : rk.byTitle ? 'スレッド' : 'コードあり');
  return rk.count > 1
    ? badge(`★ 最新（${scope}${rk.count}件中・${rk.basis}で判定）`, 'apf-latest')
    : badge(`★ 最新（${scope}はこの1件だけ）`, 'apf-latest');
}

export const changeText = (ch: ApfChanges): string =>
  [ch.newCount ? `新着${ch.newCount}件` : '', ch.latestChanged ? `最新が更新（${ch.from || 'なし'}→${ch.to}）` : '']
    .filter(Boolean).join(' ');

export function dlsiteUrl(code: string): string {
  const site = code.startsWith('VJ') ? 'pro' : code.startsWith('BJ') ? 'books' : 'maniax';
  return `https://www.dlsite.com/${site}/work/=/product_id/${code}.html`;
}
