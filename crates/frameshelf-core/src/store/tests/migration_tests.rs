//! 迁移、schema 版本拒绝与 schema 结构核对测试。

use std::fs;

use rusqlite::Connection;

use crate::error::Error;
use crate::models::{FolderOrderState, FolderSortMode, MediaQuery};
use crate::store::SqliteLibraryStore;
use crate::traits::LibraryBackend;

use super::TestLibrary;

const OLD_SCHEMA_SQL: &str = r#"
CREATE TABLE library_info (key TEXT PRIMARY KEY, value TEXT NOT NULL);
INSERT INTO library_info (key, value) VALUES ('schema_version', '1');
INSERT INTO library_info (key, value) VALUES ('legacy_unknown', 'keep');
CREATE TABLE tags (
    id   INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);
INSERT INTO tags (name) VALUES ('风景');
CREATE TABLE media (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    location_kind INTEGER NOT NULL CHECK (location_kind IN (0, 1)),
    path          TEXT NOT NULL COLLATE NOCASE,
    folder        TEXT NOT NULL COLLATE NOCASE,
    file_name     TEXT NOT NULL,
    kind          INTEGER NOT NULL CHECK (kind IN (0, 1)),
    size_bytes    INTEGER NOT NULL,
    modified_at   TEXT NOT NULL,
    imported_at   TEXT NOT NULL,
    rating        INTEGER NOT NULL DEFAULT 0 CHECK (rating BETWEEN 0 AND 5),
    UNIQUE (location_kind, path)
);
INSERT INTO media (location_kind, path, folder, file_name, kind, size_bytes, modified_at, imported_at, rating)
VALUES (0, '旧文件夹\a.jpg', '旧文件夹', 'a.jpg', 0, 123,
        '2024-01-01T00:00:00.0000000+00:00', '2024-01-02T00:00:00.0000000+00:00', 4);
"#;

#[test]
fn migration_from_old_schema_preserves_data_and_upgrades_to_current_version() {
    let test = TestLibrary::new();
    fs::create_dir_all(test.library().data_directory()).unwrap();

    {
        let connection = Connection::open(test.database_path()).unwrap();
        connection.execute_batch(OLD_SCHEMA_SQL).unwrap();
    }

    let store = test.open_store();

    // 旧媒体数据保留。
    let records = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].stored_path, r"旧文件夹\a.jpg");
    assert_eq!(records[0].folder, "旧文件夹");
    assert_eq!(records[0].file_name, "a.jpg");
    assert_eq!(records[0].size_bytes, 123);
    assert_eq!(records[0].rating, 4);
    assert_eq!(
        records[0].last_write_time,
        "2024-01-01T00:00:00.0000000+00:00"
    );

    // 旧标签保留，并补上 group_id 列；新建的 tag_groups 可用。
    let group = store.create_tag_group("题材").unwrap();
    let tags = store.get_tags().unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].name, "风景");
    assert_eq!(tags[0].group_id, None);
    store.set_tag_group(tags[0].id, Some(group.id)).unwrap();
    assert_eq!(store.get_tags().unwrap()[0].group_id, Some(group.id));

    // folder_order 表由幂等建表补齐，library_info 缺少 folder_sort_mode 键时按 name 处理。
    let initial_order = store.get_folder_order().unwrap();
    assert_eq!(initial_order.mode, FolderSortMode::Name);
    assert!(initial_order.folders.is_empty());

    store
        .save_folder_order(&FolderOrderState {
            mode: FolderSortMode::Manual,
            folders: vec!["旧文件夹".to_string()],
        })
        .unwrap();
    let saved_order = store.get_folder_order().unwrap();
    assert_eq!(saved_order.mode, FolderSortMode::Manual);
    assert_eq!(saved_order.folders, ["旧文件夹"]);

    // media_markers 表同样由幂等建表补齐。
    let marker = store
        .add_marker(records[0].id, 1_000, Some("迁移后"))
        .unwrap();
    assert!(marker.id > 0);

    drop(store);

    let connection = Connection::open(test.database_path()).unwrap();
    let version: String = connection
        .query_row(
            "SELECT value FROM library_info WHERE key = 'schema_version';",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, "2");

    let unknown: String = connection
        .query_row(
            "SELECT value FROM library_info WHERE key = 'legacy_unknown';",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(unknown, "keep");

    let mut statement = connection.prepare("PRAGMA table_info(tags);").unwrap();
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(columns.iter().any(|column| column == "group_id"));
}

#[test]
fn missing_schema_version_is_migrated_to_current_version() {
    let test = TestLibrary::new();
    fs::create_dir_all(test.library().data_directory()).unwrap();

    {
        let connection = Connection::open(test.database_path()).unwrap();
        connection
            .execute_batch("CREATE TABLE library_info (key TEXT PRIMARY KEY, value TEXT NOT NULL);")
            .unwrap();
    }

    let store = test.open_store();
    assert_eq!(store.count_media(&MediaQuery::default()).unwrap(), 0);
    drop(store);

    let connection = Connection::open(test.database_path()).unwrap();
    let version: String = connection
        .query_row(
            "SELECT value FROM library_info WHERE key = 'schema_version';",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, "2");
}

fn create_library_and_set_schema_version(value: &str) -> TestLibrary {
    let test = TestLibrary::new();
    drop(test.open_store());
    {
        let connection = Connection::open(test.database_path()).unwrap();
        connection
            .execute(
                "UPDATE library_info SET value = ? WHERE key = 'schema_version';",
                [value],
            )
            .unwrap();
    }
    test
}

#[test]
fn open_rejects_newer_schema_version() {
    let test = create_library_and_set_schema_version("3");
    let error = SqliteLibraryStore::open_library(test.library()).unwrap_err();
    assert!(
        matches!(error, Error::Unsupported(_)),
        "error was {error:?}"
    );
    assert_eq!(
        error.to_string(),
        "unsupported: 该资源库由更新版本的 FrameShelf 创建，无法打开。"
    );
}

#[test]
fn open_rejects_older_schema_version() {
    let test = create_library_and_set_schema_version("0");
    let error = SqliteLibraryStore::open_library(test.library()).unwrap_err();
    assert!(
        matches!(error, Error::Unsupported(_)),
        "error was {error:?}"
    );
    assert_eq!(
        error.to_string(),
        "unsupported: 该资源库的格式版本不受支持。"
    );
}

#[test]
fn open_rejects_unparseable_schema_version() {
    let test = create_library_and_set_schema_version("not-a-version");
    let error = SqliteLibraryStore::open_library(test.library()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "unsupported: 该资源库的格式版本不受支持。"
    );
}

#[test]
fn open_creates_legacy_tables_indexes_and_wal_mode() {
    let test = TestLibrary::new();
    let store = test.open_store();
    drop(store);

    let connection = Connection::open(test.database_path()).unwrap();
    let mut statement = connection
        .prepare(
            "SELECT name, type FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY name;",
        )
        .unwrap();
    let objects = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();

    let names: Vec<&str> = objects.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "folder_order",
            "ix_media_folder",
            "ix_media_kind",
            "ix_media_markers_media",
            "ix_media_rating",
            "ix_media_tags_tag",
            "library_info",
            "media",
            "media_markers",
            "media_metadata",
            "media_tags",
            "tag_groups",
            "tags",
        ]
    );

    let journal_mode: String = connection
        .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal_mode.to_lowercase(), "wal");
}
