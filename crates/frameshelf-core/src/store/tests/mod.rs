//! 存储层测试：移植旧版 `SqliteLibraryStoreTests` / `SqliteLibraryStoreDurationQueryTests` /
//! `MediaMarkerStoreTests`，并补充迁移、拒绝与串行化测试。

mod concurrency_tests;
mod duration_tests;
mod marker_tests;
mod migration_tests;
mod store_tests;

use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::error::Error;
use crate::models::{Library, MediaKind, MediaLocationKind, MediaRecord};
use crate::store::SqliteLibraryStore;

pub(crate) struct TestLibrary {
    temp: TempDir,
    library: Library,
}

impl TestLibrary {
    pub(crate) fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Library");
        let library = Library::new(root.to_string_lossy(), "测试资源库");
        Self { temp, library }
    }

    pub(crate) fn library(&self) -> &Library {
        &self.library
    }

    pub(crate) fn workspace(&self) -> &Path {
        self.temp.path()
    }

    pub(crate) fn database_path(&self) -> PathBuf {
        self.library.database_path()
    }

    pub(crate) fn open_store(&self) -> SqliteLibraryStore {
        SqliteLibraryStore::open_library(&self.library).unwrap()
    }
}

pub(crate) fn combine(parts: &[&str]) -> String {
    let mut path = PathBuf::new();
    for part in parts {
        path.push(part);
    }
    path.to_string_lossy().into_owned()
}

pub(crate) fn utc_timestamp(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> String {
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.0000000+00:00")
}

pub(crate) fn date_timestamp(year: i32, month: u32, day: u32) -> String {
    utc_timestamp(year, month, day, 0, 0, 0)
}

pub(crate) fn folder_of(stored_path: &str) -> String {
    Path::new(stored_path)
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(crate) fn library_record(stored_path: &str, file_name: &str) -> MediaRecord {
    library_record_full(
        stored_path,
        file_name,
        100,
        &date_timestamp(2024, 1, 1),
        &date_timestamp(2024, 1, 1),
        0,
        MediaKind::Image,
    )
}

pub(crate) fn library_video(stored_path: &str, file_name: &str) -> MediaRecord {
    let mut record = library_record(stored_path, file_name);
    record.kind = MediaKind::Video;
    record
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn library_record_full(
    stored_path: &str,
    file_name: &str,
    size_bytes: i64,
    last_write_time: &str,
    imported_at: &str,
    rating: i32,
    kind: MediaKind,
) -> MediaRecord {
    MediaRecord {
        id: 0,
        location_kind: MediaLocationKind::Library,
        stored_path: stored_path.to_string(),
        folder: folder_of(stored_path),
        file_name: file_name.to_string(),
        kind,
        size_bytes,
        last_write_time: last_write_time.to_string(),
        imported_at: imported_at.to_string(),
        rating,
    }
}

pub(crate) fn referenced_record(full_path: &str) -> MediaRecord {
    MediaRecord {
        id: 0,
        location_kind: MediaLocationKind::Referenced,
        stored_path: full_path.to_string(),
        folder: folder_of(full_path),
        file_name: Path::new(full_path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        kind: MediaKind::Image,
        size_bytes: 100,
        last_write_time: date_timestamp(2024, 1, 1),
        imported_at: date_timestamp(2024, 1, 1),
        rating: 0,
    }
}

pub(crate) fn expect_invalid<T: std::fmt::Debug>(
    result: crate::error::Result<T>,
    expected_message: &str,
) {
    match result {
        Err(Error::Invalid(message)) => assert_eq!(message, expected_message),
        other => panic!("expected Invalid({expected_message:?}), got {other:?}"),
    }
}

pub(crate) fn expect_not_found<T: std::fmt::Debug>(
    result: crate::error::Result<T>,
    expected_message: &str,
) {
    match result {
        Err(Error::NotFound(message)) => assert_eq!(message, expected_message),
        other => panic!("expected NotFound({expected_message:?}), got {other:?}"),
    }
}

pub(crate) fn expect_sqlite_error<T: std::fmt::Debug>(result: crate::error::Result<T>) {
    match result {
        Err(Error::Sqlite(_)) => {}
        other => panic!("expected Sqlite error, got {other:?}"),
    }
}
