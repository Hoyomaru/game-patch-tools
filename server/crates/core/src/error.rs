// 道順や中身の処理が返す失敗（HTTP の答えにするのは crates/bin の server.rs）

#[derive(Debug)]
pub enum ApiError {
    /// 利用者向けの文言（400 の { error }）
    User(String),
    /// バグ（中身を記録に書いて 500）
    Bug(String),
}
