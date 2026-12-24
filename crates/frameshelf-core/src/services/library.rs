//! 资源库服务（创建、打开与打开存储）。
//!
//! 对应旧版 `Services/LibraryService.cs`（以及 `ILibraryService.cs`）：在一个文件夹中
//! 创建和打开资源库。服务本身不保存任何状态，可在多线程间共享。
//!
//! 除了模块级自由函数外，还提供零尺寸的 [`LibraryService`] 包装类型，方法语义与旧版一致。
//!
//! 关于隐藏属性：旧版创建资源库时会尽力给 `.frameshelf` 目录设置 Windows 隐藏属性
//! （失败不阻断）。核心 crate 不调用 Windows API，因此这里只负责创建 `.frameshelf` 目录；
//! 隐藏属性由平台层在调用 [`create`] 成功后自行设置。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{Error, Result};
use crate::models::{Library, LibraryManifest};
use crate::store::SqliteLibraryStore;

const ALREADY_LIBRARY_MESSAGE: &str = "该文件夹已经是资源库。";
const NOT_A_LIBRARY_MESSAGE: &str = "该文件夹不是资源库。";
const CORRUPT_MANIFEST_MESSAGE: &str = "资源库标识文件已损坏。";
const NEWER_FORMAT_VERSION_MESSAGE: &str = "该资源库由更新版本的 FrameShelf 创建，无法打开。";
const UNSUPPORTED_FORMAT_VERSION_MESSAGE: &str = "该资源库的格式版本不受支持。";
const EMPTY_ROOT_MESSAGE: &str = "资源库根目录不能为空。";

/// 资源库服务的无状态包装类型（对应旧版 `LibraryService`）。
#[derive(Debug, Clone, Copy, Default)]
pub struct LibraryService;

impl LibraryService {
    /// 创建服务实例。
    pub const fn new() -> Self {
        Self
    }

    /// 当文件夹中包含资源库清单（`.frameshelf/library.json`）时返回 `true`。
    pub fn is_library(&self, folder_path: &str) -> bool {
        is_library(folder_path)
    }

    /// 在给定文件夹中创建资源库。该文件夹已经是资源库时返回 [`Error::Invalid`]。
    pub fn create(&self, root_path: &str, name: &str) -> Result<Library> {
        create(root_path, name)
    }

    /// 打开给定文件夹中的资源库，并校验其格式版本。
    pub fn open(&self, root_path: &str) -> Result<Library> {
        open(root_path)
    }

    /// 打开资源库；数据确认损坏时返回 [`OpenOutcome::Corrupt`]，由调用方决定是否重建。
    pub fn open_checked(&self, root_path: &str) -> Result<OpenOutcome> {
        open_checked(root_path)
    }

    /// 在用户确认后丢弃损坏的数据目录（改名为带时间戳的备份）并重建资源库。
    pub fn recreate_after_corruption(&self, root_path: &str) -> Result<OpenedLibrary> {
        recreate_after_corruption(root_path)
    }

    /// 打开资源库数据库，并应用待执行的迁移。
    pub fn open_store(&self, library: &Library) -> Result<Arc<SqliteLibraryStore>> {
        open_store(library)
    }
}

/// 当文件夹中包含资源库清单（`.frameshelf/library.json`）时返回 `true`。
///
/// 与旧版 `IsLibrary` 一致：空白路径、无效路径或任何 IO/权限错误都返回 `false`。
/// 数据目录与清单文件名比较不区分大小写。
pub fn is_library(folder_path: &str) -> bool {
    if folder_path.trim().is_empty() {
        return false;
    }

    let library = Library::new(folder_path, String::new());
    resolve_manifest_path(Path::new(library.root_path())).is_some()
}

