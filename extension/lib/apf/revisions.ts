// DLsite の更新情報（取得と保存）。
// バージョン番号と日付版が混ざっていて比べられない作品だけ取りに行く（1件500バイトほど）。結果は7日間使い回す
import { bgGetJson } from './fetch';
import { parseRevisions } from './parse';
import { type ApfData, REV_KEY } from './store';
import type { ApfRevCache, ApfRevision } from './types';

const REV_DAYS = 7;
// DLsite の API（fetchRevision）の答えの 1 ページ
type RevisionItem = { release_date?: string; info?: string };
interface RevisionPage { success?: boolean; more?: boolean; list?: RevisionItem[] }
const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));

export class Revisions {
  private store: Record<string, ApfRevCache>;
  // 何件頼まれても1件ずつ、DLsite への問い合わせは1秒以上あけて行う
  private queue: Promise<unknown> = Promise.resolve();
  private last = 0;

  constructor(private readonly data: ApfData) {
    this.store = data.readMap<ApfRevCache>(REV_KEY);
  }

  // 保存済みの更新情報（古くても使う。なければ null）
  cached(code: string): ApfRevision[] | null {
    return this.store[code]?.revs || null;
  }
  fresh(code: string): boolean {
    const c = this.store[code];
    return !!c && Date.now() - c.at < REV_DAYS * 86400000;
  }

  // 作品コードの更新情報を取る（保存済みで新しければそれを使う）
  get(code: string): Promise<ApfRevision[] | null> {
    if (this.fresh(code)) return Promise.resolve(this.cached(code));
    const job = this.queue.then(async () => {
      if (this.fresh(code)) return this.cached(code);
      const list: RevisionItem[] = [];
      for (let page = 1; page <= 5; page++) {
        const gap = 1000 - (Date.now() - this.last);
        if (gap > 0) await pause(gap);
        this.last = Date.now();
        const j = await bgGetJson<RevisionPage | null>(`https://www.dlsite.com/api/product/maniax/fetchRevision?product_id=${encodeURIComponent(code)}&page=${page}&locale=ja_JP`);
        if (!j?.success) throw new Error('DLsite の更新情報を読めませんでした');
        list.push(...(j.list || []));
        if (!j.more) break;
      }
      const revs = parseRevisions(list);
      // ほかのタブが取った分を消さないよう、読み直してから 1 件だけ足す
      this.store = this.data.updateMap<ApfRevCache>(REV_KEY, code, { at: Date.now(), revs });
      return revs;
    });
    this.queue = job.catch(() => {});
    return job;
  }
}
