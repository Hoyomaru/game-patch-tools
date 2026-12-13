// Web の画面（web/pages/*.js）の書き方の決まりのテスト。DOM を使わず、ファイルの中身を見て確かめる。
// 実行: node --test "tests/*.test.js"（Node.js 22 以上）
'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const pagesDir = path.join(__dirname, '..', 'web', 'pages');
const pages = fs.readdirSync(pagesDir).filter(f => f.endsWith('.js'));

test('ブックマークの書き換えを待つ欄（opBox）は、画面を開いたときに 1 度だけ作る', () => {
  // runBookmarkWrite・makeAsk は、渡された欄に「済んだ／やめる」を出して押されるのを待つ。
  // 描き直しで欄を作り直すと、待っている欄が画面から外れて押せなくなり、処理が止まったままになる
  for (const f of pages) {
    const src = fs.readFileSync(path.join(pagesDir, f), 'utf8');
    if (!/\bopBox\b/.test(src)) continue;
    assert.ok(/\bconst opBox = el\(/.test(src), `${f}: opBox は const で 1 度だけ作る`);
    const reassigned = src.split(/\r?\n/).map((line, i) => [i + 1, line])
      .filter(([, line]) => /\bopBox\s*=(?!=)/.test(line) && !/\bconst opBox\s*=/.test(line));
    assert.deepEqual(reassigned.map(([n]) => `${f}:${n}`), [], `${f}: opBox を作り直している`);
  }
});

test('ページの寿命は ctx に任せる（自前の alive・タイマー・フォルダを開く処理を持たない）', () => {
  // ページを閉じたあとも待ち・帯・ポーリングが残っていた。止めるのは app.js の ctx（閉じると止まる）にまとめる
  for (const f of pages) {
    const src = fs.readFileSync(path.join(pagesDir, f), 'utf8');
    const bad = src.split(/\r?\n/).map((line, i) => [i + 1, line])
      .filter(([, line]) => /\bs\.alive\b|\balive\s*=|\bset(Interval|Timeout)\(|\bclear(Interval|Timeout)\(|async function openFolder|import \{[^}]*\b(api|toast|banner|clearBanner)\b[^}]*\} from '\.\.\/app\.js'/.test(line));
    assert.deepEqual(bad.map(([n, line]) => `${f}:${n}: ${line.trim()}`), []);
    assert.ok(/export function mount\w+\(root, ctx\)/.test(src), `${f}: mount(root, ctx) で開く`);
  }
});

test('確認の欄はページの寿命（ctx.signal）につなぐ', () => {
  // つながないと、ページを閉じても答えを待ったまま残る
  for (const f of pages) {
    const src = fs.readFileSync(path.join(pagesDir, f), 'utf8');
    for (const m of src.matchAll(/makeAsk\(([^)]*)\)/g)) assert.match(m[1], /ctx\.signal/, `${f}: makeAsk(${m[1]})`);
    for (const m of src.matchAll(/runBookmarkWrite\(([\s\S]*?)\), opBox, '[^']+'(, ctx\.signal)?\)/g)) assert.ok(m[2], `${f}: runBookmarkWrite に ctx.signal を渡す`);
  }
});

test('更新の画面：版を書き換えるのは、下見して確かめた版だけ', () => {
  // 打ち込んでから下見（300ms あと）までの間に Enter を押すと、まだ確かめていない版で名前を変えていた
  const src = fs.readFileSync(path.join(pagesDir, 'updates.js'), 'utf8');
  assert.ok(!/rename\(r\.code,\s*input\.value\)/.test(src), 'updates.js: 欄の今の値で名前を変えている');
  assert.ok(/addEventListener\('input',\s*\(\)\s*=>\s*\{\s*invalidate\(\)/.test(src), 'updates.js: 打ち込んだらすぐ「名前を変える」を押せなくする');
});

test('403 の合言葉の理由は、サーバー（server/crates/bin/src/web.rs）と画面（app.js）で同じ文', () => {
  // 画面は理由の文で「起動し直して」を出すかを決める。片方だけ変えると、合言葉が古いときに案内が出なくなる
  const root = path.join(__dirname, '..');
  const server = fs.readFileSync(path.join(root, 'server', 'crates', 'bin', 'src', 'web.rs'), 'utf8');
  const app = fs.readFileSync(path.join(root, 'web', 'app.js'), 'utf8');
  const m = server.match(/status: 403,\s*reason: "([^"]*合言葉[^"]*)"/);
  assert.ok(m, 'server/crates/bin/src/web.rs に合言葉の 403 の理由がありません');
  assert.ok(app.includes(`data?.error === '${m[1]}'`), `app.js が「${m[1]}」で見分けていません`);
});

test('同じ文字のボタンが並ぶ行（戻す・取り込む・入れる）は、何のボタンかを aria-label に書く', () => {
  for (const f of ['rename.js', 'bookmarks.js', 'updates.js']) {
    const src = fs.readFileSync(path.join(pagesDir, f), 'utf8');
    const lines = src.split(/\r?\n/).filter(line => /el\('button'.*'(戻す…?|取り込む…|入れる…)'\)/.test(line));
    assert.ok(lines.length, `${f}: 対象のボタンが見つかりません`);
    for (const line of lines) assert.match(line, /'aria-label':/, `${f}: aria-label がない: ${line.trim().slice(0, 80)}`);
  }
});

test('重なった作品：「残り N 件も表示」で組を増やしたら、消す件数の帯も描き直す', () => {
  // 消す対象は画面に出している組だけなので、組を増やすと件数が変わる。帯が古いままだと、確認の件数と食い違う
  const src = fs.readFileSync(path.join(pagesDir, 'dedupe.js'), 'utf8');
  const m = src.match(/moreRows\(rest, \(\) => \{([^}]*)\}\)/);
  assert.ok(m, 'dedupe.js に moreRows の呼び出しが見つかりません');
  assert.match(m[1], /renderBar\(\)/);
});
