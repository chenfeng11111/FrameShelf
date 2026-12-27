//! 旧版资源库夹具兼容性集成测试（Phase 1 退出门禁：旧版资源库夹具可完整读取且字段一致）。
//!
//! 本测试读取由旧版 WPF 实现生成的两份资源库夹具（`legacy-library` 与
//! `legacy-library-manual`）及其对应清单，验证新的 Rust 核心层可以完整读取：
//!
//! 1. `.frameshelf/library.json`（通过 `models::LibraryManifest` 解析）；
//! 2. 数据库结构（8 张表、5 个索引、各表列名与顺序、`schema_version = '1'`）；
//! 3. 直接用只读 SQLite 连接逐字段核对各表全部行与清单；
//! 4. 通过 `LibraryBackend` / `SqliteLibraryStore` 公开 API 核对全部媒体、文件夹、
//!    搜索、评分、标签、排序、文件夹聚合与手动顺序、标签关联、进度标记、元数据；
//! 5. 缩略图文件列表、大小、存在性与 JPEG 文件头（`FF D8 FF`）。
//!
//! 测试会先把夹具复制到 `tempfile` 临时目录再打开，不会直接访问仓库中的夹具目录，
//! 也不会在其中产生 `-wal` / `-shm` 或迁移改动。丢失文件与外部引用只校验记录字段，
//! 不断言对应媒体文件存在。
//!
//! 夹具目录定位：优先读取环境变量 `FRAMESHELF_FIXTURES_DIR`，否则使用
//! `concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures")`；清单在运行时读取。
//!
//! 运行方式（PowerShell）：
//! ```powershell
//! $env:FRAMESHELF_FIXTURES_DIR = "D:\project\FrameShelf\tests\fixtures"
//! cargo test --test legacy_library_compat
//! cargo clippy --all-targets -- -D warnings
//! rustfmt --edition 2024 --check tests/legacy_library_compat.rs
//! ```

