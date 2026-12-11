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

// 「セーブ」の欄：「3 件・11/30」（今年でなければ「2025/2/1」）。上限を超えるものは消さないことを書く。なければ空
export function saveText(saves, now = new Date()) {
  if (!saves) return '';
  if (saves.tooBig) return '多すぎます（消しません）';
  const d = new Date(saves.latest);
  if (Number.isNaN(d.getTime())) return `${saves.count} 件`;
  const day = d.getFullYear() === now.getFullYear() ? `${d.getMonth() + 1}/${d.getDate()}` : `${d.getFullYear()}/${d.getMonth() + 1}/${d.getDate()}`;
  return `${saves.count} 件・${day}`;
}

// 消すもの（marked）のうち、セーブのあるもの・上限を超えて消さないものの数
export function saveSummary(items, marked) {
  const sel = items.filter(it => marked.has(it.id) && it.saves);
  return { withSaves: sel.filter(it => !it.saves.tooBig).length, tooBig: sel.filter(it => it.saves.tooBig).length };
}

// 消したあとの、セーブについての知らせの行（何もなければ空の並び）
export function saveResultLines(r) {
  const lines = [];
  if (r.savesBackedUp) {
    const where = String(r.saveBackupDir || '').split(/[\\/]/).slice(-2).join('\\');
    lines.push(`セーブ：${r.savesBackedUp} 件のフォルダから退避しました（${where}）。` + (r.savesCopied ? `${r.savesCopied} 個のファイルを残すほうへ写しました。` : ''));
  }
  for (const n of r.saveNotes || []) lines.push(`・${n}`);
  return lines;
}

// 新しい版の取り込み：下見（POST /api/updates/new-version/preview の答え）と選んだ扱い（old: recycle / keep、archive: keep / recycle）から、
// 何が起きるかの行
export function importPlanLines(p, { old = 'recycle', archive = 'keep' } = {}) {
  const lines = [p.sourceIsArchive
    ? `${p.sourceName} を古い版の横に展開して、名前を「${p.newName}」にします。`
    : `${p.sourceName} を古い版の横へ移して、名前を「${p.newName}」にします。`];
  const sv = p.oldSaves;
  if (!sv) lines.push('古い版にセーブはありません。');
  else if (sv.tooBig) lines.push('古い版のセーブらしいものが多すぎるので、写しません' + (old === 'recycle' ? '（古い版も消しません）。' : '。'));
  else lines.push(old === 'recycle'
    ? `古い版のセーブ ${sv.count} 件を save-backups へ退避し、新しい版にセーブがなければ写します。`
    : `古い版のセーブ ${sv.count} 件を、新しい版にセーブがなければ写します。`);
  if (old === 'keep') lines.push(`古い版「${p.oldName}」は残します。`);
  else if (p.oldCanRecycle) lines.push(`古い版「${p.oldName}」はごみ箱へ送ります（ごみ箱から戻せます）。`);
  else lines.push(`古い版「${p.oldName}」はごみ箱が使えない場所にあるので、消すと元に戻せません。`);
  if (archive === 'recycle' && p.sourceIsArchive) {
    lines.push(p.sourceCanRecycle ? `うまくいったら、${p.sourceName} をごみ箱へ送ります。` : `${p.sourceName} はごみ箱が使えない場所なので、残します。`);
  }
  return lines;
}

// 新しい版の取り込み：終わったあとの知らせの行
export function importResultLines(r) {
  const oldText = r.oldRemoved ? (r.oldRecycled ? '古い版はごみ箱へ送りました。' : '古い版は消しました。')
    : r.oldMode === 'keep' ? '古い版は残してあります（いらなくなったら「重なった作品」で片付けられます）。' : '';
  const lines = [`「${r.newName}」を取り込みました。` + oldText];
  if (r.savesBackedUp) {
    const where = String(r.saveBackupDir || '').split(/[\\/]/).slice(-2).join('\\');
    lines.push(`セーブ：古い版から退避しました（${where}）。` + (r.savesCopied ? `${r.savesCopied} 個のファイルを新しい版へ写しました。` : ''));
  } else if (r.savesCopied) {
    lines.push(`セーブ：${r.savesCopied} 個のファイルを新しい版へ写しました。`);
  }
  if (r.archiveRemoved) lines.push('落としたアーカイブはごみ箱へ送りました。');
  for (const n of r.notes || []) lines.push(`・${n}`);
  return lines;
}

// その品に「消す」を付けてよいか（組の中で 1 つは残す）。もう付いているものは外せる
export function canMarkDelete(group, marked, id) {
  if (marked.has(id)) return true;
  return group.items.filter(it => it.id !== id && !marked.has(it.id)).length >= 1;
}