/// 在给定文件夹中创建资源库：`.frameshelf` 数据目录、`library.json` 清单和已初始化的数据库。
///
/// - 根路径规范化与旧版一致（绝对路径并去掉末尾目录分隔符）；
/// - 该文件夹已经是资源库时返回 [`Error::Invalid`]，消息为旧版中文文案；
/// - 名称去首尾空白，空则回退为根文件夹名，再为空则使用完整根路径；
/// - `createdAt` 写入当前 UTC 时间的旧版 `"O"` 格式文本；
/// - `.frameshelf` 的隐藏属性由平台层尽力设置，核心层只创建目录（见模块文档）。
pub fn create(root_path: &str, name: &str) -> Result<Library> {
    if root_path.trim().is_empty() {
        return Err(Error::Invalid(EMPTY_ROOT_MESSAGE.to_string()));
    }

    let full_root_path = Library::new(root_path, String::new())
        .root_path()
        .to_string();

    if is_library(&full_root_path) {
        return Err(Error::Invalid(ALREADY_LIBRARY_MESSAGE.to_string()));
    }

    let resolved_name = resolve_create_name(&full_root_path, name);

    fs::create_dir_all(&full_root_path)?;

    let library = Library::new(&full_root_path, resolved_name.clone());
    fs::create_dir_all(library.data_directory())?;

    let manifest = LibraryManifest {
        format_version: Library::CURRENT_FORMAT_VERSION,
        name: resolved_name,
        created_at: format_utc_now(),
    };
    write_manifest_atomically(&library.manifest_path(), &manifest)?;

    let store = SqliteLibraryStore::open_library(&library)?;
    store.initialize()?;
    drop(store);

    Ok(library)
}

