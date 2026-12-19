//! Windows 原生能力：Shell 缩略图、回收站、自然排序、默认程序打开与窗口辅助。
//!
//! 本 crate 实现 [`frameshelf_core::traits`] 中定义的平台能力抽象：
//!
//! - [`WindowsRecycleBin`]：在专用 STA 线程上用 `IFileOperation` 把文件/目录送入回收站；
//! - [`ShellThumbnailGenerator`]：在常驻 STA 工作线程上用 `IShellItemImageFactory` 生成 JPEG 缩略图；
//! - [`WindowsNameComparer`]：用 `StrCmpLogicalW` 实现与旧版一致的自然排序；
//! - [`open_path`] / [`reveal_path`]：用 `ShellExecuteW` 以默认程序打开文件或在资源管理器中定位；
//! - [`window`]：窗口相关辅助能力（占位，界面层后续实现）。

pub mod natural_sort;
pub mod recycle_bin;
pub mod shell_open;
pub mod shell_thumbnails;
pub mod single_instance;
pub mod window;

pub use natural_sort::WindowsNameComparer;
pub use recycle_bin::WindowsRecycleBin;
pub use shell_open::{open_path, reveal_path};
pub use shell_thumbnails::ShellThumbnailGenerator;
pub use single_instance::{
    SingleInstanceGuard, activate_existing_instance, find_window_by_title_prefix,
};
pub use window::{
    ChildHostWindow, bring_to_front, client_size, is_window, parent_window, window_rect,
};
