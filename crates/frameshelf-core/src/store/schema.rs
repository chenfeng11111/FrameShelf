//! SQLite schema DDL、版本化迁移与 `schema_version` 校验。
//!
//! 与旧版 `Services/SqliteLibraryStore.cs:29-88,160-234` 逐列一致。

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Error;
use crate::error::Result;

/// 新建资源库数据库的完整 DDL（8 张业务表 + 5 个索引）。
pub(crate) const CREATE_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS library_info (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS media (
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
CREATE TABLE IF NOT EXISTS media_metadata (
    media_id     INTEGER PRIMARY KEY REFERENCES media(id) ON DELETE CASCADE,
    width        INTEGER,
    height       INTEGER,
    duration_ms  INTEGER,
    video_codec  TEXT,
    audio_codec  TEXT,
    bitrate      INTEGER,
    frame_rate   REAL,
    extracted_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS tag_groups (
    id   INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);
CREATE TABLE IF NOT EXISTS tags (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    name     TEXT NOT NULL UNIQUE COLLATE NOCASE,
    group_id INTEGER REFERENCES tag_groups(id) ON DELETE SET NULL
);
CREATE TABLE IF NOT EXISTS media_tags (
    media_id INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    tag_id   INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (media_id, tag_id)
);
CREATE TABLE IF NOT EXISTS media_markers (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    media_id    INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    position_ms INTEGER NOT NULL CHECK (position_ms >= 0),
    note        TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS folder_order (
    folder   TEXT PRIMARY KEY COLLATE NOCASE,
    position INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_media_folder ON media(location_kind, folder);
CREATE INDEX IF NOT EXISTS ix_media_rating ON media(rating);
CREATE INDEX IF NOT EXISTS ix_media_kind ON media(kind);
CREATE INDEX IF NOT EXISTS ix_media_tags_tag ON media_tags(tag_id);
CREATE INDEX IF NOT EXISTS ix_media_markers_media ON media_markers(media_id, position_ms);
"#;

/// 当前数据库 schema 版本。
///
/// 版本 1 对应旧版 WPF 与早期 Rust 实现的基础表结构；版本 2 增加 `tag_groups` 与
/// `tags.group_id`（旧库通过 [`MIGRATIONS`] 自动升级）。新增结构时只能在列表末尾追加迁移，
/// 不得修改已发布迁移的含义。
pub(crate) const CURRENT_SCHEMA_VERSION: i32 = 2;

/// 按版本顺序执行的迁移步骤；`apply` 必须幂等（早期版本可能已经以幂等补列方式建过新列）。
struct Migration {
    version: i32,
    apply: fn(&Connection) -> Result<()>,
}

const MIGRATIONS: &[Migration] = &[Migration {
    version: 2,
    apply: migrate_v1_to_v2_add_tag_groups,
}];

/// 初始化数据库：建表/建索引、按版本顺序执行迁移、校验或写入 `schema_version`。
pub(crate) fn initialize(connection: &mut Connection) -> Result<()> {
    connection.execute_batch(CREATE_SCHEMA_SQL)?;
    let existing = read_schema_version(connection)?;
    let mut version = match existing {
        Some(version) => version,
        None => {
            // 旧版资源库或刚建好的库没有版本记录：按基础版本 1 处理，随后执行待升级迁移。
            connection.execute(
                "INSERT INTO library_info (key, value) VALUES ('schema_version', '1');",
                [],
            )?;
            1
        }
    };

    for migration in MIGRATIONS {
        if migration.version <= version {
            continue;
        }
        let transaction = connection.transaction()?;
        (migration.apply)(&transaction)?;
        transaction.execute(
            "UPDATE library_info SET value = ? WHERE key = 'schema_version';",
            params![migration.version.to_string()],
        )?;
        transaction.commit()?;
        version = migration.version;
    }

    if version != CURRENT_SCHEMA_VERSION {
        return Err(Error::Unsupported(
            "该资源库的格式版本不受支持。".to_string(),
        ));
    }

    Ok(())
}

/// 版本 2：标签分组支持（`tag_groups` 表由建表语句补齐，这里补 `tags.group_id` 列）。
fn migrate_v1_to_v2_add_tag_groups(connection: &Connection) -> Result<()> {
    let mut statement = connection.prepare("PRAGMA table_info(tags);")?;
    let columns = statement.query_map([], |row| row.get::<_, String>(1))?;
    let mut has_column = false;

    for column in columns {
        if column?.eq_ignore_ascii_case("group_id") {
            has_column = true;
            break;
        }
    }

    drop(statement);

    if !has_column {
        connection.execute_batch(
            "ALTER TABLE tags ADD COLUMN group_id INTEGER REFERENCES tag_groups(id) ON DELETE SET NULL;",
        )?;
    }

    Ok(())
}

/// 读取并校验 `library_info.schema_version`；缺失返回 `None`，无法解析或高于当前版本报错。
fn read_schema_version(connection: &Connection) -> Result<Option<i32>> {
    let version_text: Option<String> = connection
        .query_row(
            "SELECT value FROM library_info WHERE key = 'schema_version';",
            [],
            |row| row.get(0),
        )
        .optional()?;

    let Some(version_text) = version_text else {
        return Ok(None);
    };

    let Ok(version) = version_text.trim().parse::<i32>() else {
        return Err(Error::Unsupported(
            "该资源库的格式版本不受支持。".to_string(),
        ));
    };

    if version > CURRENT_SCHEMA_VERSION {
        return Err(Error::Unsupported(
            "该资源库由更新版本的 FrameShelf 创建，无法打开。".to_string(),
        ));
    }

    if version < 1 {
        return Err(Error::Unsupported(
            "该资源库的格式版本不受支持。".to_string(),
        ));
    }

    Ok(Some(version))
}
