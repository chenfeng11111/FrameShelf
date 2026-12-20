//! 领域模型：资源库、媒体记录、元数据、查询、标签、导入/查重结果与应用设置。
//!
//! 由归档 WPF 实现 `legacy/wpf/src/FrameShelf.App/Models/` 逐文件移植，
//! 每个旧文件对应一个 snake_case 模块，并在此统一 re-export。

pub mod app_settings;
pub mod duplicate_scan_models;
pub mod folder_entry;
pub mod folder_order_state;
pub mod import_models;
pub mod library;
pub mod library_manifest;
pub mod media_item;
pub mod media_kind;
pub mod media_location_kind;
pub mod media_marker;
pub mod media_metadata;
pub mod media_operation_progress;
pub mod media_query;
pub mod media_record;
pub mod media_removal_result;
pub mod move_result;
pub mod tag;
pub mod tag_group;

pub use app_settings::{AppSettings, AppTheme, RecentLibrary, WindowSize};
pub use duplicate_scan_models::{
    DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind, DuplicateScanOptions,
    DuplicateScanProgress, DuplicateScanResult, DuplicateScanStage, VideoDurationEntry,
};
pub use folder_entry::FolderEntry;
pub use folder_order_state::{FolderOrderState, FolderSortMode};
pub use import_models::{ImportMode, ImportProgress, ImportRequest, ImportResult};
pub use library::Library;
pub use library_manifest::LibraryManifest;
pub use media_item::MediaItem;
pub use media_kind::MediaKind;
pub use media_location_kind::MediaLocationKind;
pub use media_marker::MediaMarker;
pub use media_metadata::MediaMetadata;
pub use media_operation_progress::MediaOperationProgress;
pub use media_query::{MediaQuery, MediaSortField, SortDirection, TagMatchMode};
pub use media_record::MediaRecord;
pub use media_removal_result::MediaRemovalResult;
pub use move_result::MoveResult;
pub use tag::Tag;
pub use tag_group::TagGroup;

// 批量重命名结果定义在规则模块中（旧版位于 Models/BatchRenameResult.cs），这里按旧版的归属 re-export。
pub use crate::rules::batch_rename::BatchRenameResult;
