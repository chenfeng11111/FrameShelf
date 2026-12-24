//! SQLite 资源库存储、schema 与迁移（单工作线程串行访问）。
//!
//! [`SqliteLibraryStore`] 是 [`crate::traits::LibraryBackend`] 的本地实现：
//! 所有 SQL 都在专用工作线程上通过单个 `rusqlite::Connection` 串行执行，
//! 连接参数与旧版 WPF 实现一致（`journal_mode = WAL`、每连接 `PRAGMA foreign_keys = ON`、
//! 5 秒 busy timeout、不使用连接池）。

mod folders;
mod info;
mod markers;
mod media;
mod metadata;
mod query;
mod schema;
mod tags;
mod util;
mod worker;

pub mod types;

pub use types::MediaTagMap;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::error::{Error, Result};
use crate::models::{
    FolderEntry, FolderOrderState, Library, MediaMarker, MediaMetadata, MediaQuery, MediaRecord,
    Tag, TagGroup, VideoDurationEntry,
};
use crate::traits::LibraryBackend;
use worker::Worker;

/// 本地 SQLite 资源库存储。
///
/// 打开时即完成建库/建表/迁移与 `schema_version` 校验；之后所有读写操作经专用工作线程
/// 串行执行。`Drop` 时优雅关闭工作线程。
pub struct SqliteLibraryStore {
    library: Library,
    worker: Worker,
    /// 独立的只读连接：读查询不再排队等待写任务，也不与写事务互相阻塞（WAL 模式）。
    reader: Mutex<Connection>,
}

impl std::fmt::Debug for SqliteLibraryStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SqliteLibraryStore")
            .field("library", &self.library)
            .finish_non_exhaustive()
    }
}

impl SqliteLibraryStore {
    /// 打开（不存在时创建）位于 `path` 的资源库数据库并初始化 schema。
    ///
    /// `path` 的解释：
    /// - 已存在的目录：视为资源库根目录，数据库位于 `<path>/.frameshelf/library.db`；
    /// - 已存在的文件：视为 SQLite 数据库文件；
    /// - 尚不存在的路径：文件名是 `library.db` 或扩展名为 `.db` / `.sqlite` / `.sqlite3` 时视为
    ///   数据库文件（自动创建缺失的父目录），否则视为资源库根目录。这样带点的目录名
    ///   （如 `D:\Photos\2024.05`）不会被当成数据库文件。
    ///
    /// 与旧版一致：数据库不存在时创建 schema 并写入 `schema_version = '1'`；
    /// 若已有 `schema_version` 大于当前版本或无法解析/低于当前版本，打开失败。
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();

        if !looks_like_database_file(path) {
            let root = path.to_string_lossy().into_owned();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| root.clone());
            let library = Library::new(root, name);
            return Self::open_library(&library);
        }

        let database_path = path.to_path_buf();
        let parent = database_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let root = if parent.file_name().and_then(|name| name.to_str())
            == Some(Library::DATA_DIRECTORY_NAME)
        {
            parent
                .parent()
                .filter(|grandparent| !grandparent.as_os_str().is_empty())
                .unwrap_or(parent)
                .to_path_buf()
        } else {
            parent.to_path_buf()
        };
        let name = root
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| root.to_string_lossy().into_owned());
        let library = Library::new(root.to_string_lossy().into_owned(), name);
        Self::start(library, database_path)
    }

    /// 按旧版 `SqliteLibraryStore(Library)` 语义打开资源库：数据库路径为
    /// `library.database_path()`，缺失的 `.frameshelf` 目录会自动创建。
    pub fn open_library(library: &Library) -> Result<Self> {
        Self::start(library.clone(), library.database_path())
    }

    fn start(library: Library, database_path: PathBuf) -> Result<Self> {
        if let Some(parent) = database_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }

        let worker = Worker::spawn(database_path.clone())?;
        let reader = open_reader_connection(&database_path)?;
        Ok(Self {
            library,
            worker,
            reader: Mutex::new(reader),
        })
    }

    fn read<T, F>(&self, job: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        let mut connection = self
            .reader
            .lock()
            .map_err(|_| Error::Other("store reader lock poisoned".to_string()))?;
        job(&mut connection)
    }

    /// 幂等初始化入口（对应旧版 `InitializeAsync`）。
    ///
    /// 打开存储时已经完成初始化，因此重复调用直接返回成功。
    pub fn initialize(&self) -> Result<()> {
        Ok(())
    }

    /// 该存储使用的数据库文件路径。
    pub fn database_path(&self) -> PathBuf {
        self.library.database_path()
    }
}

