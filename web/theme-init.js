// 明るい／暗いの選んだほうを、画面を描く前に当てる（app.js はモジュールなので、読むのが描いたあとになり、一瞬ちらつく）。
// 覚えていなければ何もしない（Windows の設定に合わせる）。保存できない環境でも動く
try {
  const t = localStorage.getItem('owned-theme');
  if (t === 'light' || t === 'dark') document.documentElement.dataset.theme = t;
} catch { /* 覚えられなくても動く */ }
