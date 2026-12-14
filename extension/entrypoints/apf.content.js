// Ludifolio：AS Patch Finder を AS のページと DLsite の作品ページで動かす。
// 先に Tampermonkey の GM_* の代わり（lib/apf-shim.js）を置いてから、本体（lib/apf.js）を始める。
import { installApfShim } from '../lib/apf-shim.js';
import { startApf } from '../lib/apf.js';

export default defineContentScript({
  matches: [
    'https://www.anime-sharing.com/search/*',
    'https://anime-sharing.com/search/*',
    'https://www.anime-sharing.com/forums/*',
    'https://anime-sharing.com/forums/*',
    'https://www.anime-sharing.com/threads/*',
    'https://anime-sharing.com/threads/*',
    'https://www.dlsite.com/*/work/=/product_id/*',
  ],
  runAt: 'document_idle',
  // WXT が「始まった」をページへ postMessage で知らせるのをやめる（ページのスクリプトに拡張機能の ID を見せない）
  noScriptStartedPostMessage: true,
  main() {
    installApfShim(self);
    startApf();
  },
});
