// 裏の処理を始めて（または id のわかっている処理の）様子を、終わるまで聞き続ける（DOM を触らない）。
// 画面（app.js の runJob・読み込み直したときの続き）と node のテストの両方から読み込みます。
//
// followJob({ start | id, get, cancel, sleep, onUpdate, interval, maxFailures }) → { promise, requestCancel, id, cancelRequested }
//   start(): 処理を始めて id を返す。id を渡したときは始めずに様子だけ聞く
//   get(id): 様子（{ state, message, done, total, result, error }）を返す。失敗は status 付きの Error
//   cancel(id): 「やめる」を頼む
//   promise: done なら result。やめた・失敗した・見失ったときは JobError（status: 'cancelled' | 'failed' | 'lost' | 通信の status）
//
// - 「やめる」は id が来る前に押されても覚えておき、id が来たらすぐ送る
// - 様子を聞く通信の失敗（届かない・5xx）は、間をあけて聞き続ける。maxFailures 回続いたらあきらめる
// - 404（サーバーがその処理を知らない：起動し直したなど）と、そのほかの 4xx（合言葉が古いなど）は、やり直さない

export class JobError extends Error {
  constructor(message, status) { super(message); this.status = status; }
}

// 失敗が n 回続いたあとの待ち時間（ms）。倍々に延ばし、5 秒で止める
export function retryDelay(n, interval) {
  return Math.min(5000, interval * 2 ** n);
}

const retryable = e => !e || e.status === 0 || e.status === undefined || (typeof e.status === 'number' && e.status >= 500);

export function followJob({ start, id: knownId = null, get, cancel, sleep, onUpdate = () => {}, interval = 500, maxFailures = 20 }) {
  let id = knownId;
  let wantCancel = false, cancelSent = false;

  const sendCancel = () => {
    if (!wantCancel || cancelSent || !id) return;
    cancelSent = true;
    Promise.resolve().then(() => cancel(id)).catch(() => { /* 終わっていれば何もしない */ });
  };

  const promise = (async () => {
    if (!id) id = await start();
    sendCancel();
    let failures = 0;
    for (;;) {
      await sleep(failures ? retryDelay(failures, interval) : interval);
      let j;
      try {
        j = await get(id);
      } catch (e) {
        if (e?.status === 404) throw new JobError('この処理が見つかりません（所持チェックを起動し直したときなど）。もう一度やり直してください。', 'failed');
        if (!retryable(e)) throw e;
        if (++failures > maxFailures) throw new JobError('所持チェックのサーバーと連絡が取れなくなったので、処理の様子がわかりません。', 'lost');
        continue;
      }
      failures = 0;
      onUpdate(j);
      if (j.state === 'done') return j.result;
      if (j.state === 'cancelled') throw new JobError('やめました。', 'cancelled');
      if (j.state === 'failed') throw new JobError(j.error || 'うまくいきませんでした。', 'failed');
    }
  })();

  return {
    promise,
    id: () => id,
    cancelRequested: () => wantCancel,
    requestCancel() { wantCancel = true; sendCancel(); },
  };
}
