//! 平台与外部能力抽象（Shell、播放器、缩略图等），由平台/媒体 crate 实现。
//!
//! 其中 [`LibraryBackend`] 抽象资源库数据访问：本地实现是 SQLite + 文件系统
//! （见 [`crate::store::SqliteLibraryStore`]），后续可替换为局域网远端实现（HTTP 服务端 / Android 客户端）。
//! 为便于远端协议传输，trait 的参数与返回值只使用 [`crate::models`] 中可序列化的模型与
//! [`crate::error::Result`]，不暴露任何 SQLite 类型。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cancel::CancelToken;
use crate::error::Result;
use crate::models::{
    FolderEntry, FolderOrderState, Library, MediaKind, MediaMarker, MediaMetadata, MediaQuery,
    MediaRecord, Tag, TagGroup, VideoDurationEntry,
};

/// 媒体文件的可定位来源（Phase 6 预留）：本地文件路径或后续局域网/远程 URL。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum MediaLocation {
    /// 本地文件路径。
    Local(PathBuf),
    /// 远程 URL（后续 Android/局域网阶段使用）。
    Remote(String),
}

/// 把媒体记录解析为可访问来源的抽象（Phase 6 预留）。
///
/// 当前 Windows 本地实现为 [`LocalMediaSource`]；后续远端资源库可实现为返回
/// `http(s)` URL 的媒体源，浏览、预览与查重代码无需感知本地/远程差异。
pub trait MediaSource: Send + Sync {
    fn resolve(&self, library: &Library, record: &MediaRecord) -> MediaLocation;
}

/// 本地文件系统媒体源：复用 [`MediaRecord::resolve_path`] 语义。
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalMediaSource;

impl MediaSource for LocalMediaSource {
    fn resolve(&self, library: &Library, record: &MediaRecord) -> MediaLocation {
        MediaLocation::Local(record.resolve_path(library.root_path()))
    }
}

/// 一个已打开资源库的数据访问后端。
///
/// 实现必须可从多个线程并发调用（`Send + Sync`），并且保持对象安全，
/// 以便通过 `Arc<dyn LibraryBackend>` 在本地与远端实现之间切换。
///
/// 本地 [`crate::store::SqliteLibraryStore`] 用 SQLite + 文件系统实现；
/// 后续局域网远端实现只需实现本 trait，上层浏览、预览、查重与标签管理代码无需感知存储位置。
/// 所有方法都是阻塞调用；异步调用方应把调用放到自己的后台线程/任务中执行。
pub trait LibraryBackend: Send + Sync {
    /// 该存储所服务的资源库。
    fn library(&self) -> &Library;

    /// 按查询条件筛选、排序并返回媒体记录。
    fn query_media(&self, query: &MediaQuery) -> Result<Vec<MediaRecord>>;

    /// 返回符合查询条件的媒体记录数量。
    fn count_media(&self, query: &MediaQuery) -> Result<usize>;

    /// 返回 `scope` 中最多 `limit` 个 id 大于 `after_id` 且从未分析过的视频，按 id 升序。
    ///
    /// “从未分析”表现为 `media_metadata` 中缺少对应行。用最后一条记录的 id 继续迭代，
    /// 即使某个文件必须留到以后再处理，遍历也能继续推进。
    fn query_videos_without_metadata(
        &self,
        scope: &MediaQuery,
        after_id: i64,
        limit: i64,
    ) -> Result<Vec<MediaRecord>>;

    /// 返回 `scope` 中从未分析过的视频数量。
    fn count_videos_without_metadata(&self, scope: &MediaQuery) -> Result<usize>;

    /// 返回 `scope` 中的每个视频，附带已存时长（缺失时为 0）与分辨率，按时长、文件名排序。
    fn query_video_durations(&self, scope: &MediaQuery) -> Result<Vec<VideoDurationEntry>>;

    /// 插入记录并返回实际插入的记录及其 id。
    ///
    /// 若某记录的 `(location_kind, stored_path)` 已存在，则该记录会被静默跳过。
    fn add_media(&self, records: &[MediaRecord]) -> Result<Vec<MediaRecord>>;

    /// 删除给定 id 的媒体记录（级联删除元数据、标签关联与进度标记）。
    fn remove_media(&self, media_ids: &[i64]) -> Result<()>;

    /// 删除 `folder` 及其子文件夹中每个库内文件的记录，并返回被删除记录的 id。
    ///
    /// 外部引用文件永远不会被触碰。
    fn remove_media_in_folder(&self, folder: &str) -> Result<Vec<i64>>;

    /// 更新某个媒体项已记录的文件大小和最后写入时间。
    ///
    /// `media_id` 不存在时返回 [`crate::Error::NotFound`]。
    fn update_file_state(
        &self,
        media_id: i64,
        size_bytes: i64,
        last_write_time: &str,
    ) -> Result<()>;