// ---------- 画面の土台（ページの中から出した計算） ----------

// URL の #/名前 から画面の名前を読む。names にないもの・なしは 'library'（メニューの先頭）
export function routeName(hash, names = null) {
  const m = String(hash || '').match(/^#\/(\w+)/);
  const name = m ? m[1] : 'library';
  return names && !names.includes(name) ? 'library' : name;
}

// # の後ろの ?key=値 を読む（なければ空。%xx が壊れていても空）
export function hashParam(hash, key) {
  const q = String(hash || '').split('?')[1];
  if (!q) return '';
  for (const part of q.split('&')) {
    const i = part.indexOf('=');
    if (i < 0 || part.slice(0, i) !== key) continue;
    try { return decodeURIComponent(part.slice(i + 1)); } catch { return ''; }
  }
  return '';
}

// リンクにしてよい URL（http・https だけ）。ほかは null（サーバーや TSV から来た値を、そのまま href にしない）
export function safeUrl(url) {
  const s = String(url ?? '').trim();
  return /^https?:\/\//i.test(s) ? s : null;
}

// 言葉で検索するページの URL（ブラウザで開く）。DLsite は空白を %20 にすると断るので + にする（+ そのものは %2B）
export function searchUrls(term) {
  const t = String(term ?? '').trim();
  if (!t) return null;
  const q = encodeURIComponent(t);
  return {
    dlsite: `https://www.dlsite.com/maniax/fsr/=/language/jp/keyword/${q.replace(/%20/g, '+')}/`,
    google: `https://www.google.com/search?q=${q}`,
  };
}

// 照らし合わせ直したあとの「消す」のチェック。prevRows（前の結果）があれば、判定が変わらなかった作品は
// 前のチェック（prevDel）のまま、変わった・新しい作品は最初の選び方（defaultDelete）。「持っていない」には付けない
export function keepChecks(rows, prevRows, prevDel) {
  const prev = prevRows ? new Map(prevRows.map(r => [r.code, r.status])) : null;
  return new Set(rows.filter(r => r.status !== 'notowned' &&
    (prev && prev.get(r.code) === r.status ? prevDel.has(r.code) : r.defaultDelete)).map(r => r.code));
}

// 消したときに空く容量（大きさがわからない -1 は数えない）
export function freedSize(items, marked) {
  return items.reduce((a, it) => a + (marked.has(it.id) ? Math.max(0, it.size) : 0), 0);
}

// 飛ばしたゲームフォルダの知らせ（見つからない・開けない）。どちらもなければ ''。
// missingTail は「見つからない」の文のあとに足す言葉（照らし合わせでは「持っていない」になったことを書く）
export function skippedDirsText(d, { missingTail = '', max = 10 } = {}) {
  const missing = d?.missingDirs || [];
  const bad = d?.unreadableDirs || [];
  const lines = [];
  if (missing.length) lines.push(`見つからないゲームフォルダ ${missing.length} か所を飛ばしました。ドライブがつながっているか確かめてください${missingTail}。`, ...missing);
  if (bad.length) {
    lines.push(`開けないフォルダ ${bad.length} か所を飛ばしました（権限がない・パスが長すぎる など）。この中の作品は判定できていません。`, ...bad.slice(0, max));
    if (bad.length > max) lines.push(`ほか ${bad.length - max} か所`);
  }
  return lines.join('\n');
}

// 長い一覧の最初の limit 行と、残りの数
export function limitRows(rows, limit) {
  return rows.length > limit ? { shown: rows.slice(0, limit), rest: rows.length - limit } : { shown: rows, rest: 0 };
}

// ブックマークの書き換えの結果の一言（Edge の拡張機能の手順のもの（edge）は、手順を進める側で作るので null）
export function bookmarkResultLine(x, verb) {
  const name = bookmarkFileLabel(x.file);
  if (x.kind === 'done') {
    const n = x.removed ?? x.count ?? 0;
    return `${name}：${n} 件${verb}` + (x.backup ? `（バックアップ：${String(x.backup).split(/[\\/]/).pop()}）` : '');
  }
  if (x.kind === 'skipped') return `${name}：${x.reason}`;
  if (x.kind === 'browserRunning') return `${name}：ブラウザ（${x.browsers.join(' / ')}）が起動中なので変えていません。終了してから、もう一度押してください。`;
  if (x.kind === 'needExtension') return `${name}：拡張機能が入っていないので、変えていません。`;
  return null;
}
