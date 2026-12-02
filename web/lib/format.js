// 表示の形を作る関数（DOM を触らない）。画面と node のテストの両方から読み込みます。

// 版の書き方をそろえる：フォルダ名から読んだ数字だけの版（1.02）に v を付ける。日付（2026-11-20）と v・Ver 付きはそのまま
export function verText(v) {
  const s = String(v ?? '').trim();
  if (!s) return '';
  if (/^\d{4}-\d{2}-\d{2}$/.test(s) || !/^\d/.test(s)) return s;
  return 'v' + s;
}

// 「手元 → AS の最新」。分からない方は —
export function versionArrow(local, latest) {
  return `${verText(local) || '—'} → ${verText(latest) || '—'}`;
}

// 版を直すボタンの文言
export function fixLabel(suggested) {
  return suggested ? `版を ${suggested} に` : '版を入れる…';
}

const pad2 = n => String(n).padStart(2, '0');
const sameDay = (a, b) => a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();

// 「今日 9:05」「昨日 21:10」「11/20 8:00」「2025/11/20 8:00」
export function whenText(iso, now = new Date()) {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  const time = `${d.getHours()}:${pad2(d.getMinutes())}`;
  if (sameDay(d, now)) return `今日 ${time}`;
  const y = new Date(now); y.setDate(now.getDate() - 1);
  if (sameDay(d, y)) return `昨日 ${time}`;
  const md = `${d.getMonth() + 1}/${d.getDate()}`;
  return d.getFullYear() === now.getFullYear() ? `${md} ${time}` : `${d.getFullYear()}/${md} ${time}`;
}

// 全角半角・大文字小文字をそろえる
export const fold = s => String(s ?? '').normalize('NFKC').toLowerCase();

// 作品名・RJ 番号・フォルダ名に、絞り込みの言葉を含む行
export function filterRows(rows, text) {
  const q = fold(text).trim();
  if (!q) return rows;
  return rows.filter(r => [r.title, r.code, r.name].some(v => fold(v).includes(q)));
}

// 直した行は後ろへ（それぞれの中の順は保つ）
export function sortRows(rows) {
  return [...rows.filter(r => !r.fixed), ...rows.filter(r => r.fixed)];
}

// 更新の画面に何を出すか
//   start: AS の結果がまだない / needOwned: 結果はあるが持っている作品をまだ集めていない（TSV を先に読み込んだなど）
//   none: 新しい版がある作品はない / list: 一覧
export function updatesView(d) {
  if (!d?.hasResults) return 'start';
  if (!d.ownedCount) return 'needOwned';
  return d.rows?.length ? 'list' : 'none';
}

// ---------- 照らし合わせ ----------

const STATUS = { owned: '持っている', maybe: 'たぶん持っている', notowned: '持っていない' };
export const statusLabel = s => STATUS[s] || '';

// 似かたを言葉に：一致（RJ番号・作品名が同じ）／高い／中（判定の厳しさ以上）／低い
export function scoreWord(score, threshold) {
  const v = Number(score) || 0;
  if (v <= 0) return '';
  if (v >= 0.999) return '一致';
  if (v >= 0.85) return '高い';
  if (v >= threshold) return '中';
  return '低い';
}

export function checkSummary(rows) {
  const n = { owned: 0, maybe: 0, notowned: 0 };
  for (const r of rows) if (r.status in n) n[r.status]++;
  return n;
}

const ORDER = { owned: 0, maybe: 1, notowned: 2 };
export function sortCheckRows(rows) {
  return [...rows].sort((a, b) => (ORDER[a.status] - ORDER[b.status]) || ((b.score || 0) - (a.score || 0)));
}

// ブックマークのファイルの呼び名（Edge・Chrome はプロフィールの名前、ほかはパスのまま）
export function bookmarkFileLabel(path) {
  const m = String(path || '').match(/\\(Microsoft\\Edge|Google\\Chrome)\\User Data\\([^\\]+)\\Bookmarks$/i);
  return m ? `${/Edge/i.test(m[1]) ? 'Edge' : 'Chrome'}（${m[2]}）` : String(path || '');
}

// ---------- 重なった作品 ----------

// 大きさを「1.2 GB」「850 MB」「12 KB」の形に（分からなければ ?）
export function sizeText(n) {
  const v = Number(n);
  if (!Number.isFinite(v) || v < 0) return '?';
  const KB = 1024, MB = KB * 1024, GB = MB * 1024;
  if (v >= GB) return `${(v / GB).toFixed(1)} GB`;
  if (v >= MB) return `${Math.round(v / MB)} MB`;
  return `${Math.ceil(v / KB)} KB`;
}

// その品に「消す」を付けてよいか（組の中で 1 つは残す）。もう付いているものは外せる
export function canMarkDelete(group, marked, id) {
  if (marked.has(id)) return true;
  return group.items.filter(it => it.id !== id && !marked.has(it.id)).length >= 1;
}