/// 打开独立的只读连接供查询使用；宿主进程仍是主写入者，读连接启用 `query_only` 防误写。
fn open_reader_connection(database_path: &Path) -> Result<Connection> {
    let connection = Connection::open_with_flags(database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    connection.execute_batch("PRAGMA foreign_keys = ON; PRAGMA query_only = ON;")?;
    Ok(connection)
}

/// 判断 `path` 是否应按 SQLite 数据库文件解释（见 [`SqliteLibraryStore::open`]）。
fn looks_like_database_file(path: &Path) -> bool {
    if path.is_dir() {
        return false;
    }
    if path.is_file() {
        return true;
    }

    // 尚不存在的路径：只有明确的数据库文件名或扩展名才按数据库文件处理。
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if file_name.eq_ignore_ascii_case("library.db") {
        return true;
    }

    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("db")
                || extension.eq_ignore_ascii_case("sqlite")
                || extension.eq_ignore_ascii_case("sqlite3")
        })
}

impl LibraryBackend for SqliteLibraryStore {
    fn library(&self) -> &Library {
        &self.library
    }

    fn query_media(&self, query: &MediaQuery) -> Result<Vec<MediaRecord>> {
        let query = query.clone();
        self.read(move |connection| query::query_media(connection, &query))
    }

    fn count_media(&self, query: &MediaQuery) -> Result<usize> {
        let query = query.clone();
        self.read(move |connection| query::count_media(connection, &query))
    }

    fn query_videos_without_metadata(
        &self,
        scope: &MediaQuery,
        after_id: i64,
        limit: i64,
    ) -> Result<Vec<MediaRecord>> {
        let scope = scope.clone();
        self.read(move |connection| {
            query::query_videos_without_metadata(connection, &scope, after_id, limit)
        })
    }

    fn count_videos_without_metadata(&self, scope: &MediaQuery) -> Result<usize> {
        let scope = scope.clone();
        self.read(move |connection| query::count_videos_without_metadata(connection, &scope))
    }

    fn query_video_durations(&self, scope: &MediaQuery) -> Result<Vec<VideoDurationEntry>> {
        let scope = scope.clone();
        self.read(move |connection| query::query_video_durations(connection, &scope))
    }

    fn add_media(&self, records: &[MediaRecord]) -> Result<Vec<MediaRecord>> {
        let records = records.to_vec();
        self.worker
            .run(move |connection| media::add_media(connection, &records))
    }

    fn remove_media(&self, media_ids: &[i64]) -> Result<()> {
        let media_ids = media_ids.to_vec();
        self.worker
            .run(move |connection| media::remove_media(connection, &media_ids))
    }

    fn remove_media_in_folder(&self, folder: &str) -> Result<Vec<i64>> {
        let folder = folder.to_string();
        self.worker
            .run(move |connection| media::remove_media_in_folder(connection, &folder))
    }

    fn update_file_state(
        &self,
        media_id: i64,
        size_bytes: i64,
        last_write_time: &str,
    ) -> Result<()> {
        let last_write_time = last_write_time.to_string();
        self.worker.run(move |connection| {
            media::update_file_state(connection, media_id, size_bytes, &last_write_time)
        })
    }

    fn move_media(&self, media_id: i64, stored_path: &str, folder: &str) -> Result<()> {
        let stored_path = stored_path.to_string();
        let folder = folder.to_string();
        self.worker
            .run(move |connection| media::move_media(connection, media_id, &stored_path, &folder))
    }

    fn rename_media(&self, media_id: i64, stored_path: &str, file_name: &str) -> Result<()> {
        let stored_path = stored_path.to_string();
        let file_name = file_name.to_string();
        self.worker.run(move |connection| {
            media::rename_media(connection, media_id, &stored_path, &file_name)
        })
    }

    fn rename_folder(&self, old_folder: &str, new_folder: &str) -> Result<usize> {
        let old_folder = old_folder.to_string();
        let new_folder = new_folder.to_string();
        self.worker
            .run(move |connection| media::rename_folder(connection, &old_folder, &new_folder))
    }

    fn get_folders(&self) -> Result<Vec<FolderEntry>> {
        self.read(folders::get_folders)
    }

