// 非同期の処理を 1 つずつ順に動かす（DOM を触らない）。画面と node のテストの両方から読み込みます。
// run(fn) は、前に渡した fn が終わって（失敗しても）から fn を動かし、fn の結果（か失敗）を返す。
// 使いみち：設定の保存のように、前の保存の結果をもとに次を作るものを、重なって送らないようにする
export function serial() {
  let last = Promise.resolve();
  return fn => {
    const p = last.then(() => fn());
    last = p.catch(() => {});
    return p;
  };
}
