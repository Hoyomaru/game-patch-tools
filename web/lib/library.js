// ライブラリの画面の、絞り込み・並べ替え・表示の形を作る関数（DOM を触らない）。画面と node のテストの両方から読み込みます。
import { fold, verText } from './format.js';

// AS の結果の一言。key: new（新しい版あり）/ latest（AS にあり）/ none（AS になし）/ error / unchecked（未検索）/ ''（番号なし）
// patch: 翻訳・パッチあり
export function asState(it) {
  if (!it.code) return { key: '', label: '', patch: false };
  const a = it.as;
  if (!a) return { key: 'unchecked', label: '未検索', patch: false };
  const patch = !!a.patch;
  if (!a.found) {
    if (a.kind === 'なし') return { key: 'none', label: 'AS になし', patch };
    if (a.kind === 'エラー') return { key: 'error', label: '検索エラー', patch };
    return { key: 'unchecked', label: '未検索', patch };
  }
  if (a.cmp === '新しい版あり') return { key: 'new', label: `新しい版 ${verText(a.latest)}`.trim(), patch };
  return { key: 'latest', label: a.latest ? `最新 ${verText(a.latest)}` : 'AS にあり', patch };
}

// 絞り込みの種類（選択肢の順）
export const LIBRARY_SHOWS = [
  ['all', 'すべて'], ['new', '新しい版あり'], ['patch', '翻訳あり'], ['saves', 'セーブあり'],
  ['nocode', '番号なし'], ['archive', 'アーカイブ'], ['missing', '見つからない'],
];

const SHOW_TEST = {
  all: () => true,
  new: it => asState(it).key === 'new',
  patch: it => asState(it).patch,
  nocode: it => !it.code,
  saves: it => !!it.saves,
  archive: it => it.isArchive,
  missing: it => !it.exists,
};

// 言葉（作品名・フォルダ名・RJ 番号・メモ）・種類・印で絞り込む。mark: '' はすべて、'none' は印のないもの
export function filterLibrary(items, { text = '', show = 'all', mark = '' } = {}) {
  const q = fold(text).trim();
  const ok = SHOW_TEST[show] || SHOW_TEST.all;
  return items.filter(it => {
    if (!ok(it)) return false;
    if (mark === 'none' ? it.mark : mark && it.mark !== mark) return false;
    return !q || [it.title, it.name, it.code, it.memo].some(v => fold(v).includes(q));
  });
}

// 種類ごとの数
export function libraryCounts(items) {
  const out = {};
  for (const [k] of LIBRARY_SHOWS) out[k] = items.filter(SHOW_TEST[k]).length;
  return out;
}

// 並べ替えの種類（選択肢の順）
export const LIBRARY_SORTS = [
  ['title', '作品名'], ['code', 'RJ 番号'], ['modified', '更新日（新しい順）'], ['save', 'セーブ（新しい順）'],
  ['size', '大きさ（大きい順）'], ['mark', '印'],
];

const MARK_ORDER = ['playing', 'later', 'cleared', 'dropped'];
const collator = new Intl.Collator('ja');
const byTitle = (a, b) => collator.compare(fold(a.title), fold(b.title));
const time = iso => { const t = Date.parse(iso || ''); return Number.isNaN(t) ? -Infinity : t; };
// 大きいものから。同じなら作品名
const desc = f => (a, b) => (f(b) - f(a)) || byTitle(a, b);

const SORTS = {
  title: byTitle,
  // 番号のあるものを番号順に、番号のないものは後ろに作品名の順
  code: (a, b) => (!a.code - !b.code) || (a.code < b.code ? -1 : a.code > b.code ? 1 : 0) || byTitle(a, b),
  size: desc(it => (it.size >= 0 ? it.size : -1)),
  modified: desc(it => time(it.modified)),
  save: desc(it => (it.saves ? time(it.saves.latest) : -Infinity)),
  mark: (a, b) => {
    const r = x => { const i = MARK_ORDER.indexOf(x.mark); return i < 0 ? MARK_ORDER.length : i; };
    return (r(a) - r(b)) || byTitle(a, b);
  },
};

// 並べ替えた新しい並び（元の並びは変えない）
export function sortLibrary(items, key) {
  const cmp = SORTS[key] || SORTS.title;
  return [...items].sort((a, b) => {
    const d = cmp(a, b);
    // -Infinity 同士の引き算は NaN になる。そのときは作品名で
    return Number.isNaN(d) ? byTitle(a, b) : d;
  });
}

// 表紙のない作品の頭文字。[RJ…]・【体験版】・(同人) のような前置きを飛ばし、全角半角をそろえて大文字に
export function coverInitial(title) {
  const s = String(title ?? '').normalize('NFKC').replace(/^(?:\s*(?:\[[^\]]*\]|【[^】]*】|\([^)]*\)))+\s*/u, '').trim();
  const c = Array.from(s)[0];
  return c ? c.toUpperCase() : '?';
}

// 印の名前（知らないもの・なしは空）
export function markLabel(marks, value) {
  return (marks || []).find(m => m.value === value)?.label || '';
}

// 「5 作品」「5 作品中 2 作品」
export function countText(shown, all) {
  return shown === all ? `${all} 作品` : `${all} 作品中 ${shown} 作品`;
}
