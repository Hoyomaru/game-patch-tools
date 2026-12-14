// 拡張機能（edge-extension/）の型の確かめ（tsc。tsconfig.json）に使う型。
// @types/chrome を入れず（package.json を作らないため）、拡張機能が使う所だけをここに書く。
// 拡張機能が使う chrome.* や GM_* を増やしたら、ここにも足す。
// 下の半分は、ファイルをまたいで使うデータの形（ブックマーク係の頼み・AS Patch Finder の保存など）。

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
    // 頼みを送ってきた所（content script ならその拡張機能の ID とページの URL）
    interface MessageSender {
      id?: string;
      url?: string;
    }
    const id: string;
    const lastError: { message?: string } | undefined;
    function getManifest(): { version: string; [k: string]: unknown };
    function sendMessage(message: unknown): Promise<any>;
    function sendMessage(message: unknown, cb: (res: any) => void): void;
    namespace onMessage {
      // 答えを後で返すときは true を返す
      function addListener(cb: (msg: any, sender: MessageSender, sendResponse: (res?: unknown) => void) => boolean | void): void;
    }
  }
  namespace bookmarks {
    interface BookmarkTreeNode {
      id: string;
      parentId?: string;
      title: string;
      url?: string;
      children?: BookmarkTreeNode[];
    }
    function getTree(): Promise<BookmarkTreeNode[]>;
    function remove(id: string): Promise<void>;
    function create(bookmark: { parentId?: string; title?: string; url?: string }): Promise<BookmarkTreeNode>;
    function move(id: string, destination: { parentId?: string; index?: number }): Promise<BookmarkTreeNode>;
  }
}

// service worker（background.js）で ops.js を読む
declare function importScripts(...urls: string[]): void;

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

// apf-shim.js が background.js に頼む通信（type: 'apf-fetch'）と、その答え
interface ApfFetchRequest {
  type: 'apf-fetch';
  method: string;
  url: string;
  headers: Record<string, string>;
  data: string | null;
  timeout: number;
}
// 届いたら status と responseText、時間切れなら timeout、送れなければ error
interface ApfFetchResponse {
  status?: number;
  responseText?: string;
  timeout?: boolean;
  error?: string;
}

// ---------- ブックマーク係（ops.js・content.js・background.js） ----------
// Ludifolio が URL の #gpt-bookmarks= に入れて渡す中身（ops.js の parsePayload が読んだあと）
interface BookmarkPayload {
  v: 1;
  op: 'delete' | 'add' | 'move';
  folder: string;
  root: number;
  codes: string[];
  // 足す作品。中身はまだ確かめていない（planOps が確かめる）
  items: { code?: unknown; url?: unknown; title?: unknown }[];
  sub: string;
}
// 何をするか（ops.js の planOps が決める。書き換えはしない）
interface BookmarkPlan {
  folderLabel: string;
  remove: string[];
  add: { title: string; url: string }[];
  move: string[];
  createSub: boolean;
  names: string[];
  error?: string;
  parentId?: string;
  sub?: string;
  subId?: string;
}
// 書き換えた数
interface BookmarkDone {
  removed: number;
  added: number;
  moved: number;
  failed: number;
}
// content.js が background.js に頼むこと
interface BookmarkRequest {
  type: 'plan' | 'apply';
  hash: string;
}
// その答え（plan なら plan、apply なら plan と done。だめなら error）
interface BookmarkResponse {
  plan?: BookmarkPlan;
  done?: BookmarkDone;
  error?: string;
}
// ops.js が置く
interface GptBookmarkOpsApi {
  parsePayload(hash: unknown): BookmarkPayload | null;
  codeOf(url: unknown): string;
  findFolders(tree: chrome.bookmarks.BookmarkTreeNode[], path: string, rootIndex?: number): chrome.bookmarks.BookmarkTreeNode[];
  planOps(tree: chrome.bookmarks.BookmarkTreeNode[], payload: BookmarkPayload): BookmarkPlan;
  namesText(names: string[], limit?: number): string;
  resultText(op: BookmarkPayload['op'], done: BookmarkDone, plan: BookmarkPlan): string;
  isTrustedSender(sender: chrome.runtime.MessageSender, extensionId: string): boolean;
}

