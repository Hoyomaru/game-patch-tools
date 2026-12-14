// 拡張機能「Ludifolio」を WXT で組み立てる設定（npm run build → .output/chrome-mv3/）。
// manifest の版は package.json の version から入る。content script の matches・run_at は entrypoints/ の各ファイルに書く。
import { defineConfig } from 'wxt';

// Edge・Chrome で拡張機能の ID を決める公開鍵（3.1.0 で入れたもの）。
// 消す・作り直すと ID が変わり、使っている人の保存（AS Patch Finder の印など）が読めなくなる（repo_files.rs が確かめる）
const KEY =
  'MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA2dCVyKhldjzdq4Wa6T2fZS9llNyK8ZvqGzTwWVZ01+9JFcRqyGUhhYU1vhku4vslosVc776lgGx/ha/aXuKdVQgv5xShDS6S1ccCT6nbI3JaF54XKu5ZKPo+RVOghzlcyTyiQdp0zyTrsSzwBQkt3nIF7H9pRCKX+HHMh3jYiVw4olAHFSzwRa29gaqqdTiDm1L2fTUz91Tmrgydnu42ElQL0Xr5TmA0RMbYzoUWp+foWwu9nadnWrsdM3ZfifdPfIETrPvZs/8oNnrck32uiOIyu84MSk+0w/yE2Mt12JrWjwVEl4kqyK4z2D34ss7qli6bl80PoqMJq8DTfuf1wwIDAQAB';

export default defineConfig({
  manifest: ({ browser }) => ({
    name: 'Ludifolio',
    description:
      'AS Patch Finder（AS の検索結果の整理・自動検索・印）と、Ludifolio から頼まれたお気に入りの書き換え（ブックマーク係）。通信は DLsite の更新情報と、この PC の Ludifolio だけです。',
    ...(browser === 'firefox' ? {} : { key: KEY }),
    icons: {
      16: 'icons/icon16.png',
      32: 'icons/icon32.png',
      48: 'icons/icon48.png',
      128: 'icons/icon128.png',
    },
    permissions: ['bookmarks', 'storage', 'unlimitedStorage'],
    host_permissions: ['https://www.dlsite.com/*', 'http://127.0.0.1/*'],
  }),
  // 縮めない（Edge の開発者ツールで、エラーの場所をそのまま読めるように）
  vite: () => ({ build: { minify: false } }),
});
