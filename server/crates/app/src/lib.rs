// Ludifolio の App の状態と操作：画面が呼ぶ型のある操作（server::run）・HTTP の 3 本（Incoming → Outgoing の dispatch）・裏の処理の後始末・終わり方の見張り。
// HTTP の部品は持たない（受け口は crates/http）。中身（判定など）は crates/core

pub mod args;
pub mod bookmark_tools;
pub mod check;
pub mod edge_restore;
pub mod import;
pub mod library;
pub mod relocate;
pub mod server;
pub mod settings;
pub mod shell;
#[cfg(test)]
mod testutil;
pub mod tools;
pub mod updates;
pub mod version_check;
pub mod watch;
pub mod web;
pub mod winsys;

// 中身は crates/core（owned_core）。今までどおり crate::title のように呼べるようにする
pub use owned_core::jobs;
use owned_core::{bookmark_file, covers, dedupe, fsx, identify, owned, playtime, rename, stores, title, values, wishlist};
