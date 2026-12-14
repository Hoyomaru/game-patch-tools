// AS Patch Finder が service worker（entrypoints/background.ts）に頼む通信。
// 行き先は DLsite の更新情報の API と、Ludifolio（127.0.0.1）の /api/as-results だけ（ほかは background.ts が断る）。
// （前の版で Tampermonkey の GM_xmlhttpRequest の代わりをしていた apf-shim.js の通信の所を移したもの）
import { browser } from 'wxt/browser';

// content script から service worker への頼み（type: 'apf-fetch'）
export interface ApfFetchRequest {
  type: 'apf-fetch';
  method: string;
  url: string;
  headers: Record<string, string>;
  data: string | null;
  timeout: number;
}
// その答え。届いたら status と responseText、時間切れなら timeout、送れなければ error
export interface ApfFetchResponse {
  status?: number;
  responseText?: string;
  timeout?: boolean;
  error?: string;
}

export interface BgFetchOptions {
  method?: string;
  url: string;
  headers?: Record<string, string>;
  data?: string | null;
  timeout?: number;
}
// 頼んだ結果：届いた（load）・時間切れ（timeout）・届かなかった（error）
export type BgFetchResult =
  | { kind: 'load'; status: number; responseText: string }
  | { kind: 'timeout' }
  | { kind: 'error'; error: string };

export async function bgFetch(o: BgFetchOptions): Promise<BgFetchResult> {
  const req: ApfFetchRequest = {
    type: 'apf-fetch', method: o.method || 'GET', url: o.url, headers: o.headers || {},
    data: o.data == null ? null : String(o.data), timeout: o.timeout || 0,
  };
  let r: ApfFetchResponse | undefined;
  try { r = await browser.runtime.sendMessage(req); } catch (e) { return { kind: 'error', error: String(e) }; }
  if (r?.timeout) return { kind: 'timeout' };
  if (r && typeof r.status === 'number') return { kind: 'load', status: r.status, responseText: r.responseText || '' };
  return { kind: 'error', error: r?.error || '' };
}

// GET して JSON を読む。200 でなければ「HTTP 〇〇」、届かなければ network、時間切れなら timeout で失敗する
// T は読んだ JSON の形（確かめないので、読む側で ?. などを使う）
export async function bgGetJson<T>(url: string): Promise<T> {
  const r = await bgFetch({ method: 'GET', url, timeout: 15000 });
  if (r.kind === 'timeout') throw new Error('timeout');
  if (r.kind === 'error') throw new Error('network');
  if (r.status !== 200) throw new Error('HTTP ' + r.status);
  return JSON.parse(r.responseText) as T;
}
