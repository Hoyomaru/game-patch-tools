// 拡張機能のテスト（Vitest）。WxtVitest が wxt.config.ts を読み、chrome・browser を作り物（fakeBrowser）にし、
// defineBackground などを自動で import する
import { defineConfig } from 'vitest/config';
import { WxtVitest } from 'wxt/testing/vitest-plugin';

export default defineConfig({
  plugins: [WxtVitest()],
  test: {
    include: ['tests/**/*.test.js'],
  },
});
