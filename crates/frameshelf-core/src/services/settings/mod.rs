//! 应用级设置服务（`settings.json` 读写、字段清洗、旧字段换算与边界处理）。
//!
//! 设置文件默认位于 `%LOCALAPPDATA%\FrameShelf\settings.json`，字段与
//! [`crate::models::AppSettings`] 的顶层字段对应（严格 camelCase，含 `theme`）；
//! 已废弃的 `ffmpegPath` 字段读取时忽略、保存时不写出。
//!
//! 本模块把文件 IO 与纯逻辑分开：
//!
//! - [`AppSettingsService`] 负责路径、读取、损坏文件改名（`.bad`）与原子写入；
//! - [`sanitize`]、[`add_recent_library`]、[`remove_recent_library`] 是不访问文件的纯函数，
//!   便于调用方在任意时刻复用与单元测试。
//!
//! 文件不存在时 [`AppSettingsService::load`] 返回默认值；JSON 反序列化失败（确认损坏）时，
//! 把原文件改名为 `<文件名>.bad-<唯一标识>`（绝不覆盖已有备份）并返回默认值；
//! 读取失败（权限、共享冲突等 IO 错误）时文件保持原样，[`AppSettingsService::load_checked`]
//! 会把这种情况单独报告为 [`SettingsLoad::Unreadable`]，调用方据此避免覆盖原文件。
//!
//! [`AppSettingsService::save`] 先写同目录下的 `.<文件名>.<唯一标识>.tmp`，再原子改名覆盖目标，
//! 失败时清理临时文件并返回错误。
//!
//! 时间戳（`RecentLibrary.last_opened`）在模型中是 RFC 3339 文本；核心层不依赖时间库，
//! 所以 [`add_recent_library`] 由调用方通过 `now` 参数提供当前时间文本。
//! 默认路径只读取环境变量 `LOCALAPPDATA`，不调用 Windows API；变量缺失或为空时
//! [`AppSettingsService::default_path`] 返回 `None`。

mod paths;
mod recent;
mod sanitize;
mod service;

#[cfg(test)]
mod tests;

pub use recent::{MAX_RECENT_LIBRARIES, add_recent_library, remove_recent_library};
pub use sanitize::{MAX_STORED_WINDOW_SIZE, sanitize};
pub use service::{AppSettingsService, SettingsLoad};
