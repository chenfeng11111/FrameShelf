//! 纯业务规则：批量重命名、文件夹树、查重分组、标签分组、窗口尺寸、缩略图指纹等。
//!
//! 规则模块只依赖标准库、`models` 与 `error`，不依赖存储层或任何平台 API，便于单独测试与复用。
//! 需要名称比较的规则通过参数注入比较器；Windows 平台正式实现（`StrCmpLogicalW`、区域文化比较）
//! 由 `frameshelf-platform-win` 提供，`natural_sort` 里的纯 Rust 实现只是可移植的近似。

pub mod batch_rename;
pub mod browse_drop;
pub mod browse_zoom;
pub mod column_ratios;
pub mod duplicate_grouping;
pub mod folder_tree;
pub mod format;
pub mod media_formats;
pub mod metadata_index;
pub mod natural_sort;
pub mod playback_rates;
pub mod rating_note;
pub mod reveal;
pub mod tag_group;
pub mod thumbnail_fingerprint;
pub mod window_size;
