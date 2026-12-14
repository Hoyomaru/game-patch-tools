// AS のフォーラム・スレッドのページ：持っている／気になる作品に印を付ける
import { addStyle, el } from './dom';
import { parseCode } from './parse';
import { type ApfContext, listOf, markButtons, markOf, workBadges } from './works';

export function markForumPage(ctx: ApfContext): void {
  addStyle();
  const codeIn = (...ss: (string | null | undefined)[]) => { for (const s of ss) { const c = s && parseCode(s); if (c) return c; } return null; };
  const safeDecode = (s: string) => { try { return decodeURIComponent(s); } catch { return s; } };
  // スレッドの一覧
  for (const item of document.querySelectorAll('.structItem--thread')) {
    const t = item.querySelector('.structItem-title');
    const a = t?.querySelector('a[href^="/threads/"]');
    if (!t || !a || t.querySelector('.apf-fb')) continue;
    const code = codeIn(a.textContent, item.querySelector<HTMLAnchorElement>('a.thread-thumbnail-link')?.title, safeDecode(a.getAttribute('href') || ''));
    const bs = code ? workBadges(ctx, code) : [];
    if (bs.length) t.append(el('span', { class: 'apf-fb' }, ' ', ...bs));
  }
  // スレッドのページ：見出しの横に印と、「確認済み」「見送り」のボタン
  const h1 = document.querySelector('h1.p-title-value');
  if (h1 && !document.querySelector('.apf-fb-thread')) {
    const code = codeIn(h1.textContent, safeDecode(location.pathname));
    if (!code || (!listOf(ctx, code) && !ctx.data.auto.results[code])) return;
    const box = el('div', { class: 'apf-fb-thread apf-badges' });
    const draw = () => box.replaceChildren(...workBadges(ctx, code), ...markButtons(ctx, code, markOf(ctx, code), draw));
    draw();
    h1.after(box);
  }
}
