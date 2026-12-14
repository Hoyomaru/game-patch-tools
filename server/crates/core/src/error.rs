// 操作や中身の処理が返す失敗（画面に出す文言・HTTP の答えにするのは crates/app の server.rs）

#[derive(Debug)]
pub enum ApiError {
    /// 利用者向けの文言（400 の { error }）
    User(String),
    /// バグ（中身を記録に書いて 500）
    Bug(String),
}