/// 原子写入清单：先写同目录临时文件并落盘，再改名覆盖目标。
///
/// 清单只写了一半时，下次打开会被判定为损坏并触发数据丢弃流程，因此这里绝不能
/// 让半截内容出现在最终路径上。
fn write_manifest_atomically(path: &Path, manifest: &LibraryManifest) -> Result<()> {
    let json = serde_json::to_string_pretty(manifest)?;
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "library.json".to_string());
    let temp_path = path.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));

    let result = (|| -> Result<()> {
        let mut file = fs::File::create(&temp_path)?;
        std::io::Write::write_all(&mut file, json.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, path)?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

/// 打开给定文件夹中的资源库，并校验其格式版本。
///
/// - 该处不存在资源库清单时返回 [`Error::NotFound`]；
/// - 清单读取失败（权限、共享冲突等 IO 错误）时原样返回 [`Error::Io`]，**不**视为损坏；
/// - 清单解析失败或内容为 JSON `null`/非对象时返回 [`Error::Corrupt`]（“资源库标识文件已损坏。”）；
/// - 格式版本高于当前版本或低于当前版本时返回 [`Error::Invalid`]；
/// - 清单名称为空白时回退为根文件夹名；
/// - 与旧版 `OpenAsync` 一致，这里只校验清单，不打开数据库；数据库在 [`open_store`] 时打开并应用迁移。
pub fn open(root_path: &str) -> Result<Library> {
    if root_path.trim().is_empty() {
        return Err(Error::Invalid(EMPTY_ROOT_MESSAGE.to_string()));
    }

    let full_root_path = Library::new(root_path, String::new())
        .root_path()
        .to_string();

    let Some(manifest_path) = resolve_manifest_path(Path::new(&full_root_path)) else {
        return Err(Error::NotFound(NOT_A_LIBRARY_MESSAGE.to_string()));
    };

    // 读取失败是瞬时/环境问题（文件被占用、权限不足、网络盘抖动），只有解析失败才说明内容损坏。
    let json = fs::read_to_string(&manifest_path)?;
    let value: serde_json::Value = serde_json::from_str(&json)
        .map_err(|_| Error::Corrupt(CORRUPT_MANIFEST_MESSAGE.to_string()))?;

    if !value.is_object() {
        return Err(Error::Corrupt(CORRUPT_MANIFEST_MESSAGE.to_string()));
    }

    let manifest: LibraryManifest = serde_json::from_value(value)
        .map_err(|_| Error::Corrupt(CORRUPT_MANIFEST_MESSAGE.to_string()))?;

    if manifest.format_version > Library::CURRENT_FORMAT_VERSION {
        return Err(Error::Invalid(NEWER_FORMAT_VERSION_MESSAGE.to_string()));
    }

    if manifest.format_version < Library::CURRENT_FORMAT_VERSION {
        return Err(Error::Invalid(
            UNSUPPORTED_FORMAT_VERSION_MESSAGE.to_string(),
        ));
    }

    let name = if manifest.name.trim().is_empty() {
        root_folder_name(&full_root_path)
    } else {
        manifest.name
    };

    let library = Library::new(&full_root_path, name);

    Ok(library)
}

/// 打开资源库并初始化存储的结果。
///
/// `read_failure` 在重建损坏资源库、或上次未完成操作恢复失败时保存说明文本；正常打开为 `None`。
#[derive(Debug)]
pub struct OpenedLibrary {
    pub library: Library,
    pub store: Arc<SqliteLibraryStore>,
    /// 重建或恢复过程中产生的说明文本；正常打开为 `None`。
    pub read_failure: Option<String>,
}

/// [`open_checked`] 的结果。
#[derive(Debug)]
pub enum OpenOutcome {
    /// 资源库正常打开。
    Opened(OpenedLibrary),
    /// 数据**确认损坏**（清单解析失败、数据库文件不是 SQLite 或已损坏）。
    /// 此时没有改动任何数据；由调用方提示用户并在其显式确认后调用
    /// [`recreate_after_corruption`]。
    Corrupt {
        /// 面向用户的损坏原因。
        reason: String,
        /// 规范化后的资源库根目录。
        root_path: String,
    },
}

/// 打开资源库数据库并应用待执行的迁移，返回可跨线程共享的存储。
///
/// 上层只依赖抽象后端时，可以把返回的 [`Arc<SqliteLibraryStore>`] 直接强制转换为
/// `Arc<dyn crate::traits::LibraryBackend>`，在本地 SQLite 与后续远端实现之间切换：
///
/// ```ignore
/// let store = frameshelf_core::services::library::open_store(&library)?;
/// let backend: std::sync::Arc<dyn frameshelf_core::traits::LibraryBackend> = store.clone();
/// ```
pub fn open_store(library: &Library) -> Result<Arc<SqliteLibraryStore>> {
    let store = SqliteLibraryStore::open_library(library)?;
    store.initialize()?;
    Ok(Arc::new(store))
}

/// 打开资源库；只有**确认损坏**才返回 [`OpenOutcome::Corrupt`]，其余错误原样返回。
///
/// - 文件夹不是资源库（没有 `.frameshelf/library.json`）时返回 [`Error::NotFound`]；
/// - 清单读取失败（权限、共享冲突等）、数据库被占用（`SQLITE_BUSY` / `SQLITE_LOCKED`）、
///   IO 错误、格式版本不受支持等一律原样返回错误，**绝不丢弃数据**；
/// - 清单 JSON 解析失败、数据库文件不是 SQLite 或已损坏（`SQLITE_NOTADB` /
///   `SQLITE_CORRUPT`）时返回 [`OpenOutcome::Corrupt`]，数据目录保持原样。
pub fn open_checked(root_path: &str) -> Result<OpenOutcome> {
    if root_path.trim().is_empty() {
        return Err(Error::Invalid(EMPTY_ROOT_MESSAGE.to_string()));
    }

    let full_root_path = Library::new(root_path, String::new())
        .root_path()
        .to_string();

    let opened = open(&full_root_path).and_then(|library| {
        let store = open_store(&library)?;
        let mut recovery_errors =
            crate::services::import::recover_pending_imports(&library, &*store);
        if let Err(error) =
            crate::services::organizer::recover_pending_folder_renames(&library, &*store)
        {
            recovery_errors.push(format!("补齐文件夹重命名记录失败：{error}"));
        }
        recovery_errors.extend(crate::services::organizer::recover_pending_deletes(
            &library, &*store,
        ));
        Ok((library, store, recovery_errors))
    });

    match opened {
        Ok((library, store, recovery_errors)) => Ok(OpenOutcome::Opened(OpenedLibrary {
            library,
            store,
            read_failure: (!recovery_errors.is_empty()).then(|| {
                format!(
                    "恢复上次未完成操作时遇到问题：{}",
                    recovery_errors.join("；")
                )
            }),
        })),
        Err(error) if is_confirmed_corruption(&error) => Ok(OpenOutcome::Corrupt {
            reason: describe_corruption(&error),
            root_path: full_root_path,
        }),
        Err(error) => Err(error),
    }
}

/// 在用户显式确认后丢弃损坏的数据目录并按当前格式重建资源库。
///
/// 旧数据目录改名为 `.frameshelf.discarded-<时间戳>`（名称唯一，绝不覆盖或删除已有备份）；
/// 改名失败时原数据保持原样并返回错误。
pub fn recreate_after_corruption(root_path: &str) -> Result<OpenedLibrary> {
    if root_path.trim().is_empty() {
        return Err(Error::Invalid(EMPTY_ROOT_MESSAGE.to_string()));
    }

    let full_root_path = Library::new(root_path, String::new())
        .root_path()
        .to_string();

    let backup = discard_data_directory(&full_root_path)?;
    let library = create(&full_root_path, "")?;
    let store = open_store(&library)?;
    Ok(OpenedLibrary {
        library,
        store,
        read_failure: Some(match backup {
            Some(path) => format!(
                "已把损坏的旧数据改名为 {}，并按新版格式重新创建资源库。",
                path.display()
            ),
            None => "已按新版格式重新创建资源库。".to_string(),
        }),
    })
}

/// 是否为“确认损坏”：只有内容本身无法解析才允许走丢弃/重建流程。
fn is_confirmed_corruption(error: &Error) -> bool {
    match error {
        Error::Corrupt(_) => true,
        Error::Sqlite(error) => matches!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)
        ),
        _ => false,
    }
}

