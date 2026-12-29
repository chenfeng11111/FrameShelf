//! 三段式版本号（转发自零依赖的 `frameshelf-version`）。
//!
//! 实现与单元测试都在 `frameshelf-version`；这里只保留 `frameshelf_core::version`
//! 这一既有路径，供领域层与界面层继续使用。

pub use frameshelf_version::{Version, current_version, current_version_text};