use std::collections::{BTreeMap, HashMap};
use std::error::Error as StdError;
use std::fs::{self, FileTimes, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use frameshelf_core::CancelToken;

use frameshelf_core::models::{
    FolderEntry, FolderOrderState, FolderSortMode, Library, LibraryManifest, MediaKind,
    MediaLocationKind, MediaMarker, MediaMetadata, MediaQuery, MediaRecord, MediaSortField,
    SortDirection, Tag, TagGroup, TagMatchMode, VideoDurationEntry,
};
use frameshelf_core::services::playback::MediaPlaybackCoordinator;
use frameshelf_core::services::thumbnails::ThumbnailService;
use frameshelf_core::store::SqliteLibraryStore;
use frameshelf_core::traits::{LibraryBackend, ThumbnailGenerator, ThumbnailRequest};
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;

type TestResult<T = ()> = Result<T, Box<dyn StdError>>;

#[derive(Debug, Deserialize)]
struct FixtureManifest {
    generator: String,
    manifest_version: u32,
    library: ManifestLibrary,
    media: Vec<ManifestMedia>,
    tag_groups: Vec<ManifestTagGroup>,
    tags: Vec<ManifestTag>,
    media_tags: Vec<ManifestMediaTag>,
    markers: Vec<ManifestMarker>,
    thumbnails: Vec<ManifestThumbnail>,
}

#[derive(Debug, Deserialize)]
struct ManifestLibrary {
    format_version: i32,
    name: String,
    created_at: String,
    schema_version: i32,
    library_info: ManifestLibraryInfo,
    folder_sort_mode: String,
    folder_order: Vec<ManifestFolderOrder>,
    row_counts: ManifestRowCounts,
    physical_folders: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ManifestLibraryInfo {
    folder_sort_mode: String,
    schema_version: String,
}

#[derive(Debug, Deserialize)]
struct ManifestRowCounts {
    library_info: usize,
    media: usize,
    media_metadata: usize,
    tag_groups: usize,
    tags: usize,
    media_tags: usize,
    media_markers: usize,
    folder_order: usize,
}

#[derive(Debug, Deserialize)]
struct ManifestFolderOrder {
    folder: String,
    position: i64,
}

#[derive(Debug, Deserialize)]
struct ManifestMedia {
    id: i64,
    location_kind: i64,
    stored_path: String,
    folder: String,
    file_name: String,
    kind: i64,
    size_bytes: i64,
    modified_at: String,
    imported_at: String,
    rating: i32,
    metadata: Option<ManifestMetadata>,
}

#[derive(Debug, Deserialize)]
struct ManifestMetadata {
    width: Option<i32>,
    height: Option<i32>,
    duration_ms: Option<i64>,
    video_codec: Option<String>,
    audio_codec: Option<String>,
    bitrate: Option<i64>,
    frame_rate: Option<f64>,
    extracted_at: String,
}

#[derive(Debug, Deserialize)]
struct ManifestTagGroup {
    id: i64,
    name: String,
}

#[derive(Debug, Deserialize)]
struct ManifestTag {
    id: i64,
    name: String,
    group_id: Option<i64>,
    media_count: i32,
}

#[derive(Debug, Deserialize)]
struct ManifestMediaTag {
    media_id: i64,
    tag_id: i64,
}

#[derive(Debug, Deserialize)]
struct ManifestMarker {
    id: i64,
    media_id: i64,
    position_ms: i64,
    note: String,
    created_at: String,
}

#[derive(Debug, Deserialize)]
struct ManifestThumbnail {
    media_id: i64,
    file_name: String,
    size_bytes: u64,
    sha256: String,
    is_jpeg: bool,
}

#[derive(Debug, PartialEq)]
struct RawMediaRow {
    id: i64,
    location_kind: i64,
    path: String,
    folder: String,
    file_name: String,
    kind: i64,
    size_bytes: i64,
    modified_at: String,
    imported_at: String,
    rating: i64,
}

#[derive(Debug, PartialEq)]
struct RawMetadataRow {
    media_id: i64,
    width: Option<i32>,
    height: Option<i32>,
    duration_ms: Option<i64>,
    video_codec: Option<String>,
    audio_codec: Option<String>,
    bitrate: Option<i64>,
    frame_rate: Option<f64>,
    extracted_at: String,
}

#[derive(Debug, PartialEq)]
struct RawTagGroupRow {
    id: i64,
    name: String,
}

#[derive(Debug, PartialEq)]
struct RawTagRow {
    id: i64,
    name: String,
    group_id: Option<i64>,
}

#[derive(Debug, PartialEq)]
struct RawMediaTagRow {
    media_id: i64,
    tag_id: i64,
}

#[derive(Debug, PartialEq)]
struct RawMarkerRow {
    id: i64,
    media_id: i64,
    position_ms: i64,
    note: String,
    created_at: String,
}

#[derive(Debug, PartialEq)]
struct RawFolderOrderRow {
    folder: String,
    position: i64,
}

fn fixtures_dir() -> PathBuf {
    match std::env::var("FRAMESHELF_FIXTURES_DIR") {
        Ok(value) if !value.trim().is_empty() => PathBuf::from(value),
        _ => PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures")),
    }
}

fn copy_dir_all(source: &Path, destination: &Path) -> std::io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let target = destination.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn load_manifest(fixtures: &Path, fixture_name: &str) -> TestResult<FixtureManifest> {
    let manifest_path = fixtures.join(format!("{fixture_name}.manifest.json"));
    let text = fs::read_to_string(&manifest_path)
        .unwrap_or_else(|error| panic!("无法读取清单 {}: {error}", manifest_path.display()));
    let manifest: FixtureManifest = serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("无法解析清单 {}: {error}", manifest_path.display()));
    assert_eq!(manifest.manifest_version, 1, "清单 manifest_version 应为 1");
    assert!(!manifest.generator.is_empty(), "清单 generator 不应为空");
    Ok(manifest)
}

fn record_from_manifest(media: &ManifestMedia) -> MediaRecord {
    let location_kind = MediaLocationKind::from_db_int(media.location_kind)
        .unwrap_or_else(|message| panic!("media {} location_kind 非法: {message}", media.id));
    let kind = match media.kind {
        0 => MediaKind::Image,
        1 => MediaKind::Video,
        other => panic!("media {} kind 非法: {other}", media.id),
    };
    MediaRecord {
        id: media.id,
        location_kind,
        stored_path: media.stored_path.clone(),
        folder: media.folder.clone(),
        file_name: media.file_name.clone(),
        kind,
        size_bytes: media.size_bytes,
        last_write_time: media.modified_at.clone(),
        imported_at: media.imported_at.clone(),
        rating: media.rating,
    }
}

fn all_expected_records(manifest: &FixtureManifest) -> Vec<MediaRecord> {
    manifest.media.iter().map(record_from_manifest).collect()
}

fn sort_expected_records(
    records: &mut [MediaRecord],
    manifest: &FixtureManifest,
    field: MediaSortField,
    direction: SortDirection,
) {
    let duration_ms = |record: &MediaRecord| -> i64 {
        if record.kind != MediaKind::Video {
            return 0;
        }
        manifest
            .media
            .iter()
            .find(|media| media.id == record.id)
            .and_then(|media| media.metadata.as_ref())
            .and_then(|metadata| metadata.duration_ms)
            .unwrap_or(0)
    };

    records.sort_by(|left, right| {
        let ordering = match field {
            MediaSortField::FileName => left.file_name.cmp(&right.file_name),
            MediaSortField::Size => left.size_bytes.cmp(&right.size_bytes),
            MediaSortField::Duration => duration_ms(left).cmp(&duration_ms(right)),
            MediaSortField::LastWriteTime => left.last_write_time.cmp(&right.last_write_time),
            MediaSortField::Rating => left.rating.cmp(&right.rating),
            MediaSortField::ImportedAt => left.imported_at.cmp(&right.imported_at),
            MediaSortField::Random => panic!("随机排序不在此处计算期望顺序"),
        };
        let ordering = match direction {
            SortDirection::Ascending => ordering,
            SortDirection::Descending => ordering.reverse(),
        };
        ordering
            .then_with(|| left.file_name.cmp(&right.file_name))
            .then_with(|| left.id.cmp(&right.id))
    });
}

fn sorted_records(
    manifest: &FixtureManifest,
    predicate: impl Fn(&ManifestMedia) -> bool,
    field: MediaSortField,
    direction: SortDirection,
) -> Vec<MediaRecord> {
    let mut records: Vec<MediaRecord> = manifest
        .media
        .iter()
        .filter(|media| predicate(media))
        .map(record_from_manifest)
        .collect();
    sort_expected_records(&mut records, manifest, field, direction);
    records
}

fn ids(records: &[MediaRecord]) -> Vec<i64> {
    records.iter().map(|record| record.id).collect()
}

fn sorted_ids(records: &[MediaRecord]) -> Vec<i64> {
    let mut ids = ids(records);
    ids.sort_unstable();
    ids
}

fn metadata_from_manifest(metadata: &ManifestMetadata) -> MediaMetadata {
    MediaMetadata {
        width: metadata.width,
        height: metadata.height,
        duration_ms: metadata.duration_ms,
        video_codec: metadata.video_codec.clone(),
        audio_codec: metadata.audio_codec.clone(),
        bitrate: metadata.bitrate,
        frame_rate: metadata.frame_rate,
        extracted_at: metadata.extracted_at.clone(),
    }
}

fn marker_from_manifest(marker: &ManifestMarker) -> MediaMarker {
    MediaMarker {
        id: marker.id,
        media_id: marker.media_id,
        position_ms: marker.position_ms,
        note: marker.note.clone(),
        created_at: marker.created_at.clone(),
    }
}

fn verify_library_manifest(library: &Library, manifest: &FixtureManifest) -> TestResult {
    let manifest_text = fs::read_to_string(library.manifest_path())?;
    let library_json: LibraryManifest = serde_json::from_str(&manifest_text)?;
    assert_eq!(
        library_json.format_version, manifest.library.format_version,
        "library.json 的 formatVersion 应与清单一致"
    );
    assert_eq!(
        library_json.format_version, 1,
        "library.json 的 formatVersion 应为 1"
    );
    assert_eq!(
        library_json.name, manifest.library.name,
        "library.json 的 name 应与清单一致"
    );
    assert_eq!(
        library_json.created_at, manifest.library.created_at,
        "library.json 的 createdAt 应与清单一致"
    );
    Ok(())
}

fn verify_database_schema(connection: &Connection) -> TestResult {
    let mut statement = connection.prepare(
        "SELECT name FROM sqlite_master \
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name;",
    )?;
    let actual_tables: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut expected_tables = vec![
        "library_info",
        "media",
        "media_metadata",
        "tag_groups",
        "tags",
        "media_tags",
        "media_markers",
        "folder_order",
    ];
    expected_tables.sort_unstable();
    assert_eq!(
        actual_tables, expected_tables,
        "数据库应且仅应包含旧版 schema 的 8 张业务表"
    );

    let mut statement = connection.prepare(
        "SELECT name FROM sqlite_master \
         WHERE type = 'index' AND name NOT LIKE 'sqlite_%' ORDER BY name;",
    )?;
    let actual_indexes: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut expected_indexes = vec![
        "ix_media_folder",
        "ix_media_rating",
        "ix_media_kind",
        "ix_media_tags_tag",
        "ix_media_markers_media",
    ];
    expected_indexes.sort_unstable();
    assert_eq!(
        actual_indexes, expected_indexes,
        "数据库应且仅应包含旧版 schema 的 5 个业务索引"
    );

    let expected_columns: [(&str, &[&str]); 8] = [
        ("library_info", &["key", "value"]),
        (
            "media",
            &[
                "id",
                "location_kind",
                "path",
                "folder",
                "file_name",
                "kind",
                "size_bytes",
                "modified_at",
                "imported_at",
                "rating",
            ],
        ),
        (
            "media_metadata",
            &[
                "media_id",
                "width",
                "height",
                "duration_ms",
                "video_codec",
                "audio_codec",
                "bitrate",
                "frame_rate",
                "extracted_at",
            ],
        ),
        ("tag_groups", &["id", "name"]),
        ("tags", &["id", "name", "group_id"]),
        ("media_tags", &["media_id", "tag_id"]),
        (
            "media_markers",
            &["id", "media_id", "position_ms", "note", "created_at"],
        ),
        ("folder_order", &["folder", "position"]),
    ];

    for (table, expected) in expected_columns {
        let mut statement = connection.prepare(&format!("PRAGMA table_info({table});"))?;
        let actual: Vec<(i64, String)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (index, (cid, _)) in actual.iter().enumerate() {
            assert_eq!(
                *cid,
                i64::try_from(index)?,
                "表 {table} 的列 cid 应按顺序连续"
            );
        }
        let actual_names: Vec<&str> = actual.iter().map(|(_, name)| name.as_str()).collect();
        assert_eq!(
            actual_names, expected,
            "表 {table} 的列名与顺序应与旧版 schema 一致"
        );
    }

    let (schema_version, schema_version_type): (String, String) = connection.query_row(
        "SELECT value, typeof(value) FROM library_info WHERE key = 'schema_version';",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(
        schema_version, "1",
        "library_info.schema_version 应保持为文本 '1'"
    );
    assert_eq!(
        schema_version_type, "text",
        "library_info.schema_version 在数据库中应为 TEXT"
    );
    Ok(())
}

fn verify_database_rows(connection: &Connection, manifest: &FixtureManifest) -> TestResult {
    let expected_counts = [
        ("library_info", manifest.library.row_counts.library_info),
        ("media", manifest.library.row_counts.media),
        ("media_metadata", manifest.library.row_counts.media_metadata),
        ("tag_groups", manifest.library.row_counts.tag_groups),
        ("tags", manifest.library.row_counts.tags),
        ("media_tags", manifest.library.row_counts.media_tags),
        ("media_markers", manifest.library.row_counts.media_markers),
        ("folder_order", manifest.library.row_counts.folder_order),
    ];
    for (table, expected) in expected_counts {
        let actual: i64 =
            connection.query_row(&format!("SELECT COUNT(*) FROM {table};"), [], |row| {
                row.get(0)
            })?;
        assert_eq!(
            usize::try_from(actual)?,
            expected,
            "表 {table} 的行数应与清单 row_counts 一致"
        );
    }

    let library_info_rows: Vec<(String, String, String)> = {
        let mut statement = connection
            .prepare("SELECT key, value, typeof(value) FROM library_info ORDER BY key;")?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let actual_library_info: BTreeMap<String, String> = library_info_rows
        .iter()
        .map(|(key, value, _)| (key.clone(), value.clone()))
        .collect();
    let expected_library_info = BTreeMap::from([
        (
            "folder_sort_mode".to_string(),
            manifest.library.library_info.folder_sort_mode.clone(),
        ),
        (
            "schema_version".to_string(),
            manifest.library.library_info.schema_version.clone(),
        ),
    ]);
    assert_eq!(
        actual_library_info, expected_library_info,
        "library_info 表内容应与清单 library_info 一致"
    );
    assert_eq!(
        actual_library_info
            .get("schema_version")
            .map(String::as_str),
        Some("1"),
        "library_info.schema_version 应为 '1'"
    );
    for (key, _, value_type) in &library_info_rows {
        assert_eq!(value_type, "text", "library_info.{key} 的值类型应为 TEXT");
    }

    let media_type_rows: Vec<(i64, String, String, String, String, String, String)> = {
        let mut statement = connection.prepare(
            "SELECT id, typeof(location_kind), typeof(kind), typeof(modified_at), \
             typeof(imported_at), typeof(size_bytes), typeof(rating) \
             FROM media ORDER BY id;",
        )?;
        statement
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (id, location_type, kind_type, modified_type, imported_type, size_type, rating_type) in
        media_type_rows
    {
        assert_eq!(
            location_type, "integer",
            "media {id} 的 location_kind 应以整数存储"
        );
        assert_eq!(kind_type, "integer", "media {id} 的 kind 应以整数存储");
        assert_eq!(
            modified_type, "text",
            "media {id} 的 modified_at 应以文本存储"
        );
        assert_eq!(
            imported_type, "text",
            "media {id} 的 imported_at 应以文本存储"
        );
        assert_eq!(size_type, "integer", "media {id} 的 size_bytes 应为整数");
        assert_eq!(rating_type, "integer", "media {id} 的 rating 应为整数");
    }

    let actual_media: Vec<RawMediaRow> = {
        let mut statement = connection.prepare(
            "SELECT id, location_kind, path, folder, file_name, kind, size_bytes, \
             modified_at, imported_at, rating FROM media ORDER BY id;",
        )?;
        statement
            .query_map([], |row| {
                Ok(RawMediaRow {
                    id: row.get(0)?,
                    location_kind: row.get(1)?,
                    path: row.get(2)?,
                    folder: row.get(3)?,
                    file_name: row.get(4)?,
                    kind: row.get(5)?,
                    size_bytes: row.get(6)?,
                    modified_at: row.get(7)?,
                    imported_at: row.get(8)?,
                    rating: row.get(9)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut expected_media: Vec<RawMediaRow> = manifest
        .media
        .iter()
        .map(|media| RawMediaRow {
            id: media.id,
            location_kind: media.location_kind,
            path: media.stored_path.clone(),
            folder: media.folder.clone(),
            file_name: media.file_name.clone(),
            kind: media.kind,
            size_bytes: media.size_bytes,
            modified_at: media.modified_at.clone(),
            imported_at: media.imported_at.clone(),
            rating: i64::from(media.rating),
        })
        .collect();
    expected_media.sort_unstable_by_key(|row| row.id);
    assert_eq!(
        actual_media, expected_media,
        "media 表全部行应与清单逐字段一致"
    );
    for row in &actual_media {
        assert!(
            row.location_kind == 0 || row.location_kind == 1,
            "media {} 的 location_kind 应为 0 或 1，实际为 {}",
            row.id,
            row.location_kind
        );
        assert!(
            row.kind == 0 || row.kind == 1,
            "media {} 的 kind 应为 0 或 1，实际为 {}",
            row.id,
            row.kind
        );
        assert!(
            (0..=5).contains(&row.rating),
            "media {} 的 rating 应在 0..=5 内，实际为 {}",
            row.id,
            row.rating
        );
    }

    let actual_metadata: Vec<RawMetadataRow> = {
        let mut statement = connection.prepare(
            "SELECT media_id, width, height, duration_ms, video_codec, audio_codec, \
             bitrate, frame_rate, extracted_at FROM media_metadata ORDER BY media_id;",
        )?;
        statement
            .query_map([], |row| {
                Ok(RawMetadataRow {
                    media_id: row.get(0)?,
                    width: row.get(1)?,
                    height: row.get(2)?,
                    duration_ms: row.get(3)?,
                    video_codec: row.get(4)?,
                    audio_codec: row.get(5)?,
                    bitrate: row.get(6)?,
                    frame_rate: row.get(7)?,
                    extracted_at: row.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut expected_metadata: Vec<RawMetadataRow> = manifest
        .media
        .iter()
        .filter_map(|media| {
            media.metadata.as_ref().map(|metadata| RawMetadataRow {
                media_id: media.id,
                width: metadata.width,
                height: metadata.height,
                duration_ms: metadata.duration_ms,
                video_codec: metadata.video_codec.clone(),
                audio_codec: metadata.audio_codec.clone(),
                bitrate: metadata.bitrate,
                frame_rate: metadata.frame_rate,
                extracted_at: metadata.extracted_at.clone(),
            })
        })
        .collect();
    expected_metadata.sort_unstable_by_key(|row| row.media_id);
    assert_eq!(
        actual_metadata, expected_metadata,
        "media_metadata 表全部行应与清单逐字段一致"
    );

    let actual_tag_groups: Vec<RawTagGroupRow> = {
        let mut statement = connection.prepare("SELECT id, name FROM tag_groups ORDER BY id;")?;
        statement
            .query_map([], |row| {
                Ok(RawTagGroupRow {
                    id: row.get(0)?,
                    name: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut expected_tag_groups: Vec<RawTagGroupRow> = manifest
        .tag_groups
        .iter()
        .map(|group| RawTagGroupRow {
            id: group.id,
            name: group.name.clone(),
        })
        .collect();
    expected_tag_groups.sort_unstable_by_key(|row| row.id);
    assert_eq!(
        actual_tag_groups, expected_tag_groups,
        "tag_groups 表全部行应与清单逐字段一致"
    );

    let actual_tags: Vec<RawTagRow> = {
        let mut statement =
            connection.prepare("SELECT id, name, group_id FROM tags ORDER BY id;")?;
        statement
            .query_map([], |row| {
                Ok(RawTagRow {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    group_id: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut expected_tags: Vec<RawTagRow> = manifest
        .tags
        .iter()
        .map(|tag| RawTagRow {
            id: tag.id,
            name: tag.name.clone(),
            group_id: tag.group_id,
        })
        .collect();
    expected_tags.sort_unstable_by_key(|row| row.id);
    assert_eq!(
        actual_tags, expected_tags,
        "tags 表全部行应与清单逐字段一致"
    );

    let actual_media_tags: Vec<RawMediaTagRow> = {
        let mut statement = connection
            .prepare("SELECT media_id, tag_id FROM media_tags ORDER BY media_id, tag_id;")?;
        statement
            .query_map([], |row| {
                Ok(RawMediaTagRow {
                    media_id: row.get(0)?,
                    tag_id: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut expected_media_tags: Vec<RawMediaTagRow> = manifest
        .media_tags
        .iter()
        .map(|association| RawMediaTagRow {
            media_id: association.media_id,
            tag_id: association.tag_id,
        })
        .collect();
    expected_media_tags.sort_unstable_by_key(|row| (row.media_id, row.tag_id));
    assert_eq!(
        actual_media_tags, expected_media_tags,
        "media_tags 表全部行应与清单逐字段一致"
    );

    let actual_markers: Vec<RawMarkerRow> = {
        let mut statement = connection.prepare(
            "SELECT id, media_id, position_ms, note, created_at \
             FROM media_markers ORDER BY media_id, position_ms, id;",
        )?;
        statement
            .query_map([], |row| {
                Ok(RawMarkerRow {
                    id: row.get(0)?,
                    media_id: row.get(1)?,
                    position_ms: row.get(2)?,
                    note: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut expected_markers: Vec<RawMarkerRow> = manifest
        .markers
        .iter()
        .map(|marker| RawMarkerRow {
            id: marker.id,
            media_id: marker.media_id,
            position_ms: marker.position_ms,
            note: marker.note.clone(),
            created_at: marker.created_at.clone(),
        })
        .collect();
    expected_markers.sort_unstable_by_key(|row| (row.media_id, row.position_ms, row.id));
    assert_eq!(
        actual_markers, expected_markers,
        "media_markers 表全部行应与清单逐字段一致"
    );

    let actual_folder_order: Vec<RawFolderOrderRow> = {
        let mut statement = connection
            .prepare("SELECT folder, position FROM folder_order ORDER BY position, folder;")?;
        statement
            .query_map([], |row| {
                Ok(RawFolderOrderRow {
                    folder: row.get(0)?,
                    position: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut expected_folder_order: Vec<RawFolderOrderRow> = manifest
        .library
        .folder_order
        .iter()
        .map(|entry| RawFolderOrderRow {
            folder: entry.folder.clone(),
            position: entry.position,
        })
        .collect();
    expected_folder_order.sort_by(|left, right| {
        left.position.cmp(&right.position).then_with(|| {
            left.folder
                .to_ascii_lowercase()
                .cmp(&right.folder.to_ascii_lowercase())
        })
    });
    assert_eq!(
        actual_folder_order, expected_folder_order,
        "folder_order 表全部行应与清单逐字段一致"
    );

    Ok(())
}

fn verify_backend_api(
    backend: &dyn LibraryBackend,
    manifest: &FixtureManifest,
    expected_sort_mode: &str,
) -> TestResult {
    let all_records = all_expected_records(manifest);
    let expected_records_by_id: HashMap<i64, MediaRecord> = all_records
        .iter()
        .map(|record| (record.id, record.clone()))
        .collect();

    // 全部媒体与默认查询（按文件名升序）。
    let default_query = MediaQuery::default();
    let actual_default = backend.query_media(&default_query)?;
    let expected_default = sorted_records(
        manifest,
        |_| true,
        MediaSortField::FileName,
        SortDirection::Ascending,
    );
    assert_eq!(
        actual_default, expected_default,
        "默认查询应返回全部媒体且字段与清单一致（按文件名升序）"
    );
    assert_eq!(
        ids(&actual_default),
        vec![2, 4, 3, 7, 5, 6, 8, 1],
        "默认按文件名升序的媒体 id 顺序不符"
    );
    assert_eq!(
        backend.count_media(&default_query)?,
        manifest.media.len(),
        "默认查询计数应等于清单媒体总数"
    );
    assert_eq!(
        actual_default.len(),
        manifest.media.len(),
        "默认查询结果数量应等于清单媒体总数"
    );

    // 按文件夹查询：根目录、三层文件夹、空文件夹与子文件夹包含。
    let folder_query = |folder: &str, include_subfolders: bool| MediaQuery {
        location_kind: Some(MediaLocationKind::Library),
        folder: Some(folder.to_string()),
        include_subfolders,
        ..MediaQuery::default()
    };
    let root_exact_query = folder_query("", false);
    let root_exact = backend.query_media(&root_exact_query)?;
    assert_eq!(
        ids(&root_exact),
        vec![1],
        "根目录精确查询应只包含 folder = '' 的 root.jpg"
    );
    assert_eq!(
        root_exact,
        sorted_records(
            manifest,
            |media| media.location_kind == 0 && media.folder.is_empty(),
            MediaSortField::FileName,
            SortDirection::Ascending,
        ),
        "根目录精确查询记录字段应与清单一致"
    );
    assert_eq!(backend.count_media(&root_exact_query)?, 1);

    let root_recursive_query = folder_query("", true);
    let root_recursive = backend.query_media(&root_recursive_query)?;
    assert_eq!(
        sorted_ids(&root_recursive),
        vec![1, 2, 3, 4, 5, 6, 7],
        "根目录包含子文件夹应返回全部库内媒体并排除外部引用"
    );
    assert_eq!(
        root_recursive,
        sorted_records(
            manifest,
            |media| media.location_kind == 0,
            MediaSortField::FileName,
            SortDirection::Ascending,
        ),
        "根目录含子文件夹查询记录字段应与清单一致"
    );
    assert_eq!(backend.count_media(&root_recursive_query)?, 7);

    let feb_exact_query = folder_query("2月", false);
    assert!(
        backend.query_media(&feb_exact_query)?.is_empty(),
        "2月 文件夹没有直接存放的媒体"
    );
    assert_eq!(backend.count_media(&feb_exact_query)?, 0);

    let feb_recursive_query = folder_query("2月", true);
    let feb_recursive = backend.query_media(&feb_recursive_query)?;
    assert_eq!(
        ids(&feb_recursive),
        vec![2, 3],
        "2月 包含子文件夹应返回三层文件夹 2月\\2024\\春游 中的两张图片"
    );
    assert_eq!(
        feb_recursive,
        sorted_records(
            manifest,
            |media| {
                media.location_kind == 0
                    && (media.folder == "2月" || media.folder.starts_with("2月\\"))
            },
            MediaSortField::FileName,
            SortDirection::Ascending,
        )
    );
    assert_eq!(backend.count_media(&feb_recursive_query)?, 2);

    let feb_2024_exact_query = folder_query("2月\\2024", false);
    assert!(
        backend.query_media(&feb_2024_exact_query)?.is_empty(),
        "2月\\2024 文件夹没有直接存放的媒体"
    );
    let feb_2024_recursive_query = folder_query("2月\\2024", true);
    let feb_2024_recursive = backend.query_media(&feb_2024_recursive_query)?;
    assert_eq!(
        sorted_ids(&feb_2024_recursive),
        vec![2, 3],
        "2月\\2024 包含子文件夹应返回三层文件夹中的媒体"
    );
    assert_eq!(
        feb_2024_recursive,
        sorted_records(
            manifest,
            |media| media.location_kind == 0 && media.folder.starts_with("2月\\2024\\"),
            MediaSortField::FileName,
            SortDirection::Ascending,
        )
    );
    assert_eq!(backend.count_media(&feb_2024_recursive_query)?, 2);

    let deep_folder = "2月\\2024\\春游";
    let deep_exact_query = folder_query(deep_folder, false);
    let deep_exact = backend.query_media(&deep_exact_query)?;
    assert_eq!(
        ids(&deep_exact),
        vec![2, 3],
        "三层文件夹 2月\\2024\\春游 精确查询应返回 IMG_0001 与 IMG_0003"
    );
    assert_eq!(
        deep_exact,
        sorted_records(
            manifest,
            |media| media.location_kind == 0 && media.folder == deep_folder,
            MediaSortField::FileName,
            SortDirection::Ascending,
        )
    );
    assert_eq!(backend.count_media(&deep_exact_query)?, 2);
    assert_eq!(
        backend.query_media(&folder_query(deep_folder, true))?,
        deep_exact,
        "三层文件夹包含子文件夹查询应得到相同结果"
    );

    let videos_query = folder_query("视频", false);
    let videos = backend.query_media(&videos_query)?;
    assert_eq!(
        sorted_ids(&videos),
        vec![5, 6, 7],
        "视频 文件夹应返回三个视频，包括不可解析的 broken.mp4"
    );
    assert_eq!(
        videos,
        sorted_records(
            manifest,
            |media| media.location_kind == 0 && media.folder == "视频",
            MediaSortField::FileName,
            SortDirection::Ascending,
        )
    );
    assert_eq!(backend.count_media(&videos_query)?, 3);

    let october_query = folder_query("10月", false);
    let october = backend.query_media(&october_query)?;
    assert_eq!(
        ids(&october),
        vec![4],
        "10月 文件夹应保留已从磁盘删除的 IMG_0002.png 记录（只校验记录字段）"
    );
    assert_eq!(
        october,
        sorted_records(
            manifest,
            |media| media.location_kind == 0 && media.folder == "10月",
            MediaSortField::FileName,
            SortDirection::Ascending,
        )
    );
    assert_eq!(backend.count_media(&october_query)?, 1);

    let empty_folder_query = folder_query("待整理", true);
    assert!(
        backend.query_media(&empty_folder_query)?.is_empty(),
        "空文件夹 待整理 应没有任何媒体记录"
    );
    assert_eq!(backend.count_media(&empty_folder_query)?, 0);

    // 外部引用：只校验记录字段与绝对路径语义，不断言目标文件存在。
    let external_query = MediaQuery {
        location_kind: Some(MediaLocationKind::Referenced),
        ..MediaQuery::default()
    };
    let external = backend.query_media(&external_query)?;
    assert_eq!(ids(&external), vec![8], "外部引用查询应返回 ref.jpg");
    assert_eq!(
        external,
        sorted_records(
            manifest,
            |media| media.location_kind == 1,
            MediaSortField::FileName,
            SortDirection::Ascending,
        ),
        "外部引用记录字段应与清单一致"
    );
    assert_eq!(
        backend.count_media(&external_query)?,
        1,
        "外部引用数量应为 1"
    );
    let expected_external = manifest
        .media
        .iter()
        .find(|media| media.location_kind == 1)
        .expect("清单应包含一条外部引用媒体");
    assert_eq!(
        external[0].location_kind,
        MediaLocationKind::Referenced,
        "外部引用的 location_kind 应为 Referenced（数据库值 1）"
    );
    assert!(
        Path::new(&external[0].stored_path).is_absolute(),
        "外部引用的 stored_path 应为绝对路径，实际为 {}",
        external[0].stored_path
    );
    assert_eq!(external[0].stored_path, expected_external.stored_path);
    assert_eq!(
        external[0]
            .resolve_path(backend.library().root_path())
            .unwrap(),
        PathBuf::from(&expected_external.stored_path),
        "外部引用解析路径应直接返回绝对 stored_path"
    );
    let external_folder_query = MediaQuery {
        location_kind: Some(MediaLocationKind::Referenced),
        folder: Some(expected_external.folder.clone()),
        ..MediaQuery::default()
    };
    assert_eq!(
        backend.query_media(&external_folder_query)?,
        external,
        "按外部引用所在文件夹查询应返回同一条记录"
    );
    assert_eq!(backend.count_media(&external_folder_query)?, 1);

    // 文件名搜索（不区分大小写）。
    let search_cases: [(&str, Vec<i64>); 5] = [
        ("img", vec![2, 3, 4]),
        ("CLIP", vec![5, 6]),
        ("broken", vec![7]),
        ("ref", vec![8]),
        ("no-such-media", vec![]),
    ];
    for (text, expected_ids) in search_cases {
        let query = MediaQuery {
            search_text: Some(text.to_string()),
            ..MediaQuery::default()
        };
        let actual = backend.query_media(&query)?;
        let needle = text.to_lowercase();
        let expected = sorted_records(
            manifest,
            |media| media.file_name.to_lowercase().contains(needle.as_str()),
            MediaSortField::FileName,
            SortDirection::Ascending,
        );
        assert_eq!(
            sorted_ids(&actual),
            expected_ids,
            "文件名搜索 {text:?} 命中集合不符"
        );
        assert_eq!(
            actual, expected,
            "文件名搜索 {text:?} 的记录字段与排序应与清单一致"
        );
        assert_eq!(
            backend.count_media(&query)?,
            expected_ids.len(),
            "文件名搜索 {text:?} 计数不符"
        );
    }

    // 评分筛选：未评分与最低评分。
    let rating_cases: [(bool, Option<i32>, Vec<i64>); 4] = [
        (true, None, vec![4, 7, 8]),
        (false, Some(3), vec![1, 2, 5]),
        (false, Some(5), vec![1]),
        (false, Some(1), vec![1, 2, 3, 5, 6]),
    ];
    for (unrated_only, min_rating, expected_ids) in rating_cases {
        let query = MediaQuery {
            unrated_only,
            min_rating,
            ..MediaQuery::default()
        };
        let actual = backend.query_media(&query)?;
        let expected = sorted_records(
            manifest,
            |media| {
                if unrated_only {
                    media.rating == 0
                } else if let Some(minimum) = min_rating {
                    media.rating >= minimum
                } else {
                    true
                }
            },
            MediaSortField::FileName,
            SortDirection::Ascending,
        );
        assert_eq!(
            sorted_ids(&actual),
            expected_ids,
            "评分筛选 unrated_only={unrated_only} min_rating={min_rating:?} 命中集合不符"
        );
        assert_eq!(
            actual, expected,
            "评分筛选 unrated_only={unrated_only} min_rating={min_rating:?} 记录字段与排序不符"
        );
        assert_eq!(
            backend.count_media(&query)?,
            expected_ids.len(),
            "评分筛选 unrated_only={unrated_only} min_rating={min_rating:?} 计数不符"
        );
    }

    // 标签筛选：TagMatchMode::All 与 Any。
    let media_has_tags = |media_id: i64, tag_ids: &[i64], tag_match: TagMatchMode| -> bool {
        let media_tag_ids: Vec<i64> = manifest
            .media_tags
            .iter()
            .filter(|association| association.media_id == media_id)
            .map(|association| association.tag_id)
            .collect();
        match tag_match {
            TagMatchMode::All => tag_ids.iter().all(|tag_id| media_tag_ids.contains(tag_id)),
            TagMatchMode::Any => tag_ids.iter().any(|tag_id| media_tag_ids.contains(tag_id)),
        }
    };
    let tag_cases: [(Vec<i64>, TagMatchMode, Vec<i64>); 8] = [
        (vec![1, 2], TagMatchMode::All, vec![2]),
        (vec![1, 2], TagMatchMode::Any, vec![1, 2]),
        (vec![1, 3], TagMatchMode::All, vec![1]),
        (vec![1, 3], TagMatchMode::Any, vec![1, 2, 5]),
        (vec![3, 5], TagMatchMode::All, vec![]),
        (vec![3, 5], TagMatchMode::Any, vec![1, 4, 5, 6, 8]),
        (vec![4], TagMatchMode::Any, vec![3, 7]),
        (vec![5], TagMatchMode::All, vec![4, 6, 8]),
    ];
    for (tag_ids, tag_match, expected_ids) in tag_cases {
        let query = MediaQuery {
            tag_ids: tag_ids.clone(),
            tag_match,
            ..MediaQuery::default()
        };
        let actual = backend.query_media(&query)?;
        let expected = sorted_records(
            manifest,
            |media| media_has_tags(media.id, &tag_ids, tag_match),
            MediaSortField::FileName,
            SortDirection::Ascending,
        );
        assert_eq!(
            sorted_ids(&actual),
            expected_ids,
            "标签筛选 tag_ids={tag_ids:?} tag_match={tag_match:?} 命中集合不符"
        );
        assert_eq!(
            actual, expected,
            "标签筛选 tag_ids={tag_ids:?} tag_match={tag_match:?} 记录字段与排序不符"
        );
        assert_eq!(
            backend.count_media(&query)?,
            expected_ids.len(),
            "标签筛选 tag_ids={tag_ids:?} tag_match={tag_match:?} 计数不符"
        );
    }

    // 各排序字段与方向（升序、降序）。
    let sort_fields = [
        MediaSortField::FileName,
        MediaSortField::Size,
        MediaSortField::Duration,
        MediaSortField::LastWriteTime,
        MediaSortField::Rating,
        MediaSortField::ImportedAt,
    ];
    for field in sort_fields {
        for direction in [SortDirection::Ascending, SortDirection::Descending] {
            let query = MediaQuery {
                sort_field: field,
                sort_direction: direction,
                ..MediaQuery::default()
            };
            let actual = backend.query_media(&query)?;
            let expected = sorted_records(manifest, |_| true, field, direction);
            assert_eq!(
                actual, expected,
                "排序字段 {field:?} 方向 {direction:?} 的结果顺序不符"
            );
            assert_eq!(
                backend.count_media(&query)?,
                manifest.media.len(),
                "排序字段 {field:?} 方向 {direction:?} 的计数不应变化"
            );
        }
    }

    // 随机排序：只要求结果集合与全部媒体一致（同种子可复现）。
    let expected_id_set: Vec<i64> = {
        let mut expected_ids: Vec<i64> = manifest.media.iter().map(|media| media.id).collect();
        expected_ids.sort_unstable();
        expected_ids
    };
    for seed in [0_i32, 42, -12345] {
        let query = MediaQuery {
            sort_field: MediaSortField::Random,
            random_seed: seed,
            ..MediaQuery::default()
        };
        let first = backend.query_media(&query)?;
        let second = backend.query_media(&query)?;
        assert_eq!(first, second, "相同随机种子 seed={seed} 应产生相同顺序");
        assert_eq!(
            sorted_ids(&first),
            expected_id_set,
            "随机排序 seed={seed} 的结果集合应与全部媒体一致"
        );
        for record in &first {
            assert_eq!(
                Some(record),
                expected_records_by_id.get(&record.id),
                "随机排序 seed={seed} 不应改变媒体 {} 的字段",
                record.id
            );
        }
    }

    // 文件夹条目聚合。
    let actual_folders = backend.get_folders()?;
    let mut folder_counts: BTreeMap<(i64, String), i32> = BTreeMap::new();
    for media in &manifest.media {
        *folder_counts
            .entry((media.location_kind, media.folder.clone()))
            .or_insert(0) += 1;
    }
    let mut expected_folders: Vec<FolderEntry> = folder_counts
        .into_iter()
        .map(|((location_kind, folder), count)| FolderEntry {
            location_kind: MediaLocationKind::from_db_int(location_kind)
                .unwrap_or_else(|message| panic!("清单 folder location_kind 非法: {message}")),
            folder,
            count,
        })
        .collect();
    expected_folders.sort_by(|left, right| {
        left.location_kind
            .as_db_int()
            .cmp(&right.location_kind.as_db_int())
            .then_with(|| {
                left.folder
                    .to_ascii_lowercase()
                    .cmp(&right.folder.to_ascii_lowercase())
            })
    });
    assert_eq!(
        actual_folders, expected_folders,
        "get_folders 的文件夹条目与计数应与清单媒体聚合一致"
    );
    let expected_folder_entries = [
        (MediaLocationKind::Library, "", 1),
        (MediaLocationKind::Library, "10月", 1),
        (MediaLocationKind::Library, "2月\\2024\\春游", 2),
        (MediaLocationKind::Library, "视频", 3),
    ];
    for (kind, folder, count) in expected_folder_entries {
        let entry = actual_folders
            .iter()
            .find(|entry| entry.location_kind == kind && entry.folder == folder)
            .unwrap_or_else(|| panic!("get_folders 缺少条目 {kind:?} {folder}"));
        assert_eq!(entry.count, count, "文件夹 {folder} 的直接媒体数量不符");
    }
    let referenced_folders: Vec<&FolderEntry> = actual_folders
        .iter()
        .filter(|entry| entry.location_kind == MediaLocationKind::Referenced)
        .collect();
    assert_eq!(referenced_folders.len(), 1);
    assert_eq!(referenced_folders[0].folder, expected_external.folder);
    assert_eq!(referenced_folders[0].count, 1);
    assert!(
        actual_folders.iter().all(|entry| entry.folder != "待整理"
            && entry.folder != "2月"
            && entry.folder != "2月\\2024"
            && entry.folder != "external"),
        "没有直接媒体的目录（含空文件夹与外部引用源目录）不应出现在 get_folders 中"
    );
    assert_eq!(
        actual_folders.iter().map(|entry| entry.count).sum::<i32>(),
        i32::try_from(manifest.media.len())?,
        "get_folders 计数总和应等于媒体总数"
    );

    // 清单记录的物理目录应在副本中存在（文件夹树语义）。
    for folder in &manifest.library.physical_folders {
        let path = Path::new(backend.library().root_path()).join(folder);
        assert!(
            path.is_dir(),
            "清单 physical_folders 中的目录 {} 应在复制的夹具中存在",
            path.display()
        );
    }

    // 标签分组与标签。
    let actual_groups = backend.get_tag_groups()?;
    let mut expected_groups: Vec<TagGroup> = manifest
        .tag_groups
        .iter()
        .map(|group| TagGroup {
            id: group.id,
            name: group.name.clone(),
        })
        .collect();
    expected_groups.sort_by(|left, right| {
        left.name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
    });
    assert_eq!(
        actual_groups, expected_groups,
        "get_tag_groups 应与清单标签分组一致并按名称排序"
    );
    assert_eq!(actual_groups.len(), 3, "应有 3 个标签分组");

    let actual_tags = backend.get_tags()?;
    let mut expected_tags: Vec<Tag> = manifest
        .tags
        .iter()
        .map(|tag| Tag {
            id: tag.id,
            name: tag.name.clone(),
            media_count: tag.media_count,
            group_id: tag.group_id,
        })
        .collect();
    expected_tags.sort_by(|left, right| {
        left.name
            .to_ascii_lowercase()
            .cmp(&right.name.to_ascii_lowercase())
            .then_with(|| left.id.cmp(&right.id))
    });
    assert_eq!(
        actual_tags, expected_tags,
        "get_tags 应与清单标签一致（含 media_count 与 group_id）并按名称排序"
    );
    assert_eq!(actual_tags.len(), 5, "应有 5 个标签");
    assert_eq!(
        actual_tags.iter().map(|tag| tag.media_count).sum::<i32>(),
        i32::try_from(manifest.media_tags.len())?,
        "标签 media_count 总和应等于媒体-标签关联总数"
    );
    let empty_group = actual_groups
        .iter()
        .find(|group| group.name == "空分组")
        .expect("标签分组中应包含空分组");
    assert!(
        actual_tags
            .iter()
            .all(|tag| tag.group_id != Some(empty_group.id)),
        "空分组不应包含任何标签"
    );

    // 媒体-标签关联（含每个标签的 media_count 与 group_id）。
    let manifest_tags_by_id: HashMap<i64, Tag> = manifest
        .tags
        .iter()
        .map(|tag| {
            (
                tag.id,
                Tag {
                    id: tag.id,
                    name: tag.name.clone(),
                    media_count: tag.media_count,
                    group_id: tag.group_id,
                },
            )
        })
        .collect();
    let mut expected_media_tags: HashMap<i64, Vec<Tag>> = HashMap::new();
    for association in &manifest.media_tags {
        let tag = manifest_tags_by_id
            .get(&association.tag_id)
            .unwrap_or_else(|| panic!("媒体-标签关联引用了未知标签 {}", association.tag_id))
            .clone();
        expected_media_tags
            .entry(association.media_id)
            .or_default()
            .push(tag);
    }
    for tags in expected_media_tags.values_mut() {
        tags.sort_by(|left, right| {
            left.name
                .to_ascii_lowercase()
                .cmp(&right.name.to_ascii_lowercase())
                .then_with(|| left.id.cmp(&right.id))
        });
    }
    let actual_media_tags = backend.get_all_media_tags()?;
    assert_eq!(
        actual_media_tags, expected_media_tags,
        "get_all_media_tags 应与清单 media_tags 一致"
    );
    assert_eq!(
        actual_media_tags
            .values()
            .map(|tags| tags.len())
            .sum::<usize>(),
        manifest.media_tags.len(),
        "媒体-标签关联总数应等于清单 media_tags 行数"
    );

    // 每个媒体的进度标记（按 position_ms、id 排序）。
    for media in &manifest.media {
        let mut expected_markers: Vec<MediaMarker> = manifest
            .markers
            .iter()
            .filter(|marker| marker.media_id == media.id)
            .map(marker_from_manifest)
            .collect();
        expected_markers.sort_by(|left, right| {
            left.position_ms
                .cmp(&right.position_ms)
                .then_with(|| left.id.cmp(&right.id))
        });
        let actual_markers = backend.get_markers(media.id)?;
        assert_eq!(
            actual_markers, expected_markers,
            "media {} 的进度标记应与清单一致",
            media.id
        );
    }
    assert_eq!(
        backend.get_markers(5)?.len(),
        3,
        "clip.mp4 应有 3 个进度标记"
    );

    // 每个媒体的元数据（含 broken.mp4 的空元数据行）。
    for media in &manifest.media {
        let expected_metadata = media.metadata.as_ref().map(metadata_from_manifest);
        let actual_metadata = backend.get_metadata(media.id)?;
        assert_eq!(
            actual_metadata, expected_metadata,
            "media {} 的元数据应与清单一致",
            media.id
        );
    }
    let broken_metadata = backend
        .get_metadata(7)?
        .expect("broken.mp4 应存在一条空元数据行");
    assert!(
        broken_metadata.width.is_none()
            && broken_metadata.height.is_none()
            && broken_metadata.duration_ms.is_none()
            && broken_metadata.video_codec.is_none()
            && broken_metadata.audio_codec.is_none()
            && broken_metadata.bitrate.is_none()
            && broken_metadata.frame_rate.is_none(),
        "broken.mp4 的元数据除 extracted_at 外应全部为 None"
    );
    assert!(
        !broken_metadata.extracted_at.is_empty(),
        "broken.mp4 空元数据行的 extracted_at 不应为空"
    );
    assert_eq!(
        backend.get_metadata(9_999)?,
        None,
        "不存在的媒体 id 应返回 None 元数据"
    );

    // 从未分析过的视频查询：broken.mp4 已有（空）元数据行，因此所有视频都“已分析过”。
    let video_scope = MediaQuery::default();
    assert_eq!(
        backend.count_videos_without_metadata(&video_scope)?,
        0,
        "所有视频都应已有 media_metadata 行（含 broken.mp4 的空元数据行）"
    );
    assert!(
        backend
            .query_videos_without_metadata(&video_scope, 0, 10)?
            .is_empty(),
        "query_videos_without_metadata 应返回空列表"
    );

    let durations = backend.query_video_durations(&video_scope)?;
    let mut expected_durations: Vec<VideoDurationEntry> = manifest
        .media
        .iter()
        .filter(|media| media.kind == 1)
        .map(|media| {
            let metadata = media.metadata.as_ref();
            VideoDurationEntry {
                record: record_from_manifest(media),
                duration_ms: metadata.and_then(|value| value.duration_ms).unwrap_or(0),
                width: metadata.and_then(|value| value.width),
                height: metadata.and_then(|value| value.height),
                visual_hash: None,
            }
        })
        .collect();
    expected_durations.sort_by(|left, right| {
        left.duration_ms
            .cmp(&right.duration_ms)
            .then_with(|| {
                left.record
                    .file_name
                    .to_ascii_lowercase()
                    .cmp(&right.record.file_name.to_ascii_lowercase())
            })
            .then_with(|| left.record.id.cmp(&right.record.id))
    });
    assert_eq!(
        durations, expected_durations,
        "query_video_durations 应与清单元数据中的视频时长/分辨率一致"
    );
    assert_eq!(
        durations
            .iter()
            .map(|entry| (entry.record.id, entry.duration_ms))
            .collect::<Vec<_>>(),
        vec![(7, 0), (6, 1000), (5, 2000)],
        "视频时长排序应为 broken.mp4(0) → clip_short.mp4(1000) → clip.mp4(2000)"
    );

    // 文件夹排序方式与顶层手动顺序。
    let actual_order = backend.get_folder_order()?;
    let mut expected_folder_rows: Vec<(i64, String)> = manifest
        .library
        .folder_order
        .iter()
        .map(|entry| (entry.position, entry.folder.clone()))
        .collect();
    expected_folder_rows.sort_by(|left, right| {
        left.0.cmp(&right.0).then_with(|| {
            left.1
                .to_ascii_lowercase()
                .cmp(&right.1.to_ascii_lowercase())
        })
    });
    let expected_order = FolderOrderState {
        mode: match manifest.library.folder_sort_mode.as_str() {
            "name" => FolderSortMode::Name,
            "manual" => FolderSortMode::Manual,
            other => panic!("清单 folder_sort_mode 非法: {other}"),
        },
        folders: expected_folder_rows
            .into_iter()
            .map(|(_, folder)| folder)
            .collect(),
    };
    assert_eq!(
        actual_order, expected_order,
        "get_folder_order 的排序模式与手动顺序应与清单一致"
    );
    match expected_sort_mode {
        "manual" => {
            assert_eq!(
                actual_order.mode,
                FolderSortMode::Manual,
                "手动排序夹具的 folder_sort_mode 应为 manual"
            );
            let expected_manual = ["视频", "2月", "10月", "待整理"].map(String::from);
            assert_eq!(
                actual_order.folders.as_slice(),
                expected_manual.as_slice(),
                "手动排序夹具的 folder_order 应为 视频、2月、10月、待整理"
            );
        }
        "name" => {
            assert_eq!(
                actual_order.mode,
                FolderSortMode::Name,
                "名称排序夹具的 folder_sort_mode 应为 name"
            );
            assert!(
                actual_order.folders.is_empty(),
                "名称排序夹具的 folder_order 应为空"
            );
        }
        other => panic!("未知期望排序模式: {other}"),
    }

    // 缩略图存在性、文件列表、大小与 JPEG 文件头。
    let thumbnail_dir = Path::new(backend.library().root_path())
        .join(".frameshelf")
        .join("thumbnails");
    let mut actual_thumbnail_files = Vec::new();
    for entry in fs::read_dir(&thumbnail_dir)? {
        let entry = entry?;
        assert!(
            entry.file_type()?.is_file(),
            "缩略图目录不应包含子目录: {}",
            entry.path().display()
        );
        actual_thumbnail_files.push(entry.file_name().to_string_lossy().into_owned());
    }
    actual_thumbnail_files.sort();
    let mut expected_thumbnail_files: Vec<String> = manifest
        .thumbnails
        .iter()
        .map(|thumbnail| thumbnail.file_name.clone())
        .collect();
    expected_thumbnail_files.sort();
    assert_eq!(
        actual_thumbnail_files, expected_thumbnail_files,
        "缩略图目录文件列表应与清单一致"
    );
    assert_eq!(actual_thumbnail_files.len(), 6, "夹具应有 6 张缩略图");
    for thumbnail in &manifest.thumbnails {
        assert!(
            thumbnail.is_jpeg,
            "清单中缩略图（media_id={}）应标记为 JPEG",
            thumbnail.media_id
        );
        assert_eq!(
            thumbnail.sha256.len(),
            64,
            "缩略图（media_id={}）的 sha256 应为 64 位十六进制字符串",
            thumbnail.media_id
        );
        assert!(
            thumbnail
                .sha256
                .chars()
                .all(|character| character.is_ascii_hexdigit()),
            "缩略图（media_id={}）的 sha256 应仅含十六进制字符",
            thumbnail.media_id
        );
        assert_eq!(
            thumbnail.file_name,
            format!("{}.jpg", thumbnail.media_id),
            "缩略图文件名应为 <media.id>.jpg"
        );
        let thumbnail_path = thumbnail_dir.join(&thumbnail.file_name);
        let bytes = fs::read(&thumbnail_path).unwrap_or_else(|error| {
            panic!("读取缩略图 {} 失败: {error}", thumbnail_path.display())
        });
        assert_eq!(
            u64::try_from(bytes.len())?,
            thumbnail.size_bytes,
            "缩略图 {} 大小应与清单一致",
            thumbnail.file_name
        );
        assert!(
            bytes.len() >= 3 && bytes[..3] == [0xFF, 0xD8, 0xFF],
            "缩略图 {} 应以 JPEG 文件头 FF D8 FF 开头",
            thumbnail.file_name
        );
    }
    for media in &manifest.media {
        let has_manifest_thumbnail = manifest
            .thumbnails
            .iter()
            .any(|thumbnail| thumbnail.media_id == media.id);
        let thumbnail_path = thumbnail_dir.join(format!("{}.jpg", media.id));
        assert_eq!(
            thumbnail_path.is_file(),
            has_manifest_thumbnail,
            "媒体 {} 的缩略图存在性应与清单一致",
            media.id
        );
    }

    Ok(())
}

fn verify_fixture(fixture_name: &str, expected_sort_mode: &str) -> TestResult {
    let fixtures = fixtures_dir();
    let manifest = load_manifest(&fixtures, fixture_name)?;
    assert_eq!(
        manifest.library.format_version, 1,
        "清单 library.format_version 应为 1"
    );
    assert_eq!(
        manifest.library.schema_version, 1,
        "清单 library.schema_version 应为 1"
    );
    assert_eq!(
        manifest.library.folder_sort_mode, expected_sort_mode,
        "清单 folder_sort_mode 应等于夹具预期值"
    );
    assert_eq!(
        manifest.library.library_info.folder_sort_mode, expected_sort_mode,
        "清单 library_info.folder_sort_mode 应等于夹具预期值"
    );
    assert_eq!(
        manifest.library.library_info.schema_version, "1",
        "清单 library_info.schema_version 应为 '1'"
    );

    let temp_dir = tempfile::tempdir()?;
    let copied_root = temp_dir.path().join(fixture_name);
    copy_dir_all(&fixtures.join(fixture_name), &copied_root)?;

    let library = Library::new(
        copied_root.to_string_lossy().into_owned(),
        manifest.library.name.clone(),
    );
    assert_eq!(
        library.name(),
        manifest.library.name,
        "资源库显示名称应与清单一致"
    );
    assert_eq!(
        library.manifest_path(),
        copied_root.join(".frameshelf").join("library.json"),
        "资源库标识文件路径应为 <root>/.frameshelf/library.json"
    );
    assert_eq!(
        library.database_path(),
        copied_root.join(".frameshelf").join("library.db"),
        "资源库数据库路径应为 <root>/.frameshelf/library.db"
    );

    verify_library_manifest(&library, &manifest)?;

    // 独立于存储实现，直接用只读 SQLite 连接校验复制后的数据库结构与全部行。
    {
        let connection =
            Connection::open_with_flags(library.database_path(), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        verify_database_schema(&connection)?;
        verify_database_rows(&connection, &manifest)?;
    }

    // 通过公开存储与 LibraryBackend API 读取。
    let store = SqliteLibraryStore::open_library(&library)?;
    assert_eq!(
        store.database_path(),
        library.database_path(),
        "存储使用的数据库路径应与 Library::database_path 一致"
    );
    let backend: &dyn LibraryBackend = &store;
    assert_eq!(
        backend.library().name(),
        manifest.library.name,
        "backend.library() 的名称应与清单一致"
    );
    assert_eq!(
        backend.library().root_path(),
        library.root_path(),
        "backend.library() 的根路径应指向复制的临时资源库"
    );
    verify_backend_api(backend, &manifest, expected_sort_mode)?;

    Ok(())
}

/// 只计数、不写文件的生成器：用于确认旧版夹具的缩略图缓存被直接复用。
struct CountingGenerator {
    calls: Arc<AtomicUsize>,
}

impl ThumbnailGenerator for CountingGenerator {
    fn name(&self) -> &'static str {
        "legacy-fixture-counting-generator"
    }

    fn try_generate(
        &self,
        _request: &ThumbnailRequest,
        _cancel: &CancelToken,
    ) -> frameshelf_core::Result<bool> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(false)
    }
}

/// 旧版夹具缩略图缓存复用：命中 `<id>.jpg` 时不调用任何生成器，返回原文件内容，
/// 且文件名/JPEG 格式满足新实现直接显示的要求（P5-06）。
fn verify_legacy_thumbnail_cache_reuse(fixture_name: &str) -> TestResult {
    let fixtures = fixtures_dir();
    let manifest = load_manifest(&fixtures, fixture_name)?;
    let temp_dir = tempfile::tempdir()?;
    let copied_root = temp_dir.path().join(fixture_name);
    copy_dir_all(&fixtures.join(fixture_name), &copied_root)?;

    let library = Library::new(
        copied_root.to_string_lossy().into_owned(),
        manifest.library.name.clone(),
    );
    let store = SqliteLibraryStore::open_library(&library)?;
    let records = store.query_media(&MediaQuery::default())?;

    let calls = Arc::new(AtomicUsize::new(0));
    let generator: Arc<dyn ThumbnailGenerator> = Arc::new(CountingGenerator {
        calls: Arc::clone(&calls),
    });
    let service = ThumbnailService::new_with_kind_generators(
        Arc::clone(&generator),
        Arc::clone(&generator),
        generator,
        Arc::new(MediaPlaybackCoordinator::new()),
        0,
    );
    let token = CancelToken::new();

    let now = SystemTime::now();
    let past = now - Duration::from_secs(3600);
    assert!(
        !manifest.thumbnails.is_empty(),
        "旧版夹具应至少包含一张缩略图"
    );

    let mut verified = 0usize;
    for thumbnail in &manifest.thumbnails {
        let manifest_media = manifest
            .media
            .iter()
            .find(|media| media.id == thumbnail.media_id)
            .unwrap_or_else(|| panic!("夹具缩略图引用了不存在的媒体 id {}", thumbnail.media_id));
        if manifest_media.location_kind != 0 {
            // 外部引用记录保存的是生成夹具机器上的绝对路径；换机器后源文件不存在，
            // 旧版行为是不复用缩略图而直接返回 null，因此这里只验证库内媒体。
            continue;
        }
        let record = records
            .iter()
            .find(|record| record.id == thumbnail.media_id)
            .unwrap_or_else(|| panic!("夹具缩略图引用了不存在的媒体 id {}", thumbnail.media_id));
        verified += 1;
        let media_path = record.resolve_path(library.root_path()).unwrap();
        let thumbnail_path = library.thumbnail_directory().join(&thumbnail.file_name);
        assert!(
            media_path.is_file(),
            "缩略图对应的媒体文件应存在: {}",
            media_path.display()
        );
        assert!(
            thumbnail_path.is_file(),
            "旧版缩略图文件应存在: {}",
            thumbnail_path.display()
        );

        // 把媒体文件时间调到过去、缩略图时间调到当前，避免复制顺序影响新鲜度判定。
        for (path, modified) in [(&media_path, past), (&thumbnail_path, now)] {
            let file = OpenOptions::new().write(true).open(path)?;
            file.set_times(FileTimes::new().set_modified(modified))?;
        }

        let original_bytes = fs::read(&thumbnail_path)?;
        let returned = service
            .get_thumbnail(&library, record, &token)?
            .unwrap_or_else(|| panic!("旧版缓存应被复用: {}", thumbnail_path.display()));
        assert_eq!(
            returned, thumbnail_path,
            "旧版缩略图路径应为 .frameshelf/thumbnails/{}.jpg",
            thumbnail.media_id
        );
        assert_eq!(
            fs::read(&returned)?,
            original_bytes,
            "复用旧版缩略图不应改写文件内容（media_id={}）",
            thumbnail.media_id
        );
    }

    assert!(
        verified >= 5,
        "应验证至少 5 张库内媒体的旧版缩略图缓存，实际 {verified}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "旧版夹具缩略图全部命中缓存时不应调用生成器"
    );
    Ok(())
}

fn fixture_available(fixtures: &Path, fixture_name: &str) -> bool {
    fixtures
        .join(format!("{fixture_name}.manifest.json"))
        .is_file()
        && fixtures.join(fixture_name).is_dir()
}

#[test]
fn legacy_library_name_fixture_matches_manifest() -> TestResult {
    let fixtures = fixtures_dir();
    if !fixture_available(&fixtures, "legacy-library") {
        eprintln!(
            "跳过旧版资源库夹具兼容性测试：未找到夹具目录 {}（可通过 FRAMESHELF_FIXTURES_DIR 指定）",
            fixtures.display()
        );
        return Ok(());
    }
    verify_fixture("legacy-library", "name")
}

#[test]
fn legacy_library_manual_fixture_matches_manifest() -> TestResult {
    let fixtures = fixtures_dir();
    if !fixture_available(&fixtures, "legacy-library-manual") {
        eprintln!(
            "跳过旧版资源库夹具兼容性测试：未找到夹具目录 {}（可通过 FRAMESHELF_FIXTURES_DIR 指定）",
            fixtures.display()
        );
        return Ok(());
    }
    verify_fixture("legacy-library-manual", "manual")
}

#[test]
fn legacy_fixture_thumbnail_cache_is_reused_without_generating() -> TestResult {
    let fixtures = fixtures_dir();
    if !fixture_available(&fixtures, "legacy-library")
        || !fixture_available(&fixtures, "legacy-library-manual")
    {
        eprintln!(
            "跳过旧版缩略图缓存复用测试：未找到夹具目录 {}（可通过 FRAMESHELF_FIXTURES_DIR 指定）",
            fixtures.display()
        );
        return Ok(());
    }
    verify_legacy_thumbnail_cache_reuse("legacy-library")?;
    verify_legacy_thumbnail_cache_reuse("legacy-library-manual")
}