fn describe_corruption(error: &Error) -> String {
    match error {
        Error::Corrupt(message) => message.clone(),
        Error::Sqlite(error) => format!("资源库数据库已损坏：{error}"),
        other => other.to_string(),
    }
}

/// 把损坏的数据目录改名为带时间戳的唯一备份，返回备份路径。
///
/// 绝不覆盖或删除已有备份；改名失败时原数据保持原样（不退回到删除）。
fn discard_data_directory(root_path: &str) -> Result<Option<PathBuf>> {
    let root = Path::new(root_path);
    let Some(data_directory) = find_child_ignore_case(root, Library::DATA_DIRECTORY_NAME) else {
        return Ok(None);
    };

    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let mut discarded = root.join(format!(
        "{}.discarded-{timestamp}",
        Library::DATA_DIRECTORY_NAME
    ));
    let mut counter = 0u32;
    while discarded.exists() {
        counter += 1;
        discarded = root.join(format!(
            "{}.discarded-{timestamp}-{counter}",
            Library::DATA_DIRECTORY_NAME
        ));
    }

    fs::rename(&data_directory, &discarded).map_err(|error| {
        Error::Other(format!(
            "无法把损坏的数据目录改名为 {}：{error}。原数据未做任何改动。",
            discarded.display()
        ))
    })?;

    Ok(Some(discarded))
}

/// 解析创建时使用的名称：去首尾空白；空则回退为根文件夹名；再空则使用完整根路径。
fn resolve_create_name(full_root_path: &str, name: &str) -> String {
    let trimmed = name.trim();

    if !trimmed.is_empty() {
        return trimmed.to_string();
    }

    let folder_name = root_folder_name(full_root_path);

    if folder_name.is_empty() {
        full_root_path.to_string()
    } else {
        folder_name
    }
}

/// 根文件夹显示名称（根路径本身没有文件夹名时返回空字符串，与旧版 `Path.GetFileName` 一致）。
fn root_folder_name(full_root_path: &str) -> String {
    Path::new(full_root_path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 查找资源库清单路径；路径比较不区分大小写（Windows 文件系统本身不区分大小写，
/// 这里额外做逐级名称匹配，使大小写变体在其他平台上也能识别）。
fn resolve_manifest_path(root: &Path) -> Option<PathBuf> {
    let exact_manifest = root
        .join(Library::DATA_DIRECTORY_NAME)
        .join(Library::MANIFEST_FILE_NAME);

    if exact_manifest.is_file() {
        return Some(exact_manifest);
    }

    let data_directory = find_child_ignore_case(root, Library::DATA_DIRECTORY_NAME)?;

    if !data_directory.is_dir() {
        return None;
    }

    let manifest = find_child_ignore_case(&data_directory, Library::MANIFEST_FILE_NAME)?;

    manifest.is_file().then_some(manifest)
}

/// 在 `parent` 的直接子项中查找名称忽略 ASCII 大小写相等的条目。
fn find_child_ignore_case(parent: &Path, name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(parent).ok()?;

    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };

        if entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(name)
        {
            return Some(entry.path());
        }
    }

    None
}

/// 生成当前 UTC 时间文本，格式与旧版 `DateTimeOffset.UtcNow.ToString("O")` 一致：
/// `yyyy-MM-ddTHH:mm:ss.fffffff+00:00`。
pub fn format_utc_now() -> String {
    format_utc_time(SystemTime::now())
}

/// 把时刻格式化为 UTC 时间文本，格式与旧版 `"O"` 一致：
/// `yyyy-MM-ddTHH:mm:ss.fffffff+00:00`（7 位小数，`+00:00` 偏移）。
pub(crate) fn format_utc_time(time: SystemTime) -> String {
    let (total_seconds, nanos) = match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => (duration.as_secs() as i64, duration.subsec_nanos()),
        Err(error) => {
            let duration = error.duration();
            let mut seconds = duration.as_secs() as i64;
            let mut nanos = duration.subsec_nanos();

            if nanos > 0 {
                seconds = seconds.saturating_add(1);
                nanos = 1_000_000_000 - nanos;
            }

            (seconds.saturating_neg(), nanos)
        }
    };

    format_epoch_seconds(total_seconds, nanos)
}