    /// 资源库文件在资源库内部被移动后，更新其存储路径和文件夹。
    ///
    /// `media_id` 不存在时返回 [`crate::Error::NotFound`]。
    fn move_media(&self, media_id: i64, stored_path: &str, folder: &str) -> Result<()>;

    /// 资源库文件就地重命名后，更新其存储路径和文件名。
    ///
    /// `media_id` 不存在时返回 [`crate::Error::NotFound`]。
    fn rename_media(&self, media_id: i64, stored_path: &str, file_name: &str) -> Result<()>;

    /// 文件夹在磁盘上重命名后，改写 `old_folder` 及其子文件夹中每个库内文件的路径和文件夹。
    ///
    /// 返回更新的记录数；外部引用文件永远不会被触碰。
    fn rename_folder(&self, old_folder: &str, new_folder: &str) -> Result<usize>;

    /// 返回直接存储在每个文件夹中的媒体项数量。
    fn get_folders(&self) -> Result<Vec<FolderEntry>>;

    /// 返回文件夹树的排序模式以及顶层文件夹的手动顺序；从未记录过顺序时返回默认状态。
    fn get_folder_order(&self) -> Result<FolderOrderState>;

    /// 替换文件夹排序模式和已记录的顶层文件夹手动顺序。
    fn save_folder_order(&self, state: &FolderOrderState) -> Result<()>;

    /// 读取当前资源库的评分备注；未保存过时返回空字符串。
    fn get_rating_note(&self) -> Result<String>;

    /// 保存当前资源库的评分备注（去首尾空白并截断到规则上限）。
    fn save_rating_note(&self, note: &str) -> Result<()>;

    /// 设置给定媒体项的评分（0–5）。
    fn set_rating(&self, media_ids: &[i64], rating: i32) -> Result<()>;

    /// 返回所有标签，以及携带每个标签的媒体项数量。
    fn get_tags(&self) -> Result<Vec<Tag>>;

    /// 创建标签（`group_id` 为 `None` 时未分组）。
    ///
    /// 名称已被占用时返回 [`crate::Error::Invalid`]；分组不存在时同样返回错误。
    fn create_tag(&self, name: &str, group_id: Option<i64>) -> Result<Tag>;

    /// 重命名标签；名称已被占用时返回错误。
    fn rename_tag(&self, tag_id: i64, name: &str) -> Result<()>;

    /// 删除标签，并将其从所有媒体项中移除。
    fn delete_tag(&self, tag_id: i64) -> Result<()>;

    /// 返回所有标签分组，仅用于组织标签字典。
    fn get_tag_groups(&self) -> Result<Vec<TagGroup>>;

    /// 创建标签分组；名称为空或过长、或名称已被占用时返回错误。
    fn create_tag_group(&self, name: &str) -> Result<TagGroup>;

    /// 重命名标签分组；名称已被占用时返回错误。
    fn rename_tag_group(&self, group_id: i64, name: &str) -> Result<()>;

    /// 删除分组；其中的标签会保留并变为未分组。
    fn delete_tag_group(&self, group_id: i64) -> Result<()>;

    /// 将标签移动到另一个分组；`group_id` 为 `None` 时变为未分组。
    fn set_tag_group(&self, tag_id: i64, group_id: Option<i64>) -> Result<()>;

    /// 返回每个媒体项的标签，以媒体 id 为键。
    fn get_all_media_tags(&self) -> Result<HashMap<i64, Vec<Tag>>>;

    /// 为给定媒体项批量添加标签（已带该标签的媒体项会被跳过）。
    ///
    /// `tag_id` 不存在时返回 [`crate::Error::NotFound`]。
    fn add_tag_to_media(&self, media_ids: &[i64], tag_id: i64) -> Result<()>;

    /// 从给定媒体项批量移除标签。
    fn remove_tag_from_media(&self, media_ids: &[i64], tag_id: i64) -> Result<()>;

    /// 返回某个媒体项的元数据行；不存在时返回 `None`。
    fn get_metadata(&self, media_id: i64) -> Result<Option<MediaMetadata>>;

    /// 写入或覆盖某个媒体项的元数据行。
    fn save_metadata(&self, media_id: i64, metadata: &MediaMetadata) -> Result<()>;

    /// 返回某个视频的进度标记，按位置与 id 排序。
    fn get_markers(&self, media_id: i64) -> Result<Vec<MediaMarker>>;

    /// 为 `media_id` 添加进度标记并返回带数据库 id 的标记；备注会裁剪到 200 字符。
    fn add_marker(
        &self,
        media_id: i64,
        position_ms: i64,
        note: Option<&str>,
    ) -> Result<MediaMarker>;

