// Word Collector 库入口：供二进制与集成测试共享的模块集合。
// 注意：markdown.rs 文件仍留在仓库里（push_files 写不掉远程文件，删不掉），
// 但已从这里断开引用，不再被编译——Obsidian 功能已随 word-island 分支砍掉。
pub mod autostart;
pub mod collector;
pub mod commands;
pub mod config;
pub mod platform;
pub mod shortcut_conflict;
pub mod state;
pub mod store;
pub mod sync;
pub mod tray;