fn format_epoch_seconds(total_seconds: i64, nanos: u32) -> String {
    let days_since_epoch = total_seconds.div_euclid(86_400);
    let seconds_of_day = total_seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days_since_epoch);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    let fraction = nanos / 100;

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{fraction:07}+00:00")
}

/// 把自 1970-01-01 起的天数转换为公历 `(year, month, day)`（Howard Hinnant 算法）。
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let shifted = days_since_epoch + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = (shifted - era * 146_097) as u64;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era as i64 + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_piece = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_piece + 2) / 5 + 1) as u32;
    let month = if month_piece < 10 {
        month_piece + 3
    } else {
        month_piece - 9
    } as u32;
    let year = if month <= 2 { year + 1 } else { year };

    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MediaQuery;
    use crate::traits::LibraryBackend;
    use std::time::Duration;
    use tempfile::TempDir;

    fn root_text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    fn create_test_library(workspace: &TempDir) -> Library {
        let root = workspace.path().join("Library");
        create(&root_text(&root), "测试资源库").unwrap()
    }

    fn write_manifest(library: &Library, value: serde_json::Value) {
        fs::write(
            library.manifest_path(),
            serde_json::to_string_pretty(&value).unwrap(),
        )
        .unwrap();
    }

    fn rewrite_manifest(library: &Library, format_version: i32, name: &str) {
        write_manifest(
            library,
            serde_json::json!({
                "formatVersion": format_version,
                "name": name,
                "createdAt": "2026-12-19T08:30:00.0000000+00:00",
            }),
        );
    }

    fn assert_utc_roundtrip_timestamp(value: &str) {
        let bytes = value.as_bytes();
        assert_eq!(bytes.len(), 33, "unexpected timestamp: {value}");

        for (index, byte) in bytes.iter().enumerate() {
            match index {
                4 | 7 => assert_eq!(*byte, b'-', "unexpected timestamp: {value}"),
                10 => assert_eq!(*byte, b'T', "unexpected timestamp: {value}"),
                13 | 16 => assert_eq!(*byte, b':', "unexpected timestamp: {value}"),
                19 => assert_eq!(*byte, b'.', "unexpected timestamp: {value}"),
                27 => assert_eq!(*byte, b'+', "unexpected timestamp: {value}"),
                30 => assert_eq!(*byte, b':', "unexpected timestamp: {value}"),
                _ => assert!(
                    byte.is_ascii_digit(),
                    "unexpected timestamp: {value} (index {index})"
                ),
            }
        }
    }

    fn assert_invalid_message<T: std::fmt::Debug>(result: Result<T>, expected: &str) {
        match result {
            Err(Error::Invalid(message)) => assert_eq!(message, expected),
            other => panic!("expected Invalid({expected}), got {other:?}"),
        }
    }

    fn assert_corrupt_message<T: std::fmt::Debug>(result: Result<T>, expected: &str) {
        match result {
            Err(Error::Corrupt(message)) => assert_eq!(message, expected),
            other => panic!("expected Corrupt({expected}), got {other:?}"),
        }
    }

    fn assert_not_found_message<T: std::fmt::Debug>(result: Result<T>, expected: &str) {
        match result {
            Err(Error::NotFound(message)) => assert_eq!(message, expected),
            other => panic!("expected NotFound({expected}), got {other:?}"),
        }
    }

    #[test]
    fn create_writes_manifest_and_data_directory() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("我的资源库");

        let library = create(&root_text(&root), "  旅行收藏  ").unwrap();

        assert_eq!(library.name(), "旅行收藏");
        assert!(is_library(&root_text(&root)));
        assert!(library.data_directory().is_dir());
        assert!(library.database_path().is_file());
        assert_eq!(
            Path::new(library.root_path()),
            root.as_path(),
            "root path should be normalized"
        );

        let raw = fs::read_to_string(library.manifest_path()).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let object = manifest.as_object().unwrap();
        assert_eq!(object.len(), 3);
        assert_eq!(
            manifest
                .get("formatVersion")
                .and_then(|value| value.as_i64()),
            Some(i64::from(Library::CURRENT_FORMAT_VERSION))
        );
        assert_eq!(
            manifest.get("name").and_then(|value| value.as_str()),
            Some("旅行收藏")
        );
        let created_at = manifest
            .get("createdAt")
            .and_then(|value| value.as_str())
            .unwrap();
        assert_utc_roundtrip_timestamp(created_at);

        let format_position = raw.find("\"formatVersion\"").unwrap();
        let name_position = raw.find("\"name\"").unwrap();
        let created_position = raw.find("\"createdAt\"").unwrap();
        assert!(format_position < name_position);
        assert!(name_position < created_position);
        assert!(raw.contains("\n  \"formatVersion\""));
    }

    #[test]
    fn create_uses_folder_name_when_name_is_blank() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("照片库");

        let library = create(&root_text(&root), "   ").unwrap();

        assert_eq!(library.name(), "照片库");
    }

    #[test]
    fn create_falls_back_to_full_root_path_when_folder_name_is_empty() {
        let root = std::path::MAIN_SEPARATOR_STR;

        assert_eq!(resolve_create_name(root, "   "), root);
        assert_eq!(resolve_create_name(root, " 名称 "), "名称");
    }

    #[test]
    fn create_rejects_folder_that_is_already_a_library() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("Library");

        create(&root_text(&root), "第一个名字").unwrap();

        assert_invalid_message(
            create(&root_text(&root), "第二个名字"),
            "该文件夹已经是资源库。",
        );
    }

    #[test]
    fn is_library_rejects_blank_and_missing_folders() {
        let workspace = tempfile::tempdir().unwrap();
        let missing = workspace.path().join("Missing");

        assert!(!is_library(""));
        assert!(!is_library("   "));
        assert!(!is_library(&root_text(&missing)));
    }

    #[test]
    fn is_library_matches_data_directory_and_manifest_case_insensitively() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("CaseLibrary");
        let data_directory = root.join(".FrAmEsHeLf");
        fs::create_dir_all(&data_directory).unwrap();
        fs::write(data_directory.join("LiBrArY.JsOn"), "{}").unwrap();

        assert!(is_library(&root_text(&root)));
        assert!(resolve_manifest_path(&root).is_some());
    }

    #[test]
    fn open_returns_manifest_name() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("Library");

        create(&root_text(&root), "原始名称").unwrap();

        let library = open(&root_text(&root)).unwrap();

        assert_eq!(library.name(), "原始名称");
        assert_eq!(Path::new(library.root_path()), root.as_path());
    }

    #[test]
    fn open_rejects_folder_without_manifest() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("Empty");
        fs::create_dir_all(&root).unwrap();

        assert_not_found_message(open(&root_text(&root)), "该文件夹不是资源库。");
        assert!(!is_library(&root_text(&root)));
    }

    #[test]
    fn open_rejects_missing_folder() {
        let workspace = tempfile::tempdir().unwrap();
        let missing = workspace.path().join("Missing");

        assert_not_found_message(open(&root_text(&missing)), "该文件夹不是资源库。");
    }

    #[test]
    fn open_rejects_blank_root() {
        assert_invalid_message(open("   "), "资源库根目录不能为空。");
        assert_invalid_message(create("   ", "名称"), "资源库根目录不能为空。");
    }

    #[test]
    fn open_rejects_corrupt_manifest() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);

        fs::write(library.manifest_path(), "{ this is not json").unwrap();

        assert_corrupt_message(open(library.root_path()), "资源库标识文件已损坏。");
    }

    #[test]
    fn open_rejects_null_or_non_object_manifest() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);

        for content in ["null", "[]", "\"text\"", "123"] {
            fs::write(library.manifest_path(), content).unwrap();
            assert_corrupt_message(open(library.root_path()), "资源库标识文件已损坏。");
        }
    }

    #[test]
    fn open_rejects_newer_format_version() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);

        rewrite_manifest(
            &library,
            Library::CURRENT_FORMAT_VERSION + 1,
            library.name(),
        );

        assert_invalid_message(
            open(library.root_path()),
            "该资源库由更新版本的 FrameShelf 创建，无法打开。",
        );
    }

    #[test]
    fn open_rejects_older_format_version() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);

        rewrite_manifest(
            &library,
            Library::CURRENT_FORMAT_VERSION - 1,
            library.name(),
        );

        assert_invalid_message(open(library.root_path()), "该资源库的格式版本不受支持。");
    }

    #[test]
    fn open_falls_back_to_folder_name_when_manifest_name_is_blank() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);

        rewrite_manifest(&library, Library::CURRENT_FORMAT_VERSION, "   ");
        assert_eq!(open(library.root_path()).unwrap().name(), "Library");

        write_manifest(
            &library,
            serde_json::json!({
                "formatVersion": Library::CURRENT_FORMAT_VERSION,
                "createdAt": "2026-12-19T08:30:00.0000000+00:00",
            }),
        );
        assert_eq!(open(library.root_path()).unwrap().name(), "Library");
    }

    #[test]
    fn open_preserves_non_blank_manifest_name_without_trimming() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);

        rewrite_manifest(&library, Library::CURRENT_FORMAT_VERSION, "  带空格名称  ");

        assert_eq!(open(library.root_path()).unwrap().name(), "  带空格名称  ");
    }

    #[test]
    fn open_store_initializes_database() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);

        let store = open_store(&library).unwrap();

        assert_eq!(store.library(), &library);
        assert!(library.database_path().is_file());
        assert!(
            store
                .query_media(&MediaQuery::default())
                .unwrap()
                .is_empty()
        );

        let backend: Arc<dyn LibraryBackend> = store;
        assert_eq!(backend.library(), &library);
        assert!(
            backend
                .query_media(&MediaQuery::default())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn service_wrapper_delegates_to_module_functions() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("ServiceLibrary");
        let service = LibraryService::new();

        assert!(!service.is_library(&root_text(&root)));

        let library = service.create(&root_text(&root), "服务库").unwrap();
        assert!(service.is_library(&root_text(&root)));
        assert_eq!(service.open(&root_text(&root)).unwrap(), library);

        let store = service.open_store(&library).unwrap();
        assert_eq!(store.library(), &library);
        assert!(service.open_store(&library).is_ok());
    }

    fn discarded_directories(root: &Path) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = fs::read_dir(root)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| {
                                name.to_ascii_lowercase()
                                    .starts_with(".frameshelf.discarded")
                            })
                    })
                    .collect()
            })
            .unwrap_or_default();
        found.sort();
        found
    }

    #[test]
    fn open_checked_reads_compatible_library_without_discarding() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("Library");
        create(&root_text(&root), "旧版库").unwrap();

        let OpenOutcome::Opened(opened) = open_checked(&root_text(&root)).unwrap() else {
            panic!("expected opened library");
        };

        assert_eq!(opened.library.name(), "旧版库");
        assert!(opened.read_failure.is_none());
        assert!(root.join(".frameshelf").is_dir());
        assert!(discarded_directories(&root).is_empty());
        assert!(
            opened
                .store
                .query_media(&MediaQuery::default())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn open_checked_reports_corrupt_manifest_without_touching_data() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("LegacyLibrary");
        let library = create(&root_text(&root), "旧库").unwrap();
        fs::write(library.manifest_path(), "{ not valid json").unwrap();

        let OpenOutcome::Corrupt { reason, root_path } = open_checked(&root_text(&root)).unwrap()
        else {
            panic!("expected corrupt outcome");
        };

        assert!(reason.contains("资源库标识文件已损坏"), "reason={reason}");
        assert_eq!(root_path, root_text(&root));
        // 未经用户确认，磁盘上的数据必须原样保留。
        assert_eq!(
            fs::read_to_string(library.manifest_path()).unwrap(),
            "{ not valid json"
        );
        assert!(discarded_directories(&root).is_empty());
    }

    #[test]
    fn recreate_after_corruption_keeps_a_unique_backup_and_builds_a_new_library() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("LegacyLibrary");
        let library = create(&root_text(&root), "旧库").unwrap();
        fs::write(library.manifest_path(), "{ not valid json").unwrap();

        let opened = recreate_after_corruption(&root_text(&root)).unwrap();

        let notice = opened.read_failure.clone().expect("应记录重建说明");
        assert!(notice.contains(".frameshelf.discarded-"), "notice={notice}");
        assert_eq!(opened.library.name(), "LegacyLibrary");
        assert!(root.join(".frameshelf").is_dir());

        let backups = discarded_directories(&root);
        assert_eq!(backups.len(), 1, "{backups:?}");
        assert_eq!(
            fs::read_to_string(backups[0].join("library.json")).unwrap(),
            "{ not valid json"
        );
        assert!(
            opened
                .store
                .query_media(&MediaQuery::default())
                .unwrap()
                .is_empty()
        );

        // 重建后的清单为当前新版格式，可正常再次打开。
        let OpenOutcome::Opened(reopened) = open_checked(&root_text(&root)).unwrap() else {
            panic!("expected opened library");
        };
        assert!(reopened.read_failure.is_none());
        assert_eq!(reopened.library.name(), "LegacyLibrary");

        // 再次损坏并重建时绝不覆盖或删除上一次的备份。
        // 关闭全部数据库句柄后才能改名数据目录（Windows 不允许改名含打开文件的目录）。
        let manifest_path = opened.library.manifest_path();
        drop(reopened);
        drop(opened);
        fs::write(&manifest_path, "{ broken again").unwrap();
        recreate_after_corruption(&root_text(&root)).unwrap();
        let backups = discarded_directories(&root);
        assert_eq!(backups.len(), 2, "{backups:?}");
        assert_eq!(
            fs::read_to_string(backups[0].join("library.json")).unwrap(),
            "{ not valid json"
        );
        assert_eq!(
            fs::read_to_string(backups[1].join("library.json")).unwrap(),
            "{ broken again"
        );
    }

    #[test]
    fn open_checked_reports_corrupt_database_without_touching_data() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("CorruptDbLibrary");
        let library = create(&root_text(&root), "坏库").unwrap();
        fs::write(library.database_path(), b"this is not a sqlite database").unwrap();

        let OpenOutcome::Corrupt { reason, .. } = open_checked(&root_text(&root)).unwrap() else {
            panic!("expected corrupt outcome");
        };
        assert!(reason.contains("数据库"), "reason={reason}");
        assert_eq!(
            fs::read(library.database_path()).unwrap(),
            b"this is not a sqlite database"
        );
        assert!(discarded_directories(&root).is_empty());
    }

    #[test]
    fn open_checked_keeps_transient_read_failures_as_errors() {
        use std::os::windows::fs::OpenOptionsExt;

        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("LockedLibrary");
        let library = create(&root_text(&root), "被占用的库").unwrap();

        // 独占打开清单，模拟另一个进程占用文件（备份工具、杀软、第二个实例）。
        let _lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(library.manifest_path())
            .unwrap();

        let error = open_checked(&root_text(&root)).unwrap_err();
        assert!(
            matches!(error, Error::Io(_)),
            "读取失败必须原样返回而不是判定为损坏：{error:?}"
        );
        assert!(library.manifest_path().is_file());
        assert!(discarded_directories(&root).is_empty());
    }

    #[test]
    fn open_checked_keeps_unsupported_schema_untouched() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("OldSchemaLibrary");
        let library = create(&root_text(&root), "旧结构库").unwrap();
        {
            let connection = rusqlite::Connection::open(library.database_path()).unwrap();
            connection
                .execute(
                    "UPDATE library_info SET value = '0' WHERE key = 'schema_version';",
                    [],
                )
                .unwrap();
        }

        // 格式版本不受支持不是“损坏”，不能丢弃数据。
        let error = open_checked(&root_text(&root)).unwrap_err();
        assert!(
            matches!(error, Error::Unsupported(_)),
            "unexpected error: {error:?}"
        );
        assert!(library.manifest_path().is_file());
        assert!(discarded_directories(&root).is_empty());
    }

    #[test]
    fn open_checked_keeps_newer_version_library_untouched() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        rewrite_manifest(
            &library,
            Library::CURRENT_FORMAT_VERSION + 1,
            library.name(),
        );

        let error = open_checked(library.root_path()).unwrap_err();

        assert_invalid_message(
            Err::<(), _>(error),
            "该资源库由更新版本的 FrameShelf 创建，无法打开。",
        );
        assert!(Path::new(library.root_path()).join(".frameshelf").is_dir());
        assert!(discarded_directories(Path::new(library.root_path())).is_empty());
    }

    #[test]
    fn open_checked_rejects_folder_that_is_not_a_library() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("Empty");
        fs::create_dir_all(&root).unwrap();

        assert_not_found_message(open_checked(&root_text(&root)), "该文件夹不是资源库。");
    }

    #[test]
    fn format_utc_time_matches_dotnet_roundtrip_format() {
        assert_eq!(
            format_utc_time(UNIX_EPOCH),
            "1970-01-01T00:00:00.0000000+00:00"
        );
        assert_eq!(
            format_utc_time(
                UNIX_EPOCH + Duration::from_secs(1_704_067_200) + Duration::from_nanos(123_456_789)
            ),
            "2024-01-01T00:00:00.1234567+00:00"
        );
        assert_eq!(
            format_utc_time(UNIX_EPOCH - Duration::from_millis(500)),
            "1969-12-31T23:59:59.5000000+00:00"
        );
    }

    #[test]
    fn format_utc_now_has_dotnet_roundtrip_shape() {
        let now = format_utc_now();
        assert_utc_roundtrip_timestamp(&now);
        assert!(now.ends_with("+00:00"));
    }

    #[test]
    fn civil_from_days_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(4), (1970, 1, 5));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(20_000), (2024, 10, 4));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
    }
}
