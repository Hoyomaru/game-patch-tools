// Ludifolio：AS Patch Finder を AS のページと DLsite の作品ページで動かす（本体は lib/apf/）。
import { startApf } from '../lib/apf';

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
    startApf();
  },
});
