// DLsite の作品ページ：ASの検索結果を出す
import { addCss, addStyle, badge, el, fmtDate } from './dom';
import { compareLocal, rankThreads } from './parse';
import { type ApfContext, changeText, cmpBadge, listOf, localOf, MARK_TEXT, markOf, workBadges } from './works';

const dlsiteCss = `
  .apf-dl{position:fixed;right:12px;bottom:12px;z-index:2147483000;max-width:420px;padding:8px 10px;
    background:#fff;color:#111;border:1px solid #9ca3af;border-radius:8px;box-shadow:0 4px 16px rgba(0,0,0,.25);
    font:12px/1.6 system-ui,"Yu Gothic UI",sans-serif}
  .apf-dl a{color:#1d4ed8;word-break:break-all}
  .apf-dl .apf-dl-head{display:flex;gap:6px;align-items:center;font-weight:bold;margin-bottom:4px}
  .apf-dl .apf-dl-x{margin-left:auto;cursor:pointer;border:0;background:transparent;font-size:16px;line-height:1;color:inherit}
  .apf-dl .apf-weak{opacity:.65}
  .apf-dl .apf-new{background:#c2410c;color:#fff;border-color:#c2410c;font-weight:bold}
`;

export function showDlsiteBox(ctx: ApfContext): void {
  const m = location.pathname.match(/product_id\/((?:RJ|VJ|BJ|RE)\d{6,8})/i);
  if (!m) return;
  const code = m[1].toUpperCase();
  const r = ctx.data.auto.results[code];
  // どちらのリストにも入っておらず、検索もしていない作品では何も出さない
  if (!listOf(ctx, code) && !r) return;
  addStyle();
  addCss(dlsiteCss);
  const mk = markOf(ctx, code), local = localOf(ctx, code);
  const revs = ctx.revs.cached(code);
  const rk = r?.threads.length ? rankThreads(r.threads, revs) : null;
  const t = rk?.latest;
  const box = el('div', { class: 'apf-dl' },
    el('div', { class: 'apf-dl-head' }, 'AS Patch Finder', ...workBadges(ctx, code),
      el('button', { type: 'button', class: 'apf-dl-x', title: '閉じる', onclick: () => box.remove() }, '×')),
    !r ? el('div', {}, 'まだASで検索していません。')
      : r.error ? el('div', {}, `前回の検索はエラーでした（${fmtDate(r.at / 1000)}）。`)
      : !rk ? el('div', {}, `ASで見つかりませんでした（${fmtDate(r.at / 1000)}に検索）。`)
      : el('div', {}, `ASのスレッド ${r.threads.length}件（${fmtDate(r.at / 1000)}に検索）`),
    r?.changes ? el('div', {}, badge(changeText(r.changes), 'apf-new')) : null,
    t ? el('div', {}, '最新: ', el('a', { href: t.url, target: '_blank', rel: 'noopener noreferrer' }, t.title), ' ',
      t.version ? badge('v' + t.version, 'apf-ver') : t.dateVer ? badge('日付版 ' + t.dateVer, 'apf-ver') : null, ' ',
      t.isPatch ? badge('パッチ/翻訳') : null) : null,
    t && local ? el('div', {}, cmpBadge(compareLocal(local, t, revs), local, t)) : null,
    !t && local ? el('div', { class: 'apf-weak' }, `手元の版: ${local}`) : null,
    el('div', {}, el('a', { href: `https://www.anime-sharing.com/search/search?keywords=${code}`, target: '_blank', rel: 'noopener noreferrer' }, 'ASで検索'),
      el('span', { class: 'apf-weak' }, mk ? `　${MARK_TEXT[mk]}` : '')));
  document.body.appendChild(box);
}
