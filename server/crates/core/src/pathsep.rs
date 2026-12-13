//! パスの区切り。Windows は \、ほかの OS は /。
//! サーバーはパスを文字列のまま扱う（.NET の版から移した）ので、区切りはここの SEP を使う。
//! Windows での動きは前と同じ（SEP が \）。

/// この OS のパスの区切り
pub const SEP: char = std::path::MAIN_SEPARATOR;

/// この OS のパスの区切り（文字列）
pub const SEP_STR: &str = std::path::MAIN_SEPARATOR_STR;