    fn get_folder_order(&self) -> Result<FolderOrderState> {
        self.read(folders::get_folder_order)
    }

    fn save_folder_order(&self, state: &FolderOrderState) -> Result<()> {
        let state = state.clone();
        self.worker
            .run(move |connection| folders::save_folder_order(connection, &state))
    }

    fn get_rating_note(&self) -> Result<String> {
        self.read(info::get_rating_note)
    }

    fn save_rating_note(&self, note: &str) -> Result<()> {
        let note = note.to_string();
        self.worker
            .run(move |connection| info::save_rating_note(connection, &note))
    }

    fn set_rating(&self, media_ids: &[i64], rating: i32) -> Result<()> {
        let media_ids = media_ids.to_vec();
        self.worker
            .run(move |connection| media::set_rating(connection, &media_ids, rating))
    }

    fn get_tags(&self) -> Result<Vec<Tag>> {
        self.read(tags::get_tags)
    }

    fn create_tag(&self, name: &str, group_id: Option<i64>) -> Result<Tag> {
        let name = name.to_string();
        self.worker
            .run(move |connection| tags::create_tag(connection, &name, group_id))
    }

    fn rename_tag(&self, tag_id: i64, name: &str) -> Result<()> {
        let name = name.to_string();
        self.worker
            .run(move |connection| tags::rename_tag(connection, tag_id, &name))
    }

    fn delete_tag(&self, tag_id: i64) -> Result<()> {
        self.worker
            .run(move |connection| tags::delete_tag(connection, tag_id))
    }

    fn get_tag_groups(&self) -> Result<Vec<TagGroup>> {
        self.read(tags::get_tag_groups)
    }

    fn create_tag_group(&self, name: &str) -> Result<TagGroup> {
        let name = name.to_string();
        self.worker
            .run(move |connection| tags::create_tag_group(connection, &name))
    }

    fn rename_tag_group(&self, group_id: i64, name: &str) -> Result<()> {
        let name = name.to_string();
        self.worker
            .run(move |connection| tags::rename_tag_group(connection, group_id, &name))
    }

    fn delete_tag_group(&self, group_id: i64) -> Result<()> {
        self.worker
            .run(move |connection| tags::delete_tag_group(connection, group_id))
    }

    fn set_tag_group(&self, tag_id: i64, group_id: Option<i64>) -> Result<()> {
        self.worker
            .run(move |connection| tags::set_tag_group(connection, tag_id, group_id))
    }

    fn get_all_media_tags(&self) -> Result<HashMap<i64, Vec<Tag>>> {
        self.read(tags::get_all_media_tags)
    }

    fn add_tag_to_media(&self, media_ids: &[i64], tag_id: i64) -> Result<()> {
        let media_ids = media_ids.to_vec();
        self.worker
            .run(move |connection| tags::add_tag_to_media(connection, &media_ids, tag_id))
    }

    fn remove_tag_from_media(&self, media_ids: &[i64], tag_id: i64) -> Result<()> {
        let media_ids = media_ids.to_vec();
        self.worker
            .run(move |connection| tags::remove_tag_from_media(connection, &media_ids, tag_id))
    }

    fn get_metadata(&self, media_id: i64) -> Result<Option<MediaMetadata>> {
        self.read(move |connection| metadata::get_metadata(connection, media_id))
    }

    fn save_metadata(&self, media_id: i64, metadata: &MediaMetadata) -> Result<()> {
        let metadata = metadata.clone();
        self.worker
            .run(move |connection| metadata::save_metadata(connection, media_id, &metadata))
    }

    fn get_markers(&self, media_id: i64) -> Result<Vec<MediaMarker>> {
        self.read(move |connection| markers::get_markers(connection, media_id))
    }

    fn add_marker(
        &self,
        media_id: i64,
        position_ms: i64,
        note: Option<&str>,
    ) -> Result<MediaMarker> {
        let note = note.map(str::to_string);
        self.worker.run(move |connection| {
            markers::add_marker(connection, media_id, position_ms, note.as_deref())
        })
    }

    fn update_marker_note(&self, marker_id: i64, note: Option<&str>) -> Result<()> {
        let note = note.map(str::to_string);
        self.worker.run(move |connection| {
            markers::update_marker_note(connection, marker_id, note.as_deref())
        })
    }

    fn remove_marker(&self, marker_id: i64) -> Result<()> {
        self.worker
            .run(move |connection| markers::remove_marker(connection, marker_id))
    }
}