    /// 替换标记的备注；备注为空时只保留时间点。
    ///
    /// `marker_id` 不存在时返回 [`crate::Error::NotFound`]。
    fn update_marker_note(&self, marker_id: i64, note: Option<&str>) -> Result<()>;

    /// 删除单个进度标记。
    ///
    /// `marker_id` 不存在时返回 [`crate::Error::NotFound`]。
    fn remove_marker(&self, marker_id: i64) -> Result<()>;
}

/// 删除操作的最终结果：进入回收站，或用户明确确认后永久删除。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteOutcome {
    /// 文件已送入回收站，可恢复。
    Recycled,
    /// 系统无法送入回收站，用户明确确认后永久删除（不可恢复）。
    PermanentlyDeleted,
}

/// 把文件或目录送入回收站。
///
/// 旧版通过 VB `FileSystem.DeleteFile/DeleteDirectory(..., SendToRecycleBin)` 完成；
/// Windows 实现由 `frameshelf-platform-win` 用 `IFileOperation` 提供。
pub trait RecycleBin: Send + Sync {
    /// 把 `path`（文件或目录）送入回收站。调用方保证路径存在。
    ///
    /// 目标被占用、无权限等失败返回 `Err`，由调用方决定记为失败还是中止；取消时返回
    /// [`crate::Error::Cancelled`]。返回 [`DeleteOutcome`] 区分真正回收与永久删除。
    fn send_to_recycle_bin(&self, path: &Path, cancel: &CancelToken) -> Result<DeleteOutcome>;
}

/// 缩略图生成管线中单个步骤的输入（对应旧版 `ThumbnailRequest`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThumbnailRequest {
    /// 生成缩略图所用媒体文件的绝对路径。
    pub source_path: PathBuf,
    /// 生成器需要写入的 JPEG 文件的绝对路径。
    pub destination_path: PathBuf,
    /// 媒体文件的类型。
    pub kind: MediaKind,
}

/// 缩略图生成管线中的一个步骤：生成器把一个 JPEG 文件写入目标路径，并报告是否成功；
/// 由服务决定接下来运行哪个生成器（对应旧版 `IThumbnailGenerator`）。
pub trait ThumbnailGenerator: Send + Sync {
    /// 生成器名称，用于日志与测试断言。
    fn name(&self) -> &'static str;

    /// 为 `request.source_path` 创建缩略图并写入 `request.destination_path`。
    ///
    /// 无法生成缩略图时返回 `Ok(false)`；取消时返回 [`crate::Error::Cancelled`]。
    fn try_generate(&self, request: &ThumbnailRequest, cancel: &CancelToken) -> Result<bool>;

    /// 在指定播放时间点截取一帧写入 `request.destination_path`（用于自定义视频封面）。
    ///
    /// 默认实现返回 `Ok(false)`，表示该生成器不支持按时间点截帧。
    fn try_generate_at(
        &self,
        _request: &ThumbnailRequest,
        _position_ms: i64,
        cancel: &CancelToken,
    ) -> Result<bool> {
        cancel.check()?;
        Ok(false)
    }
}

/// 为媒体记录提供缩略图文件路径，必要时生成（对应旧版 `IThumbnailService.GetThumbnailAsync`）。
pub trait ThumbnailProvider: Send + Sync {
    /// 返回该记录的缩略图路径；无法生成时返回 `None`。
    fn thumbnail_path(
        &self,
        library: &Library,
        record: &MediaRecord,
        cancel: &CancelToken,
    ) -> Option<PathBuf>;

    /// 在播放器无法提供当前画面时，按指定播放位置截取一帧作为封面候选。
    ///
    /// 默认实现返回 `Ok(false)`，表示该提供者不支持按位置截帧。
    fn capture_cover_frame(
        &self,
        _library: &Library,
        _record: &MediaRecord,
        _position_ms: i64,
        _destination_path: &Path,
        cancel: &CancelToken,
    ) -> Result<bool> {
        cancel.check()?;
        Ok(false)
    }
}

/// 从媒体文件中读取技术元数据（对应旧版 `IMetadataService`）。
pub trait MetadataReader: Send + Sync {
    /// 读取文件的元数据；无法读取时返回 `Ok(None)`。取消时返回 [`crate::Error::Cancelled`]。
    fn extract(
        &self,
        file_path: &Path,
        kind: MediaKind,
        cancel: &CancelToken,
    ) -> Result<Option<MediaMetadata>>;
}

/// 读取缩略图文件并计算画面指纹（查重的画面比对）。
pub trait ThumbnailFingerprinter: Send + Sync {
    /// 解码缩略图并计算 dHash；文件不存在或无法解码时返回 `None`。
    fn fingerprint(&self, thumbnail_path: &Path) -> Option<u64>;
}
