// 拡張機能（edge-extension/）の型の確かめ（tsc。tsconfig.json）に使う型。
// @types/chrome を入れず（package.json を作らないため）、拡張機能が使う所だけをここに書く。
// 拡張機能が使う chrome.* や GM_* を増やしたら、ここにも足す。

// ---------- chrome.*（Edge の拡張機能の API。使う所だけ） ----------
declare namespace chrome {
  namespace storage {
    interface StorageChange {
      oldValue?: unknown;
      newValue?: unknown;
    }
    namespace local {
      function get(keys: string | string[] | Record<string, unknown> | null): Promise<Record<string, unknown>>;
      function set(items: Record<string, unknown>): Promise<void>;
    }
    namespace onChanged {
      function addListener(cb: (changes: Record<string, StorageChange>, areaName: string) => void): void;
    }
  }
  namespace runtime {
    const id: string;
    const lastError: { message?: string } | undefined;
    function getManifest(): { version: string; [k: string]: unknown };
    function sendMessage(message: unknown): Promise<any>;
  }
}

// ---------- GM_*（Tampermonkey の代わり。apf-shim.js が作る） ----------
interface GmResponse {
  status: number;
  responseText: string;
}
interface GmRequest {
  method?: string;
  url: string;
  headers?: Record<string, string>;
  data?: unknown;
  timeout?: number;
  onload?: (r: GmResponse) => void;
  onerror?: (r: any) => void;
  ontimeout?: (r: any) => void;
}
declare function GM_getValue(key: string, def?: any): any;
declare function GM_setValue(key: string, value: unknown): void;
declare function GM_xmlhttpRequest(o: GmRequest): void;

// apf-shim.js が置く。apf.js は ready を待ってから動く
interface WindowOrWorkerGlobalScope {
  GptApfShim: { ready: Promise<void> };
}

// apf.js が「作品ごと」の並びで、作品の見出しの行に、その作品の行をまとめて持たせる
interface HTMLLIElement {
  _apfGroup?: any[];
}