// ---------- AS Patch Finder（apf.js）のデータ ----------
// 版の情報（タイトルから読んだもの）
interface ApfVersion {
  version: string | null;
  dateVer: string | null;
}
// 新しさを比べられるもの（検索結果の行・保存したスレッド）
interface ApfComparable extends ApfVersion {
  posted: number;
  lastDate?: string | null;
  revDate?: string | null;
}
// 検索結果のページの 1 行（apf.js の analyze が作る）
interface ApfRow extends ApfComparable {
  li: HTMLElement;
  title: string;
  dates: string[];
  href: string;
  code: string | null;
  isPatch: boolean;
  isRequest: boolean;
  origIndex: number;
  lastDate: string | null;
  group: string;
  weak?: boolean;
  isLatest?: boolean;
  groupSize?: number;
}
// DLsite の更新情報 1 件（新しい順に並べて持つ）
interface ApfRevision {
  date: string;
  version: string | null;
}
// 自動検索で見つけたスレッド（保存する形）
interface ApfThread {
  url: string;
  title: string;
  kind: 'thread' | 'post';
  forum: string;
  posted: number;
  hasCode: boolean;
  byTitle?: boolean;
}
// 保存したスレッドに、タイトルから読んだ版の情報を付けたもの（表示のたびに作る）
interface ApfThreadInfo extends ApfThread, ApfComparable {
  lastDate: string | null;
  isPatch: boolean;
  isRequest: boolean;
  isLatest: boolean;
  revDate: string | null;
}
// 1 作品分のスレッドを並べ、最新を決めた結果
interface ApfRanked {
  list: ApfThreadInfo[];
  latest: ApfThreadInfo | null;
  basis: string;
  patchOnly: boolean;
  byTitle: boolean;
  count: number;
  mixed: boolean;
}
// 前回と比べて変わったこと（新着・更新の印）
interface ApfChanges {
  newCount: number;
  latestChanged: boolean;
  from: string;
  to: string;
  at?: number;
}
// 1 作品分の自動検索の結果
interface ApfResult {
  at: number;
  threads: ApfThread[];
  error?: string;
  okAt?: number;
  keyword?: string;
  changes?: ApfChanges;
}
type ApfListName = 'wish' | 'owned';
// 自動検索の保存（apf-auto）
interface ApfAuto {
  queue: string[];
  results: Record<string, ApfResult>;
  titles: Record<string, string>;
  useTitles: boolean;
  interval: number;
  staleDays: number;
  list: ApfListName;
  lists: Record<ApfListName, string[]>;
  // Ludifolio へ結果を送る先（Ludifolio から開いたときだけ。24 時間）
  returnTo?: { port: number; token: string; at: number } | null;
}
// 作品の印（apf-marks）と手元の版（apf-local）
interface ApfMark {
  s: 'done' | 'skip';
  at: number;
}
interface ApfLocal {
  v: string;
  src: 'folder' | 'hand';
}
// 手元の版と、AS の最新の版を比べた答え
type ApfLocalCmp = 'newer' | 'same' | 'older' | 'unknown';
// apf.js の el() に渡す属性。on〜 は出来事を受ける関数（target は入力の欄。input・select・textarea）、そのほかは属性の値
interface ApfElAttrs {
  [name: string]: any;
  [name: `on${string}`]: (e: Event & { target: HTMLInputElement }) => void;
}

interface WindowOrWorkerGlobalScope {
  // apf-shim.js が置く。apf.js は ready を待ってから動く
  GptApfShim: { ready: Promise<void> };
  GM_getValue: typeof GM_getValue;
  GM_setValue: typeof GM_setValue;
  GM_xmlhttpRequest: typeof GM_xmlhttpRequest;
  // ops.js が置く（content.js・background.js が使う）
  GptBookmarkOps: GptBookmarkOpsApi;
  // ext-version.js が置く（テストが使う）
  GptExtVersion: {
    compareVersions(a: string, b: string): number;
    splitExt(hash: string): { hash: string; want: string | null };
  };
}

interface HTMLElement {
  // apf.js の analyze が、検索結果の行に読んだ結果を持たせる
  _apf?: ApfRow;
  // apf.js が「作品ごと」の並びで、作品の見出しの行に、その作品の行をまとめて持たせる
  _apfGroup?: ApfRow[];
}
