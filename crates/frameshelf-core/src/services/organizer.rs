//! 资源库的文件夹级组织（对应旧版 `Services/LibraryOrganizer.cs` 与 `ILibraryOrganizer.cs`）。
//!
//! 文件夹就是资源库文件夹内的普通目录；移动、重命名、删除文件时既会改动磁盘上的文件，
//! 也会更新数据库记录。所有函数都是同步阻塞 API：取消通过 [`CancelToken`]，进度通过回调报告，
//! 删除文件与文件夹通过 [`RecycleBin`] 抽象完成（Windows 上由平台 crate 送入回收站）。
//!
//! 错误映射（旧版异常 → [`Error`]）：
//! - `ArgumentException` 与操作前的 `InvalidOperationException`（非法名称、路径越界、目标已存在、
//!   重命名外部引用等）→ [`Error::Invalid`]；
//! - `DirectoryNotFoundException` / `FileNotFoundException` → [`Error::NotFound`]；
//! - 包装了 IO / 数据库失败的 `InvalidOperationException`（例如“无法创建文件夹”“记录更新失败”等）
//!   → [`Error::Other`]，消息保留旧版中文文案；
//! - `OperationCanceledException` → [`Error::Cancelled`]。
//!
//! 旧版 `DeleteMediaFilesAsync` 只返回可移除的记录 id，由 `MainViewModel` 再调用
//! `RemoveMediaAsync` 删除记录；本模块按新接口要求在得到可移除 id 后直接通过存储删除这些记录
//! （文件无法删除的项不在其中，因此其记录保留），返回值仍保持 [`MediaRemovalResult`] 结构。

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{
    BatchRenameResult, Library, MediaLocationKind, MediaOperationProgress, MediaQuery, MediaRecord,
    MediaRemovalResult, MoveResult,
};
use crate::rules::batch_rename::{self, Source};
use crate::services::{file_ops, path_guard};
use crate::traits::{LibraryBackend, RecycleBin};

const MAX_FOLDER_NAME_LENGTH: usize = 100;
const MAX_FILE_NAME_LENGTH: usize = 255;
/// 丢失文件检查每批检查的记录数，与旧版 `BrowseViewModel.MissingCheckChunkSize` 一致。
const MISSING_CHECK_CHUNK_SIZE: usize = 48;

/// 文件夹重命名的事前日志（位于数据目录）：磁盘改名与记录改写之间崩溃时据此补齐。
const PENDING_FOLDER_RENAME_FILE: &str = "pending-folder-rename.json";
/// 删除操作的事前日志前缀/后缀：回收站删除成功但记录移除前崩溃时据此补齐。
const PENDING_DELETE_PREFIX: &str = "pending-delete-";
const PENDING_DELETE_SUFFIX: &str = ".jsonl";
static DELETE_JOURNAL_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum PendingDeleteEntry {
    Folder { folder: String },
    Media { id: i64, stored_path: String },
}

/// 删除操作的事前日志：先落盘“将删除哪些路径”，回收站成功后再删记录并移除日志。
/// 崩溃/记录删除失败时日志保留，下次打开资源库据磁盘是否已消失补齐记录。
struct PendingDeleteJournal {
    path: PathBuf,
    file: Option<fs::File>,
    preserve: bool,
}

impl PendingDeleteJournal {
    fn create(library: &Library) -> Result<Self> {
        let directory = library.data_directory();
        fs::create_dir_all(&directory)?;
        for _ in 0..16 {
            let sequence = DELETE_JOURNAL_COUNTER.fetch_add(1, Ordering::Relaxed);
            let millis = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_millis())
                .unwrap_or(0);
            let path = directory.join(format!(
                "{PENDING_DELETE_PREFIX}{}-{millis}-{sequence}{PENDING_DELETE_SUFFIX}",
                std::process::id()
            ));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(file) => {
                    return Ok(Self {
                        path,
                        file: Some(file),
                        preserve: false,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(Error::Io(error)),
            }
        }
        Err(Error::Other("无法创建删除恢复日志".to_string()))
    }

    fn record(&mut self, entry: PendingDeleteEntry) -> Result<()> {
        let mut line = serde_json::to_string(&entry)
            .map_err(|error| Error::Other(format!("无法序列化删除恢复日志：{error}")))?;
        line.push('\n');
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| Error::Other("删除恢复日志文件不可用".to_string()))?;
        file.write_all(line.as_bytes())?;
        file.flush()?;
        file.sync_data()?;
        Ok(())
    }

    fn record_folder(&mut self, folder: &str) -> Result<()> {
        self.record(PendingDeleteEntry::Folder {
            folder: folder.to_string(),
        })
    }

    fn record_media(&mut self, id: i64, stored_path: &str) -> Result<()> {
        self.record(PendingDeleteEntry::Media {
            id,
            stored_path: stored_path.to_string(),
        })
    }
}

impl Drop for PendingDeleteJournal {
    fn drop(&mut self) {
        self.file.take();
        if !self.preserve
            && let Err(error) = fs::remove_file(&self.path)
            && error.kind() != io::ErrorKind::NotFound
        {
            eprintln!(
                "FrameShelf: failed to remove delete journal {}: {error}",
                self.path.display()
            );
        }
    }
}

/// 补齐上次删除操作在“文件已进回收站、记录尚未移除”之间中断留下的记录。
///
/// 只处理磁盘上已不存在对应路径的条目；仍在磁盘上的条目保留记录。返回遇到的错误说明。
pub fn recover_pending_deletes(library: &Library, store: &dyn LibraryBackend) -> Vec<String> {
    let directory = library.data_directory();
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            return vec![format!(
                "无法读取删除恢复日志目录 {}：{error}",
                directory.display()
            )];
        }
    };
    let mut journals: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .map(|name| {
                        let name = name.to_string_lossy();
                        name.starts_with(PENDING_DELETE_PREFIX)
                            && name.ends_with(PENDING_DELETE_SUFFIX)
                    })
                    .unwrap_or(false)
        })
        .collect();
    journals.sort();
    let mut errors = Vec::new();
    for journal in journals {
        let had_errors = recover_pending_delete_journal(library, store, &journal, &mut errors);
        if !had_errors && let Err(error) = fs::remove_file(&journal) {
            errors.push(format!(
                "无法删除已处理的删除恢复日志 {}：{error}",
                journal.display()
            ));
        }
    }
    errors
}

fn recover_pending_delete_journal(
    library: &Library,
    store: &dyn LibraryBackend,
    journal: &Path,
    errors: &mut Vec<String>,
) -> bool {
    let text = match fs::read_to_string(journal) {
        Ok(text) => text,
        Err(error) => {
            errors.push(format!(
                "无法读取删除恢复日志 {}：{error}",
                journal.display()
            ));
            return true;
        }
    };
    let mut had_errors = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let entry: PendingDeleteEntry = match serde_json::from_str(line) {
            Ok(entry) => entry,
            Err(error) => {
                errors.push(format!("删除恢复日志包含无法解析的记录：{error}"));
                had_errors = true;
                continue;
            }
        };
        let result: Result<()> = (|| match &entry {
            PendingDeleteEntry::Folder { folder } => {
                if !path_guard::is_safe_stored_path(folder) {
                    Err(Error::Other(format!(
                        "删除恢复日志包含不安全文件夹：{folder}"
                    )))
                } else {
                    let path = Path::new(library.root_path()).join(folder);
                    if path.exists() {
                        Ok(())
                    } else {
                        let removed = store.remove_media_in_folder(folder)?;
                        delete_thumbnails(library, &removed);
                        Ok(())
                    }
                }
            }
            PendingDeleteEntry::Media { id, stored_path } => {
                match path_guard::resolve_library_record_path(library, stored_path) {
                    Some(path) if path.exists() => Ok(()),
                    Some(_) => {
                        store.remove_media(&[*id])?;
                        delete_thumbnails(library, &[*id]);
                        Ok(())
                    }
                    None => Err(Error::Other(format!(
                        "删除恢复日志包含不安全路径：{stored_path}"
                    ))),
                }
            }
        })();
        if let Err(error) = result {
            errors.push(format!("补齐删除记录失败：{error}"));
            had_errors = true;
        }
    }
    had_errors
}

const RESERVED_FILE_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CLOCK$", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
    "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

static RENAME_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 以资源库相对路径的形式列出资源库文件夹内的每个文件夹，包括不含媒体的文件夹。
///
/// 数据目录（任意层级中名为 `.frameshelf` 的目录，忽略大小写）永远不会被包含在内。
/// 目录联接与符号链接会被列出但不会进入其中；不可读取的目录会被跳过。结果按不区分大小写排序。
pub fn get_folders(library: &Library) -> Result<Vec<String>> {
    let mut folders = Vec::new();
    let mut pending = vec![PathBuf::from(library.root_path())];

    while let Some(current) = pending.pop() {
        let entries = match fs::read_dir(&current) {
            Ok(entries) => entries,
            Err(_) => continue,
        };

        for entry in entries {
            let Ok(entry) = entry else {
                continue;
            };

            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };

            let is_directory = file_type.is_dir() || (file_type.is_symlink() && path.is_dir());

            if !is_directory {
                continue;
            }

            let name = entry.file_name().to_string_lossy().into_owned();

            if name.eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME) {
                continue;
            }

            let Some(relative) = library.try_get_relative_path(&path_text(&path)) else {
                continue;
            };

            if relative == "." {
                continue;
            }

            let reparse = path_guard::is_reparse_point(&path);
            // 指向资源库外部的目录联接/符号链接不列出，避免 UI 显示不可操作的越界文件夹。
            if reparse && !path_guard::is_within_library(library, &path) {
                continue;
            }

            folders.push(relative);

            // 目录联接和符号链接可能指回目录树自身；它们会被列出，但不会进入其中。
            if !reparse {
                pending.push(path);
            }
        }
    }

    folders.sort_by(|left, right| {
        left.to_lowercase()
            .cmp(&right.to_lowercase())
            .then_with(|| left.cmp(right))
    });

    Ok(folders)
}

/// 在 `parent` 下创建文件夹（为 `None` 或空表示资源库根目录），并返回其资源库相对路径。
///
/// 名称会去掉首尾空白并按旧版规则校验；目标必须在资源库内（不能位于数据目录中），
/// 已存在同名文件或文件夹时拒绝。无法创建时返回包含旧版中文提示的 [`Error::Other`]。
pub fn create_folder(
    library: &Library,
    parent: Option<&str>,
    name: &str,
    cancel: &CancelToken,
) -> Result<String> {
    cancel.check()?;

    let trimmed_name = name.trim();
    validate_folder_name(trimmed_name)?;

    let parent = parent.unwrap_or_default().trim();
    let full_path = normalize_path(
        &Path::new(library.root_path())
            .join(parent)
            .join(trimmed_name),
    );

    if !path_guard::is_within_library(library, &full_path) {
        return Err(Error::Invalid("目标文件夹不在资源库内。".to_string()));
    }

    if full_path.exists() {
        return Err(Error::Invalid(format!("文件夹“{trimmed_name}”已存在。")));
    }

    fs::create_dir_all(&full_path)
        .map_err(|error| Error::Other(format!("无法创建文件夹“{trimmed_name}”：{error}")))?;

    Ok(library
        .try_get_relative_path(&path_text(&full_path))
        .unwrap_or_default())
}

/// 重命名磁盘上的资源库文件夹，并改写其中（含子文件夹）媒体的存储路径。
///
/// `new_name` 是不含任何父级路径的新文件夹名；返回新的资源库相对文件夹路径。
/// 资源库根目录和数据目录不能重命名；目标已存在时拒绝；仅改变大小写时允许。
/// 若记录更新失败（或取消），会把目录改回原名再返回错误。
pub fn rename_folder(
    library: &Library,
    store: &dyn LibraryBackend,
    folder: &str,
    new_name: &str,
    cancel: &CancelToken,
) -> Result<String> {
    cancel.check()?;

    let current = folder.trim();

    if current.is_empty() {
        return Err(Error::Invalid("请选择要重命名的文件夹。".to_string()));
    }

    let source_path = normalize_path(&Path::new(library.root_path()).join(current));
    let source_text = path_text(&source_path);

    if !path_guard::is_within_library(library, &source_path) {
        return Err(Error::Invalid("目标文件夹不在资源库内。".to_string()));
    }

    let Some(relative) = library.try_get_relative_path(&source_text) else {
        return Err(Error::Invalid("目标文件夹不在资源库内。".to_string()));
    };

    if relative == "." {
        return Err(Error::Invalid("目标文件夹不在资源库内。".to_string()));
    }

    let name = new_name.trim();
    validate_folder_name(name)?;

    if !source_path.is_dir() {
        return Err(Error::NotFound(format!("文件夹“{relative}”不存在。")));
    }

    let parent_path = source_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(library.root_path()));
    let target_path = normalize_path(&parent_path.join(name));
    let target_text = path_text(&target_path);

    if !path_guard::is_within_library(library, &target_path) {
        return Err(Error::Invalid("目标文件夹不在资源库内。".to_string()));
    }

    // 在 Windows 上，仅改变大小写的重命名会把目标报告为已存在，因为两个路径指向同一个
    // 文件夹；这种情况仍然必须放行。
    let case_only_change = eq_ignore_case(&source_text, &target_text);

    if !case_only_change && target_path.exists() {
        return Err(Error::Invalid(format!("文件夹“{name}”已存在。")));
    }

    if source_text == target_text {
        return Ok(relative);
    }

    // 相对路径是词法计算，可以在改动磁盘之前得到。
    let Some(renamed) = library.try_get_relative_path(&target_text) else {
        return Err(Error::Other("无法计算重命名后的文件夹路径。".to_string()));
    };

    // 事前日志先落盘：磁盘改名与记录改写之间崩溃（或记录改写失败且无法恢复原名）时，
    // 下次打开资源库会据此把记录补齐，整棵子树不会变成“丢失”项。
    let mut pending = PendingFolderRename {
        old_folder: relative.clone(),
        new_folder: renamed.clone(),
        phase: FolderRenamePhase::Prepared,
        temporary_folder: None,
    };
    if let Err(error) = write_pending_rename(library, &pending) {
        return Err(Error::Other(format!(
            "无法重命名文件夹“{relative}”：无法写入重命名日志（{error}）"
        )));
    }

    match move_directory(&source_path, &target_path) {
        Ok(()) => {
            pending.phase = FolderRenamePhase::Renamed;
            if let Err(error) = write_pending_rename(library, &pending) {
                eprintln!("FrameShelf: failed to mark folder rename journal as renamed: {error}");
            }
        }
        Err(DirectoryMoveError::Io(error)) => {
            clear_pending_rename(library);
            return Err(Error::Other(format!(
                "无法重命名文件夹“{relative}”：{error}"
            )));
        }
        Err(DirectoryMoveError::StuckAt(temporary_path, message)) => {
            pending.temporary_folder = library.try_get_relative_path(&path_text(&temporary_path));
            if let Err(error) = write_pending_rename(library, &pending) {
                eprintln!("FrameShelf: failed to save stuck folder rename journal: {error}");
            }
            return Err(Error::Other(message));
        }
    }

    let update_result: Result<usize> = (|| {
        cancel.check()?;
        store.rename_folder(&relative, &renamed)
    })();

    match update_result {
        Ok(_) => {
            clear_pending_rename(library);
            Ok(renamed)
        }
        Err(Error::Cancelled) => {
            // 未能更新的记录不能指向已不存在的文件夹。
            let restored = try_move_directory_back(&target_path, &source_path);
            settle_pending_rename(library, &mut pending, restored);
            Err(Error::Cancelled)
        }
        Err(error) => {
            // 未能更新的记录不能指向已不存在的文件夹。
            let restored = try_move_directory_back(&target_path, &source_path);
            settle_pending_rename(library, &mut pending, restored);
            let reason = error_text(&error);
            Err(Error::Other(if restored {
                format!("文件夹“{name}”的记录更新失败，已恢复原名：{reason}")
            } else {
                format!(
                    "文件夹已改名为“{name}”，但记录更新失败，且无法恢复原名：{reason}。下次打开资源库时会自动补齐记录。"
                )
            }))
        }
    }
}

/// 补齐上次未完成的文件夹重命名：磁盘上已改名、记录却仍指向旧名时改写记录。
///
/// 打开资源库时调用；返回是否改写了记录。无法判定磁盘状态时只清除日志、不改动记录；
/// 写入记录失败时保留日志并返回错误，下次打开再试。
pub fn recover_pending_folder_renames(
    library: &Library,
    store: &dyn LibraryBackend,
) -> Result<bool> {
    let Some(pending) = read_pending_rename(library)? else {
        return Ok(false);
    };

    // 日志里的路径必须是安全的库内相对路径，绝不让被篡改的日志把记录改到别处。
    if !path_guard::is_safe_stored_path(&pending.old_folder)
        || !path_guard::is_safe_stored_path(&pending.new_folder)
        || pending.old_folder == pending.new_folder
    {
        clear_pending_rename(library);
        return Ok(false);
    }

    let old_path = Path::new(library.root_path()).join(&pending.old_folder);
    let new_path = Path::new(library.root_path()).join(&pending.new_folder);
    let old_exists = directory_exists_with_exact_name(&old_path);
    let new_exists = directory_exists_with_exact_name(&new_path);

    // “新名存在且旧名不存在”说明磁盘改名已完成；旧名又被别处创建时，只有日志已明确
    // 进入“已改名”阶段才认定改名完成（否则视为尚未改名）。
    let mut renamed_on_disk =
        new_exists && (!old_exists || pending.phase == FolderRenamePhase::Renamed);

    if !renamed_on_disk && let Some(temporary_folder) = pending.temporary_folder.as_deref() {
        if !path_guard::is_safe_stored_path(temporary_folder)
            || !is_case_rename_temporary(temporary_folder, &pending.new_folder)
        {
            clear_pending_rename(library);
            return Ok(false);
        }
        let temporary_path = Path::new(library.root_path()).join(temporary_folder);
        if !old_exists && directory_exists_with_exact_name(&temporary_path) {
            fs::rename(&temporary_path, &new_path)?;
            renamed_on_disk = directory_exists_with_exact_name(&new_path);
        }
    }

    if !renamed_on_disk {
        clear_pending_rename(library);
        return Ok(false);
    }

    // 幂等：记录已经改写过时匹配不到任何行。
    store.rename_folder(&pending.old_folder, &pending.new_folder)?;
    clear_pending_rename(library);
    Ok(true)
}

/// 文件夹重命名日志所处的阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum FolderRenamePhase {
    /// 日志已落盘，磁盘上的重命名可能尚未发生。
    Prepared,
    /// 磁盘上的重命名已完成，数据库记录尚未改写。
    Renamed,
}

/// 一次进行中的文件夹重命名（资源库相对路径）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingFolderRename {
    old_folder: String,
    new_folder: String,
    phase: FolderRenamePhase,
    /// 仅大小写重命名第二次改名与回滚都失败时目录停留的临时相对路径。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    temporary_folder: Option<String>,
}

fn is_case_rename_temporary(temporary_folder: &str, new_folder: &str) -> bool {
    let temporary = Path::new(temporary_folder);
    let new = Path::new(new_folder);
    if temporary.parent() != new.parent() {
        return false;
    }
    let (Some(temporary_name), Some(new_name)) = (
        temporary.file_name().and_then(|name| name.to_str()),
        new.file_name().and_then(|name| name.to_str()),
    ) else {
        return false;
    };
    temporary_name.starts_with(&format!("{new_name}.frameshelf-rename-"))
}

fn pending_rename_path(library: &Library) -> PathBuf {
    library.data_directory().join(PENDING_FOLDER_RENAME_FILE)
}

/// 原子写入日志并落盘；写入失败时调用方必须放弃本次重命名。
fn write_pending_rename(library: &Library, pending: &PendingFolderRename) -> Result<()> {
    let path = pending_rename_path(library);
    let temp_path = path.with_file_name(format!(
        ".{PENDING_FOLDER_RENAME_FILE}.{}.tmp",
        std::process::id()
    ));

    let result = (|| -> Result<()> {
        let json = serde_json::to_vec(pending)?;
        let mut file = fs::File::create(&temp_path)?;
        file.write_all(&json)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, &path)?;
        Ok(())
    })();

    if result.is_err()
        && let Err(error) = fs::remove_file(&temp_path)
        && error.kind() != io::ErrorKind::NotFound
    {
        eprintln!(
            "FrameShelf: failed to remove temp folder rename journal {}: {error}",
            temp_path.display()
        );
    }

    result
}

fn read_pending_rename(library: &Library) -> Result<Option<PendingFolderRename>> {
    let path = pending_rename_path(library);
    let json = match fs::read_to_string(&path) {
        Ok(json) => json,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Error::Io(error)),
    };
    serde_json::from_str(&json)
        .map(Some)
        .map_err(|error| Error::Corrupt(format!("文件夹重命名日志已损坏：{error}")))
}

fn clear_pending_rename(library: &Library) {
    let path = pending_rename_path(library);
    if let Err(error) = fs::remove_file(&path)
        && error.kind() != io::ErrorKind::NotFound
    {
        eprintln!(
            "FrameShelf: failed to remove folder rename journal {}: {error}",
            path.display()
        );
    }
}

/// 磁盘改名之后、记录改写之前收尾日志：文件夹已恢复原名时清除日志；无法恢复时把日志
/// 标记为“已改名”，让下次打开资源库时补齐记录。标记失败也不要紧：恢复例程会检查磁盘状态。
fn settle_pending_rename(library: &Library, pending: &mut PendingFolderRename, restored: bool) {
    if restored {
        clear_pending_rename(library);
        return;
    }

    pending.phase = FolderRenamePhase::Renamed;
    if let Err(error) = write_pending_rename(library, pending) {
        eprintln!("FrameShelf: failed to mark folder rename journal: {error}");
    }
}

/// 目录是否以完全相同的名称存在（区分大小写）。仅改变大小写的重命名在 Windows 上
/// 无法用 `Path::exists` 区分“改名前”还是“改名后”。
fn directory_exists_with_exact_name(path: &Path) -> bool {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return false;
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return false;
    };

    entries
        .flatten()
        .any(|entry| entry.file_name() == name && entry.path().is_dir())
}

/// 将资源库文件移动到 `target` 文件夹（为 `None` 或空表示资源库根目录）并更新其记录。
///
/// 外部引用文件保持原样并计为已跳过；已位于目标文件夹的文件也计为已跳过；目标已有同名项时
/// 自动选择空闲名称（`名称 (1)` 等）。磁盘上缺失的文件与移动/写库失败的文件计为失败并记录
/// 错误信息，文件会被移回原处。进度回调接收已处理的文件数，包括跳过和失败的文件。
pub fn move_media(
    library: &Library,
    store: &dyn LibraryBackend,
    records: &[MediaRecord],
    target: Option<&str>,
    progress: Option<&dyn Fn(MediaOperationProgress)>,
    cancel: &CancelToken,
) -> Result<MoveResult> {
    let target = target.unwrap_or_default().trim();
    let target_directory = normalize_path(&Path::new(library.root_path()).join(target));

    if !path_guard::is_within_library(library, &target_directory) {
        return Err(Error::Invalid("目标文件夹不在资源库内。".to_string()));
    }

    if !target_directory.is_dir() {
        return Err(Error::NotFound("目标文件夹不存在。".to_string()));
    }

    let total = records.len();
    let mut moved = 0_usize;
    let mut skipped = 0_usize;
    let mut failed = 0_usize;
    let mut completed = 0_usize;
    let mut errors = Vec::new();

    report_progress(progress, total, 0);

    for record in records {
        cancel.check()?;

        let outcome = move_one_media(library, store, record, &target_directory, cancel);

        match outcome {
            Ok(MediaMoveOutcome::Moved) => moved += 1,
            Ok(MediaMoveOutcome::Skipped) => skipped += 1,
            Ok(MediaMoveOutcome::Failed(message)) => {
                failed += 1;
                errors.push(message);
            }
            Err(error) => {
                // 被取消或异常中止时，当前项已经进入了处理，仍计为已处理。
                report_progress(progress, total, completed + 1);
                return Err(error);
            }
        }

        // 被跳过或失败的文件也计为已处理：这个数字只表示列表中已有多少项完成本次操作，
        // 并不表示其中有多少项成功。
        completed += 1;
        report_progress(progress, total, completed);
    }

    Ok(MoveResult {
        moved_count: moved as i32,
        skipped_count: skipped as i32,
        failed_count: failed as i32,
        errors,
    })
}

/// 重命名磁盘上的资源库文件并更新其记录。
///
/// `new_name` 是不含扩展名的文件名，扩展名保持不变；返回新的资源库相对路径。
/// 外部引用文件位于资源库之外，会被拒绝；磁盘上缺失的文件返回 [`Error::NotFound`]；
/// 目标已存在时拒绝；仅改变大小写时允许。若写库失败，文件会被改回原名再返回错误。
pub fn rename_media(
    library: &Library,
    store: &dyn LibraryBackend,
    record: &MediaRecord,
    new_name: &str,
    cancel: &CancelToken,
) -> Result<String> {
    cancel.check()?;

    if record.location_kind != MediaLocationKind::Library {
        return Err(Error::Invalid(
            "外部引用的文件保留在原位置，不能重命名。".to_string(),
        ));
    }

    let base_name = new_name.trim();
    let extension = windows_extension(&record.file_name);
    validate_file_name(base_name, extension)?;

    let new_file_name = format!("{base_name}{extension}");
    let Some(source_path) = path_guard::resolve_library_record_path(library, &record.stored_path)
    else {
        return Err(Error::Invalid("源文件不在资源库内。".to_string()));
    };
    let source_text = path_text(&source_path);

    if !source_path.is_file() {
        return Err(Error::NotFound(format!(
            "文件“{}”不存在。",
            record.file_name
        )));
    }

    if new_file_name == record.file_name {
        return Ok(record.stored_path.clone());
    }

    let directory = source_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(library.root_path()));
    let target_path = normalize_path(&directory.join(&new_file_name));
    let target_text = path_text(&target_path);

    if !path_guard::is_within_library(library, &target_path) {
        return Err(Error::Invalid("目标文件不在资源库内。".to_string()));
    }

    // 在 Windows 上，仅改变大小写的重命名会把目标报告为已存在，因为两个路径指向同一个
    // 文件；这种情况仍然必须放行。
    let case_only_change = eq_ignore_case(&source_text, &target_text);

    if !case_only_change && target_path.is_dir() {
        return Err(Error::Invalid(format!("文件夹“{new_file_name}”已存在。")));
    }

    if !case_only_change && target_path.is_file() {
        return Err(Error::Invalid(format!("文件“{new_file_name}”已存在。")));
    }

    rename_file_core(
        library,
        store,
        record,
        &source_path,
        &target_path,
        &source_path,
        cancel,
    )
}

/// 用一个输入的名称重命名多个资源库文件，规则与 Windows 资源管理器的多选重命名一致。
///
/// 每个文件按给定顺序编号为「name (1)」「name (2)」…，各自保留原有扩展名；若名称本身已以
/// 括号数字结尾，则从该数字继续编号；文件夹中仍被占用的名称会被跳过。外部引用计为已跳过，
/// 磁盘上缺失的文件记为失败且不占用编号。动任何文件之前会先校验整批目标名称，非法或过长时
/// 拒绝整批操作；单个文件失败会改回原名并继续处理其余文件。进度回调接收已处理的记录数，
/// 包括跳过和失败的记录。
pub fn rename_media_batch(
    library: &Library,
    store: &dyn LibraryBackend,
    records: &[MediaRecord],
    new_name: &str,
    progress: Option<&dyn Fn(MediaOperationProgress)>,
    cancel: &CancelToken,
) -> Result<BatchRenameResult> {
    // 旧版经 Task.Run(..., cancellationToken) 启动整批处理；令牌已取消时不进入处理。
    cancel.check()?;

    let total = records.len();
    let mut skipped = 0_usize;
    let mut failed = 0_usize;
    let mut renamed = 0_usize;
    let mut completed = 0_usize;
    let mut errors = Vec::new();
    let mut entries: Vec<BatchRenameEntry<'_>> = Vec::with_capacity(records.len());

    report_progress(progress, total, 0);

    // 先挑出可以重命名的记录。外部引用的文件不归我们改动，
    // 已经消失的文件也无法被赋予新名字，因此这两类都不纳入本次计划。
    for record in records {
        cancel.check()?;

        if record.location_kind != MediaLocationKind::Library {
            skipped += 1;
            completed += 1;
            report_progress(progress, total, completed);
            continue;
        }

        let Some(source_path) =
            path_guard::resolve_library_record_path(library, &record.stored_path)
        else {
            failed += 1;
            errors.push(format!("{}：源文件不在资源库内。", record.file_name));
            completed += 1;
            report_progress(progress, total, completed);
            continue;
        };

        if !source_path.is_file() {
            failed += 1;
            errors.push(format!("{}：文件不存在。", record.file_name));
            completed += 1;
            report_progress(progress, total, completed);
            continue;
        }

        let folder = source_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(library.root_path()));

        entries.push(BatchRenameEntry {
            record,
            source_path,
            folder,
        });
    }

    if entries.is_empty() {
        return Ok(BatchRenameResult {
            renamed_count: 0,
            skipped_count: skipped,
            failed_count: failed,
            errors,
        });
    }

    let base_name = new_name.trim();

    // 用户输入的名称按扩展名各校验一次；追加的编号只会多出几个字符，
    // 而且下面在真正改动任何文件之前，还会把计划中的每个名称再校验一遍。
    for entry in &entries {
        validate_file_name(base_name, windows_extension(&entry.record.file_name))?;
    }

    let mut folder_entries: HashMap<String, Vec<String>> = HashMap::new();

    for entry in &entries {
        let key = path_text(&entry.folder);

        if let std::collections::hash_map::Entry::Vacant(slot) = folder_entries.entry(key) {
            let names = list_entry_names(&entry.folder)?;
            slot.insert(names);
        }
    }

    let sources: Vec<Source> = entries
        .iter()
        .map(|entry| Source::new(path_text(&entry.folder), entry.record.file_name.clone()))
        .collect();

    let targets = batch_rename::build_targets(&sources, base_name, &folder_entries)
        .map_err(|error| Error::Other(error.to_string()))?;

    // 在改动任何文件之前，会先把计划中的每个名称校验一遍，这样某个名称对它的扩展名来说
    // 过长时，会直接拒绝整批处理，而不是执行到一半才失败。
    let mut target_paths = Vec::with_capacity(entries.len());

    for (entry, target) in entries.iter().zip(&targets) {
        validate_file_name(
            windows_stem(&target.file_name),
            windows_extension(&target.file_name),
        )?;

        let target_path = normalize_path(&entry.folder.join(&target.file_name));

        if !path_guard::is_within_library(library, &target_path) {
            return Err(Error::Invalid("目标文件不在资源库内。".to_string()));
        }

        target_paths.push(target_path);
    }

    for (entry, target_path) in entries.iter().zip(&target_paths) {
        cancel.check()?;

        // 该计划绝不会占用批次中后续文件仍持有的名称，
        // 已经使用目标名称的文件则保持不动；因此按这个顺序重命名
        // 既不会覆盖文件，也不会让两条记录共用同一路径。
        if path_text(&entry.source_path) == path_text(target_path) {
            renamed += 1;
            completed += 1;
            report_progress(progress, total, completed);
            continue;
        }

        match rename_file_core(
            library,
            store,
            entry.record,
            &entry.source_path,
            target_path,
            &entry.source_path,
            cancel,
        ) {
            Ok(_) => renamed += 1,
            Err(Error::Cancelled) => {
                report_progress(progress, total, completed + 1);
                return Err(Error::Cancelled);
            }
            Err(error) => {
                failed += 1;
                errors.push(error_text(&error));
            }
        }

        completed += 1;
        report_progress(progress, total, completed);
    }

    Ok(BatchRenameResult {
        renamed_count: renamed,
        skipped_count: skipped,
        failed_count: failed,
        errors,
    })
}

/// 路径是否已从磁盘消失（仅 NotFound 视为消失，权限等错误保守视为仍存在）。
fn path_is_gone(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

/// 删除资源库文件夹及其内部的所有内容（文件和子文件夹），并移除其中媒体的记录。
///
/// 外部引用文件永远不会被触碰。已从磁盘上消失的文件夹也会从资源库中移除（不再触碰磁盘）。
/// 文件夹先经 [`RecycleBin`] 送入回收站，成功后才移除记录并尽力删除对应缩略图；
/// 删除失败时记录保持不变。返回被移除的记录数。
pub fn delete_folder(
    library: &Library,
    store: &dyn LibraryBackend,
    recycle_bin: &dyn RecycleBin,
    folder: &str,
    cancel: &CancelToken,
) -> Result<usize> {
    let target = folder.trim();

    if target.is_empty() {
        return Err(Error::Invalid("请选择要删除的文件夹。".to_string()));
    }

    let full_path = normalize_path(&Path::new(library.root_path()).join(target));
    let full_text = path_text(&full_path);

    if !path_guard::is_within_library(library, &full_path) {
        return Err(Error::Invalid("目标文件夹不在资源库内。".to_string()));
    }

    let Some(relative) = library.try_get_relative_path(&full_text) else {
        return Err(Error::Invalid("目标文件夹不在资源库内。".to_string()));
    };

    if relative == "." {
        return Err(Error::Invalid("目标文件夹不在资源库内。".to_string()));
    }

    // 在应用之外被移动或删除的文件夹在磁盘上已经不存在，只剩记录，
    // 因此从资源库中移除该文件夹时不再触碰磁盘。
    let mut journal = PendingDeleteJournal::create(library)?;
    if full_path.is_dir() {
        cancel.check()?;

        journal.record_folder(&relative)?;
        if let Err(error) = recycle_bin.send_to_recycle_bin(&full_path, cancel)
            && !path_is_gone(&full_path)
        {
            journal.preserve = true;
            if matches!(error, Error::Cancelled) {
                return Err(Error::Cancelled);
            }

            let name = full_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();

            return Err(Error::Other(format!(
                "无法删除文件夹“{name}”：{}。请确认其中的文件没有被其他程序占用。",
                error_text(&error)
            )));
        }
    }

    // 先删除文件夹：之后若记录无法移除，它们会以「丢失」条目的
    // 形式继续显示；而如果先移除记录，磁盘上会留下
    // 已不属于资源库的文件。回收已完成时不能再因取消而丢弃记录。
    let removed_ids = match store.remove_media_in_folder(&relative) {
        Ok(ids) => ids,
        Err(error) => {
            journal.preserve = true;
            return Err(error);
        }
    };
    delete_thumbnails(library, &removed_ids);

    Ok(removed_ids.len())
}

/// 将给定记录对应的资源库文件送入回收站，并移除可移除的记录。
///
/// 外部引用文件永远不会被触碰，但与已从磁盘上消失的资源库文件一样视为可移除；
/// 文件存在但无法删除时记为失败并保留其记录（格式为「文件名：原因」）。
/// 记录路径畸形或经目录联接/符号链接逃逸出资源库时记为失败，绝不在库外操作文件。
/// 进度回调接收目前已处理的记录数，包括失败的记录。
///
/// 按新接口要求，本函数在检查结束之后调用 `store.remove_media` 删除可移除 id 的记录；
/// 旧版由 `MainViewModel` 在调用后再删除记录，结果结构保持不变。
/// 取消或异常中止时，已经删除的文件对应的记录同样会先落库（不会出现“文件已删、记录仍在”）。
pub fn delete_media_files(
    library: &Library,
    store: &dyn LibraryBackend,
    recycle_bin: &dyn RecycleBin,
    records: &[MediaRecord],
    progress: Option<&dyn Fn(MediaOperationProgress)>,
    cancel: &CancelToken,
) -> Result<MediaRemovalResult> {
    // 旧版经 Task.Run(..., cancellationToken) 启动；令牌已取消时不进入处理。
    cancel.check()?;

    let total = records.len();
    let mut removable_ids = Vec::with_capacity(records.len());
    let mut failures = Vec::new();
    let mut completed = 0_usize;

    report_progress(progress, total, 0);

    let mut journal = PendingDeleteJournal::create(library)?;
    let outcome = (|| -> Result<()> {
        for record in records {
            cancel.check()?;

            let mut failed = false;

            if record.location_kind == MediaLocationKind::Library {
                match path_guard::resolve_library_record_path(library, &record.stored_path) {
                    // 已不在磁盘上的资源库文件是在应用之外被移动或删除的；
                    // 它只剩记录，因此可以和已删除的文件一样被移除。
                    Some(path) if path.is_file() => {
                        journal.record_media(record.id, &record.stored_path)?;
                        match recycle_bin.send_to_recycle_bin(&path, cancel) {
                            Ok(_) => {}
                            // 文件在存在性检查与删除之间消失。
                            Err(Error::NotFound(_)) => {}
                            Err(Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => {}
                            Err(Error::Cancelled) if path_is_gone(&path) => {}
                            Err(Error::Cancelled) => {
                                journal.preserve = true;
                                report_progress(progress, total, completed + 1);
                                return Err(Error::Cancelled);
                            }
                            Err(error) if path_is_gone(&path) => {
                                let _ = error;
                            }
                            Err(error) => {
                                journal.preserve = true;
                                failures.push(format!(
                                    "{}：{}",
                                    record.file_name,
                                    error_text(&error)
                                ));
                                failed = true;
                            }
                        }
                    }
                    Some(_) => {}
                    None => {
                        failures.push(format!(
                            "{}：记录路径不在资源库内，已跳过（文件未被删除）。",
                            record.file_name
                        ));
                        failed = true;
                    }
                }
            }

            if !failed {
                removable_ids.push(record.id);
            }

            completed += 1;
            report_progress(progress, total, completed);
        }

        Ok(())
    })();

    // 无论正常结束、取消还是中止：已经删除的文件对应的记录必须先落库。
    if !removable_ids.is_empty() {
        let removed = store.remove_media(&removable_ids);
        if let Err(error) = removed {
            journal.preserve = true;
            return Err(error);
        }
        delete_thumbnails(library, &removable_ids);
    }

    outcome?;

    Ok(MediaRemovalResult {
        removable_ids,
        failures,
    })
}

/// 检查资源库中所有媒体记录对应的文件是否仍在磁盘上，返回丢失的媒体记录。
///
/// 对应旧版浏览区的丢失文件检查（每批 48 个、在每批前后检查取消）：先查询全部媒体记录，
/// 若没有记录则不上报进度；否则先报告 `(total, 0)`，每检查完一批报告一次已检查数量。
/// 旧版按 `(location_kind, stored_path)` 在每个会话中只检查一次，这部分缓存由调用方保存
/// （本函数本身无状态，每次调用都会检查传入资源库的全部记录）。取消时返回
/// [`Error::Cancelled`]。
pub fn find_missing_media(
    library: &Library,
    store: &dyn LibraryBackend,
    progress: Option<&dyn Fn(MediaOperationProgress)>,
    cancel: &CancelToken,
) -> Result<Vec<MediaRecord>> {
    let records = store.query_media(&MediaQuery::default())?;

    if records.is_empty() {
        return Ok(Vec::new());
    }

    let total = records.len();
    let mut missing = Vec::new();

    report_progress(progress, total, 0);

    let mut offset = 0_usize;

    while offset < records.len() {
        cancel.check()?;

        let end = (offset + MISSING_CHECK_CHUNK_SIZE).min(records.len());

        for record in &records[offset..end] {
            let Some(path) = path_guard::resolve_record_path(library, record) else {
                missing.push(record.clone());
                continue;
            };

            if !path.is_file() {
                missing.push(record.clone());
            }
        }

        cancel.check()?;
        report_progress(progress, total, end);
        offset = end;
    }

    Ok(missing)
}

/// 批量重命名计划中的一个文件：它的记录、当前所在位置以及它所属的文件夹。
struct BatchRenameEntry<'a> {
    record: &'a MediaRecord,
    source_path: PathBuf,
    folder: PathBuf,
}

enum MediaMoveOutcome {
    Moved,
    Skipped,
    Failed(String),
}

/// 移动单个媒体项，返回结果计数分类或取消/意外错误。
fn move_one_media(
    library: &Library,
    store: &dyn LibraryBackend,
    record: &MediaRecord,
    target_directory: &Path,
    cancel: &CancelToken,
) -> Result<MediaMoveOutcome> {
    if record.location_kind != MediaLocationKind::Library {
        return Ok(MediaMoveOutcome::Skipped);
    }

    let Some(source_path) = path_guard::resolve_library_record_path(library, &record.stored_path)
    else {
        return Ok(MediaMoveOutcome::Failed(format!(
            "{}：源文件不在资源库内。",
            record.file_name
        )));
    };
    let mut target_path = normalize_path(&target_directory.join(&record.file_name));
    let source_text = path_text(&source_path);

    if eq_ignore_case(&source_text, &path_text(&target_path)) {
        return Ok(MediaMoveOutcome::Skipped);
    }

    if !source_path.is_file() {
        return Ok(MediaMoveOutcome::Failed(format!(
            "{}：文件不存在。",
            record.file_name
        )));
    }

    let move_result: Result<()> = (|| {
        if target_path.exists() {
            target_path = find_free_target_path(&target_path);
        }

        if !path_guard::is_within_library(library, &target_path) {
            return Err(Error::Other("目标文件不在资源库内。".to_string()));
        }

        // 绝不覆盖已有目标；目标在检查之后才出现时换一个空闲名称再试一次。
        match file_ops::move_file_no_replace(&source_path, &target_path, cancel) {
            Err(Error::Io(error)) if error.kind() == io::ErrorKind::AlreadyExists => {
                let retry_path = find_free_target_path(&target_path);

                if !path_guard::is_within_library(library, &retry_path) {
                    return Err(Error::Other("目标文件不在资源库内。".to_string()));
                }

                file_ops::move_file_no_replace(&source_path, &retry_path, cancel)?;
                target_path = retry_path;
            }
            outcome => outcome?,
        }

        let update_result: Result<()> = (|| {
            let Some(stored_path) = library.try_get_relative_path(&path_text(&target_path)) else {
                return Err(Error::Other("无法计算移动后的文件路径。".to_string()));
            };
            let folder = parent_relative(&stored_path);
            cancel.check()?;
            store.move_media(record.id, &stored_path, &folder)
        })();

        if let Err(error) = update_result {
            try_move_back(&target_path, &source_path);
            return Err(error);
        }

        Ok(())
    })();

    match move_result {
        Ok(()) => Ok(MediaMoveOutcome::Moved),
        Err(Error::Cancelled) => Err(Error::Cancelled),
        Err(error) => Ok(MediaMoveOutcome::Failed(format!(
            "{}：{}",
            record.file_name,
            error_text(&error)
        ))),
    }
}

/// 移动资源库中的文件并重写它的记录。当记录无法写入时，文件会被移回
/// `restore_path`，也就是操作前使用的名称，从而绝不会停留在数据库不知晓的位置。
fn rename_file_core(
    library: &Library,
    store: &dyn LibraryBackend,
    record: &MediaRecord,
    source_path: &Path,
    target_path: &Path,
    restore_path: &Path,
    cancel: &CancelToken,
) -> Result<String> {
    let new_file_name = target_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let source_text = path_text(source_path);
    let target_text = path_text(target_path);

    // 源与目标都必须确认位于资源库内（含目录联接/符号链接解析后的真实路径）。
    if !path_guard::is_within_library(library, source_path)
        || !path_guard::is_within_library(library, target_path)
    {
        return Err(Error::Other(format!(
            "无法重命名“{}”：源文件或目标文件不在资源库内。",
            record.file_name
        )));
    }

    // std::fs::rename 在 Windows 上会替换已存在的目标；旧版 File.Move 则拒绝覆盖。
    // 调用方通常已在前面检查过，这里再保护一次，避免在计划与执行之间出现同名文件时被覆盖。
    let case_only_change = source_text != target_text && eq_ignore_case(&source_text, &target_text);

    if source_text != target_text && !case_only_change && target_path.exists() {
        return Err(Error::Other(format!(
            "无法重命名“{}”：目标文件已存在。",
            record.file_name
        )));
    }

    let move_result = if case_only_change {
        // 两个路径指向同一个文件：重命名只改变大小写，不会覆盖别的内容。
        cancel.check()?;
        fs::rename(source_path, target_path).map_err(Error::Io)
    } else if source_text == target_text {
        Ok(())
    } else {
        // 原子地拒绝已存在的目标；取消时返回 Cancelled 而不是“无法重命名”。
        file_ops::move_file_no_replace(source_path, target_path, cancel)
    };

    if let Err(Error::Cancelled) = move_result {
        return Err(Error::Cancelled);
    }

    if let Err(error) = move_result {
        return Err(Error::Other(format!(
            "无法重命名“{}”：{}",
            record.file_name,
            error_text(&error)
        )));
    }

    let result: Result<String> = (|| {
        let Some(stored_path) = library.try_get_relative_path(&target_text) else {
            return Err(Error::Other("无法计算重命名后的文件路径。".to_string()));
        };

        cancel.check()?;
        store.rename_media(record.id, &stored_path, &new_file_name)?;
        Ok(stored_path)
    })();

    match result {
        Ok(stored_path) => Ok(stored_path),
        Err(Error::Cancelled) => {
            // 未能更新的记录不能指向已不存在的文件。
            try_move_back(target_path, restore_path);
            Err(Error::Cancelled)
        }
        Err(error) => {
            // 未能更新的记录不能指向已不存在的文件。
            let restored = try_move_back(target_path, restore_path);
            let reason = error_text(&error);

            Err(Error::Other(if restored {
                format!("文件“{new_file_name}”的记录更新失败，已恢复原名：{reason}")
            } else {
                format!("文件已改名为“{new_file_name}”，但记录更新失败，且无法恢复原名：{reason}")
            }))
        }
    }
}

/// 报告批处理目前已经处理到媒体列表的多少。
fn report_progress(
    progress: Option<&dyn Fn(MediaOperationProgress)>,
    total: usize,
    completed: usize,
) {
    if let Some(report) = progress {
        report(MediaOperationProgress::new(total as i32, completed as i32));
    }
}

/// 媒体记录被永久移出资源库时清理其缩略图与自定义封面；失败忽略（缩略图可重新生成）。
fn delete_thumbnails(library: &Library, media_ids: &[i64]) {
    for id in media_ids {
        let thumbnail_path = library.thumbnail_directory().join(format!("{id}.jpg"));
        let _ = fs::remove_file(thumbnail_path);
        let cover_path = library.cover_directory().join(format!("{id}.jpg"));
        let _ = fs::remove_file(cover_path);
    }
}

fn validate_file_name(base_name: &str, extension: &str) -> Result<()> {
    if base_name.is_empty() {
        return Err(Error::Invalid("文件名不能为空。".to_string()));
    }

    if utf16_len(base_name) + utf16_len(extension) > MAX_FILE_NAME_LENGTH {
        return Err(Error::Invalid(format!(
            "文件名不能超过 {MAX_FILE_NAME_LENGTH} 个字符。"
        )));
    }

    if base_name == "." || base_name == ".." {
        return Err(Error::Invalid("文件名无效。".to_string()));
    }

    if base_name.ends_with('.') || base_name.ends_with(' ') {
        return Err(Error::Invalid("文件名不能以句点或空格结尾。".to_string()));
    }

    if base_name.chars().any(is_invalid_file_name_char) {
        return Err(Error::Invalid(
            "文件名不能包含 \\ / : * ? \" < > | 等字符。".to_string(),
        ));
    }

    // Windows 保留第一个点之前的名称，因此“CON”和“CON.txt”都无效。
    let stem = base_name.split('.').next().unwrap_or(base_name);

    if RESERVED_FILE_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
    {
        return Err(Error::Invalid(format!(
            "“{stem}”是 Windows 保留名称，不能用作文件名。"
        )));
    }

    Ok(())
}

fn validate_folder_name(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(Error::Invalid("文件夹名称不能为空。".to_string()));
    }

    if utf16_len(name) > MAX_FOLDER_NAME_LENGTH {
        return Err(Error::Invalid(format!(
            "文件夹名称不能超过 {MAX_FOLDER_NAME_LENGTH} 个字符。"
        )));
    }

    if name == "." || name == ".." {
        return Err(Error::Invalid("文件夹名称无效。".to_string()));
    }

    if name.eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME) {
        return Err(Error::Invalid(format!(
            "“{}”是资源库保留的数据目录名称，不能用作文件夹名。",
            Library::DATA_DIRECTORY_NAME
        )));
    }

    if name.ends_with('.') {
        return Err(Error::Invalid("文件夹名称不能以句点结尾。".to_string()));
    }

    if name.chars().any(is_invalid_file_name_char) {
        return Err(Error::Invalid(
            "文件夹名称不能包含 \\ / : * ? \" < > | 等字符。".to_string(),
        ));
    }

    // Windows 保留第一个点之前的名称，因此“CON”和“CON.txt”都无效。
    let stem = name.split('.').next().unwrap_or(name);

    if RESERVED_FILE_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
    {
        return Err(Error::Invalid(format!(
            "“{stem}”是 Windows 保留名称，不能用作文件夹名。"
        )));
    }

    Ok(())
}

fn is_invalid_file_name_char(character: char) -> bool {
    (character as u32) < 32
        || matches!(
            character,
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
        )
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// 按 Windows 上 .NET `Path.GetExtension` 的规则提取扩展名（包含前导点）。
fn windows_extension(file_name: &str) -> &str {
    let bytes = file_name.as_bytes();
    let Some(last) = bytes.len().checked_sub(1) else {
        return "";
    };

    let mut index = bytes.len();

    while index > 0 {
        index -= 1;

        match bytes[index] {
            b'.' => {
                return if index != last {
                    &file_name[index..]
                } else {
                    ""
                };
            }
            b'\\' | b'/' => return "",
            _ => {}
        }
    }

    ""
}

/// 按 Windows 上 .NET `Path.GetFileNameWithoutExtension` 的规则提取不含扩展名的文件名。
fn windows_stem(file_name: &str) -> &str {
    let name = match file_name.rfind(['\\', '/']) {
        Some(index) => &file_name[index + 1..],
        None => file_name,
    };

    match name.rfind('.') {
        Some(index) => &name[..index],
        None => name,
    }
}

/// 目标已有同名项时寻找空闲名称：`名称 (1)`、`名称 (2)`……
fn find_free_target_path(desired_path: &Path) -> PathBuf {
    let directory = desired_path.parent().unwrap_or_else(|| Path::new(""));
    let file_name = desired_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = windows_stem(&file_name);
    let extension = windows_extension(&file_name);

    for index in 1_u64.. {
        let candidate = directory.join(format!("{stem} ({index}){extension}"));

        if !candidate.exists() {
            return candidate;
        }
    }

    unreachable!("infinite iterator always returns a candidate")
}

fn list_entry_names(directory: &Path) -> Result<Vec<String>> {
    let display_name = directory
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();

    let entries = fs::read_dir(directory)
        .map_err(|error| Error::Other(format!("无法读取文件夹“{display_name}”：{error}")))?;

    let mut names = Vec::new();

    for entry in entries {
        let entry = entry
            .map_err(|error| Error::Other(format!("无法读取文件夹“{display_name}”：{error}")))?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }

    Ok(names)
}

/// 目录移动失败：普通 I/O 错误表示目录未动或已恢复；`StuckAt` 表示目录停留在临时名，
/// 必须保留重命名日志供下次打开恢复。
#[derive(Debug)]
enum DirectoryMoveError {
    Io(io::Error),
    StuckAt(PathBuf, String),
}

/// 移动目录。Windows 会拒绝目标仅大小写不同的移动，因此这种重命名会先经由同一父目录下的
/// 临时文件夹中转。
fn move_directory(
    source_path: &Path,
    target_path: &Path,
) -> std::result::Result<(), DirectoryMoveError> {
    let source_text = path_text(source_path);
    let target_text = path_text(target_path);

    if source_text == target_text {
        return Ok(());
    }

    if !eq_ignore_case(&source_text, &target_text) {
        fs::rename(source_path, target_path).map_err(DirectoryMoveError::Io)?;
        return Ok(());
    }

    let temporary_path = PathBuf::from(format!(
        "{target_text}.frameshelf-rename-{}",
        unique_suffix()
    ));
    fs::rename(source_path, &temporary_path).map_err(DirectoryMoveError::Io)?;

    if let Err(error) = fs::rename(&temporary_path, target_path) {
        if !try_move_directory_back(&temporary_path, source_path) {
            let message = format!(
                "无法重命名文件夹，并且无法恢复原名；文件夹现在位于“{}”。",
                path_text(&temporary_path)
            );
            return Err(DirectoryMoveError::StuckAt(temporary_path, message));
        }

        return Err(DirectoryMoveError::Io(error));
    }

    Ok(())
}

fn try_move_directory_back(moved_path: &Path, original_path: &Path) -> bool {
    if !moved_path.is_dir() {
        return false;
    }

    // 仅改变大小写的重命名仍会把原路径视为已存在，因为两个名称指向同一个文件夹；
    // 这种情况下允许移回原位。
    let same_directory = eq_ignore_case(&path_text(moved_path), &path_text(original_path));

    if !same_directory && original_path.exists() {
        return false;
    }

    // 文件夹会留在目标位置；错误会报告给调用方。
    move_directory(moved_path, original_path).is_ok()
}

fn try_move_back(moved_path: &Path, original_path: &Path) -> bool {
    if !moved_path.is_file() {
        return false;
    }

    // 仅改变大小写的重命名仍会把原路径视为已存在，因为两个名称指向同一个文件；
    // 这种情况下允许移回原位。
    let same_file = eq_ignore_case(&path_text(moved_path), &path_text(original_path));

    if !same_file && original_path.exists() {
        return false;
    }

    // 文件会留在目标文件夹中；错误会报告给调用方。
    if same_file {
        fs::rename(moved_path, original_path).is_ok()
    } else {
        file_ops::move_file_no_replace(moved_path, original_path, &CancelToken::new()).is_ok()
    }
}

fn unique_suffix() -> String {
    let counter = RENAME_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("{nanos:032x}{counter:016x}")
}

fn parent_relative(stored_path: &str) -> String {
    Path::new(stored_path)
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 把路径转为绝对路径并做词法规范化（折叠 `.` 与 `..`），不访问文件系统。
fn normalize_path(path: &Path) -> PathBuf {
    let combined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        match std::env::current_dir() {
            Ok(current) => current.join(path),
            Err(_) => path.to_path_buf(),
        }
    };

    let mut normalized = PathBuf::new();

    for component in combined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(std::path::MAIN_SEPARATOR_STR),
            Component::Normal(part) => normalized.push(part),
        }
    }

    normalized
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn eq_ignore_case(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

/// 取面向用户的错误文本：保留旧版 `exception.Message` 对应的中文或底层错误文本，
/// 不附加核心层错误枚举的英文前缀。
fn error_text(error: &Error) -> String {
    match error {
        Error::Io(error) => error.to_string(),
        Error::Json(error) => error.to_string(),
        Error::Sqlite(error) => error.to_string(),
        Error::Invalid(message)
        | Error::NotFound(message)
        | Error::Corrupt(message)
        | Error::Unsupported(message)
        | Error::Other(message) => message.clone(),
        Error::Cancelled => "已取消。".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{FolderOrderState, FolderSortMode, MediaKind, MediaQuery};
    use crate::rules::folder_tree::{pin_first, remove_from_order, rename_in_order};
    use crate::services::library;
    use crate::store::SqliteLibraryStore;
    use crate::traits::DeleteOutcome;
    use std::cell::RefCell;
    use std::sync::{Arc, Mutex};
    use tempfile::TempDir;

    const TIMESTAMP: &str = "2024-01-01T00:00:00.0000000+00:00";

    fn create_test_library(workspace: &TempDir) -> Library {
        let root = workspace.path().join("Library");
        let root_text = root.to_string_lossy().into_owned();
        library::create(&root_text, "测试资源库").unwrap()
    }

    fn open_test_store(library_model: &Library) -> Arc<SqliteLibraryStore> {
        library::open_store(library_model).unwrap()
    }

    fn create_file(workspace: &TempDir, relative: &str, content: &str) -> PathBuf {
        let full_path = workspace.path().join(relative);

        if let Some(parent) = full_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }

        fs::write(&full_path, content).unwrap();
        full_path
    }

    fn join_path(parts: &[&str]) -> String {
        let mut path = PathBuf::new();

        for part in parts {
            path.push(part);
        }

        path.to_string_lossy().into_owned()
    }

    fn library_record(stored_path: &str, file_name: &str) -> MediaRecord {
        let folder = Path::new(stored_path)
            .parent()
            .map(|parent| parent.to_string_lossy().into_owned())
            .unwrap_or_default();

        MediaRecord {
            id: 0,
            location_kind: MediaLocationKind::Library,
            stored_path: stored_path.to_string(),
            folder,
            file_name: file_name.to_string(),
            kind: MediaKind::Image,
            size_bytes: 100,
            last_write_time: TIMESTAMP.to_string(),
            imported_at: TIMESTAMP.to_string(),
            rating: 0,
        }
    }

    fn referenced_record(full_path: &Path) -> MediaRecord {
        MediaRecord {
            id: 0,
            location_kind: MediaLocationKind::Referenced,
            stored_path: full_path.to_string_lossy().into_owned(),
            folder: full_path
                .parent()
                .map(|parent| parent.to_string_lossy().into_owned())
                .unwrap_or_default(),
            file_name: full_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            kind: MediaKind::Image,
            size_bytes: 100,
            last_write_time: TIMESTAMP.to_string(),
            imported_at: TIMESTAMP.to_string(),
            rating: 0,
        }
    }

    fn run_with_progress<T>(
        run: impl FnOnce(&dyn Fn(MediaOperationProgress)) -> T,
    ) -> (T, Vec<MediaOperationProgress>) {
        let values = RefCell::new(Vec::new());
        let sink = |progress: MediaOperationProgress| values.borrow_mut().push(progress);
        let result = run(&sink);
        let collected = values.into_inner();
        (result, collected)
    }

    fn assert_invalid_message<T: std::fmt::Debug>(result: Result<T>, expected: &str) {
        match result {
            Err(Error::Invalid(message)) => assert_eq!(message, expected),
            other => panic!("expected Invalid({expected:?}), got {other:?}"),
        }
    }

    fn assert_invalid_contains<T: std::fmt::Debug>(result: Result<T>, needle: &str) {
        match result {
            Err(Error::Invalid(message)) => {
                assert!(
                    message.contains(needle),
                    "expected invalid message to contain {needle:?}, got {message:?}"
                );
            }
            other => panic!("expected Invalid containing {needle:?}, got {other:?}"),
        }
    }

    fn assert_invalid<T: std::fmt::Debug>(result: Result<T>) {
        assert!(
            matches!(result, Err(Error::Invalid(_))),
            "expected Invalid, got {result:?}"
        );
    }

    fn assert_other_contains<T: std::fmt::Debug>(result: Result<T>, needle: &str) {
        match result {
            Err(Error::Other(message)) => {
                assert!(
                    message.contains(needle),
                    "expected Other message to contain {needle:?}, got {message:?}"
                );
            }
            other => panic!("expected Other containing {needle:?}, got {other:?}"),
        }
    }

    fn assert_not_found_contains<T: std::fmt::Debug>(result: Result<T>, needle: &str) {
        match result {
            Err(Error::NotFound(message)) => {
                assert!(
                    message.contains(needle),
                    "expected not found message to contain {needle:?}, got {message:?}"
                );
            }
            other => panic!("expected NotFound containing {needle:?}, got {other:?}"),
        }
    }

    #[derive(Clone, Copy)]
    enum RecycleFailure {
        None,
        Other(&'static str),
        NotFound,
        NotFoundIo,
        Cancelled,
    }

    /// 记录所请求删除路径的回收站假实现；正常模式下真正删除临时文件/目录。
    #[derive(Clone)]
    struct RecordingRecycleBin {
        files: Arc<Mutex<Vec<PathBuf>>>,
        folders: Arc<Mutex<Vec<PathBuf>>>,
        failure: RecycleFailure,
    }

    impl RecordingRecycleBin {
        fn new() -> Self {
            Self {
                files: Arc::default(),
                folders: Arc::default(),
                failure: RecycleFailure::None,
            }
        }

        fn failing(message: &'static str) -> Self {
            Self {
                failure: RecycleFailure::Other(message),
                ..Self::new()
            }
        }

        fn missing() -> Self {
            Self {
                failure: RecycleFailure::NotFound,
                ..Self::new()
            }
        }

        fn missing_io() -> Self {
            Self {
                failure: RecycleFailure::NotFoundIo,
                ..Self::new()
            }
        }

        fn cancelled() -> Self {
            Self {
                failure: RecycleFailure::Cancelled,
                ..Self::new()
            }
        }

        fn files(&self) -> Vec<PathBuf> {
            self.files.lock().unwrap().clone()
        }

        fn folders(&self) -> Vec<PathBuf> {
            self.folders.lock().unwrap().clone()
        }
    }

    impl RecycleBin for RecordingRecycleBin {
        fn send_to_recycle_bin(&self, path: &Path, cancel: &CancelToken) -> Result<DeleteOutcome> {
            cancel.check()?;

            match self.failure {
                RecycleFailure::None => {}
                RecycleFailure::Other(message) => return Err(Error::Other(message.to_string())),
                RecycleFailure::NotFound => {
                    return Err(Error::NotFound("找不到文件。".to_string()));
                }
                RecycleFailure::NotFoundIo => {
                    return Err(Error::Io(io::Error::new(
                        io::ErrorKind::NotFound,
                        "找不到文件。",
                    )));
                }
                RecycleFailure::Cancelled => return Err(Error::Cancelled),
            }

            if path.is_dir() {
                self.folders.lock().unwrap().push(path.to_path_buf());
                fs::remove_dir_all(path)?;
            } else {
                self.files.lock().unwrap().push(path.to_path_buf());
                fs::remove_file(path)?;
            }

            Ok(DeleteOutcome::Recycled)
        }
    }

    #[test]
    fn get_folders_lists_nested_and_empty_folders_but_not_the_data_directory() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let root = Path::new(library_model.root_path());

        fs::create_dir_all(root.join("旅行").join("2024")).unwrap();
        fs::create_dir_all(root.join("空文件夹")).unwrap();
        fs::create_dir_all(
            library_model
                .data_directory()
                .join(Library::THUMBNAIL_DIRECTORY_NAME),
        )
        .unwrap();

        let folders = get_folders(&library_model).unwrap();
        let mut expected = vec![
            join_path(&["旅行", "2024"]),
            "旅行".to_string(),
            "空文件夹".to_string(),
        ];
        expected.sort_by_key(|folder| folder.to_lowercase());

        assert_eq!(folders, expected);
    }

    #[test]
    fn get_folders_skips_data_directories_at_any_depth_and_handles_missing_root() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let root = Path::new(library_model.root_path());

        fs::create_dir_all(root.join("旅行").join(".frameshelf").join("nested")).unwrap();
        fs::create_dir_all(root.join("旅行").join(".FRAMESHELF")).unwrap();
        fs::create_dir_all(root.join("b")).unwrap();
        fs::create_dir_all(root.join("A")).unwrap();

        assert_eq!(get_folders(&library_model).unwrap(), vec!["A", "b", "旅行"]);

        let missing = Library::new(
            workspace.path().join("不存在的库").to_string_lossy(),
            "缺失",
        );
        assert!(get_folders(&missing).unwrap().is_empty());
    }

    #[test]
    fn create_folder_at_root_and_below_another_folder() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let cancel = CancelToken::new();

        let root = create_folder(&library_model, None, "  旅行  ", &cancel).unwrap();
        let nested = create_folder(&library_model, Some(&root), "2024", &cancel).unwrap();

        assert_eq!(root, "旅行");
        assert_eq!(nested, join_path(&["旅行", "2024"]));
        assert!(
            Path::new(library_model.root_path())
                .join("旅行")
                .join("2024")
                .is_dir()
        );
        assert!(get_folders(&library_model).unwrap().contains(&nested));
    }

    #[test]
    fn create_folder_rejects_duplicates() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let cancel = CancelToken::new();

        create_folder(&library_model, None, "旅行", &cancel).unwrap();

        let result = create_folder(&library_model, None, "旅行", &cancel);
        assert_invalid_message(result, "文件夹“旅行”已存在。");
    }

    #[test]
    fn create_folder_rejects_invalid_names() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let cancel = CancelToken::new();

        for name in ["", "   ", "a\\b", "a/b", "a:b", "..", ".", "末尾."] {
            assert_invalid(create_folder(&library_model, None, name, &cancel));
            assert!(get_folders(&library_model).unwrap().is_empty());
        }
    }

    #[test]
    fn create_folder_rejects_parents_outside_the_library() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let cancel = CancelToken::new();

        assert_invalid(create_folder(&library_model, Some(".."), "外部", &cancel));
        assert_invalid(create_folder(
            &library_model,
            Some(Library::DATA_DIRECTORY_NAME),
            "内部",
            &cancel,
        ));
        assert_invalid(create_folder(
            &library_model,
            Some(".FRAMESHELF"),
            "内部",
            &cancel,
        ));
    }

    #[test]
    fn create_folder_rejects_existing_file_and_wraps_io_failure() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/同名", "file");
        assert_invalid_message(
            create_folder(&library_model, None, "同名", &cancel),
            "文件夹“同名”已存在。",
        );

        create_file(&workspace, "Library/文件", "file");
        assert_other_contains(
            create_folder(&library_model, Some("文件"), "子文件夹", &cancel),
            "无法创建文件夹“子文件夹”",
        );
    }

    #[test]
    fn create_folder_checks_cancellation_first_and_accepts_boundary_length() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let cancel = CancelToken::new();

        let boundary = "a".repeat(MAX_FOLDER_NAME_LENGTH);
        assert_eq!(
            create_folder(&library_model, None, &boundary, &cancel).unwrap(),
            boundary
        );

        let too_long = "a".repeat(MAX_FOLDER_NAME_LENGTH + 1);
        assert_invalid(create_folder(&library_model, None, &too_long, &cancel));

        let cancelled = CancelToken::new();
        cancelled.cancel();
        assert!(matches!(
            create_folder(&library_model, None, "", &cancelled),
            Err(Error::Cancelled)
        ));
    }

    #[test]
    fn name_validation_matches_legacy_boundaries() {
        assert!(validate_folder_name(&"a".repeat(100)).is_ok());
        assert_eq!(
            validate_folder_name(&"a".repeat(101))
                .unwrap_err()
                .to_string(),
            "invalid input: 文件夹名称不能超过 100 个字符。"
        );
        assert!(validate_folder_name(&"😀".repeat(50)).is_ok());
        assert_invalid(validate_folder_name(&"😀".repeat(51)));
        assert_eq!(
            validate_folder_name("a.").unwrap_err().to_string(),
            "invalid input: 文件夹名称不能以句点结尾。"
        );

        assert!(validate_file_name(&"a".repeat(251), ".jpg").is_ok());
        assert_invalid(validate_file_name(&"a".repeat(252), ".jpg"));
        assert!(validate_file_name(&"😀".repeat(125), ".jpg").is_ok());
        assert_invalid(validate_file_name(&"😀".repeat(126), ".jpg"));
        assert_invalid(validate_file_name("a ", ".jpg"));
        assert_invalid(validate_file_name("a\u{1}", ".jpg"));
        assert!(matches!(
            validate_file_name("CON", ".txt"),
            Err(Error::Invalid(message)) if message == "“CON”是 Windows 保留名称，不能用作文件名。"
        ));
        assert_invalid(validate_file_name("nul.txt", ".jpg"));
        assert_invalid(validate_file_name("clock$", ".jpg"));
        assert_invalid(validate_file_name("com1", ".jpg"));
        assert_invalid(validate_file_name("lpt9", ".jpg"));
        assert_invalid(validate_file_name(".", ".jpg"));
        assert_invalid(validate_file_name("..", ".jpg"));
    }

    #[test]
    fn move_moves_the_file_and_updates_the_record() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let source = create_file(&workspace, "Library/照片/a.jpg", "content");
        create_file(&workspace, "Library/旅行/placeholder.txt", "");
        let inserted = store
            .add_media(&[library_record(&join_path(&["照片", "a.jpg"]), "a.jpg")])
            .unwrap();

        let result = move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            Some("旅行"),
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.moved_count, 1);
        assert_eq!(result.skipped_count, 0);
        assert_eq!(result.failed_count, 0);
        assert!(result.errors.is_empty());
        assert!(!source.exists());
        assert_eq!(
            fs::read_to_string(
                Path::new(library_model.root_path())
                    .join("旅行")
                    .join("a.jpg")
            )
            .unwrap(),
            "content"
        );

        let records = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].stored_path, join_path(&["旅行", "a.jpg"]));
        assert_eq!(records[0].folder, "旅行");
        assert_eq!(records[0].id, inserted[0].id);
    }

    #[test]
    fn move_to_root_uses_the_library_root() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/照片/a.jpg", "content");
        let inserted = store
            .add_media(&[library_record(&join_path(&["照片", "a.jpg"]), "a.jpg")])
            .unwrap();

        let result = move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            None,
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.moved_count, 1);
        assert!(Path::new(library_model.root_path()).join("a.jpg").is_file());

        let records = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(records[0].stored_path, "a.jpg");
        assert_eq!(records[0].folder, "");
    }

    #[test]
    fn move_renames_when_the_target_name_is_taken() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/照片/a.jpg", "moving");
        create_file(&workspace, "Library/旅行/a.jpg", "existing");
        let inserted = store
            .add_media(&[library_record(&join_path(&["照片", "a.jpg"]), "a.jpg")])
            .unwrap();

        let result = move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            Some("旅行"),
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.moved_count, 1);
        let target_directory = Path::new(library_model.root_path()).join("旅行");
        assert_eq!(
            fs::read_to_string(target_directory.join("a.jpg")).unwrap(),
            "existing"
        );
        assert_eq!(
            fs::read_to_string(target_directory.join("a (1).jpg")).unwrap(),
            "moving"
        );

        let records = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(records[0].stored_path, join_path(&["旅行", "a (1).jpg"]));
    }

    #[test]
    fn move_skips_multiple_taken_names() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/照片/a.jpg", "moving");
        create_file(&workspace, "Library/旅行/a.jpg", "one");
        create_file(&workspace, "Library/旅行/a (1).jpg", "two");
        let inserted = store
            .add_media(&[library_record(&join_path(&["照片", "a.jpg"]), "a.jpg")])
            .unwrap();

        let result = move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            Some("旅行"),
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.moved_count, 1);
        let target_directory = Path::new(library_model.root_path()).join("旅行");
        assert_eq!(
            fs::read_to_string(target_directory.join("a (2).jpg")).unwrap(),
            "moving"
        );
        assert_eq!(
            store.query_media(&MediaQuery::default()).unwrap()[0].stored_path,
            join_path(&["旅行", "a (2).jpg"])
        );
    }

    #[test]
    fn move_skips_referenced_files_and_files_already_in_the_target() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");
        create_file(&workspace, "Library/旅行/b.jpg", "already there");

        let inserted = store
            .add_media(&[
                referenced_record(&referenced_path),
                library_record(&join_path(&["旅行", "b.jpg"]), "b.jpg"),
            ])
            .unwrap();

        let result = move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            Some("旅行"),
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.moved_count, 0);
        assert_eq!(result.skipped_count, 2);
        assert!(referenced_path.is_file());

        let records = store.query_media(&MediaQuery::default()).unwrap();
        let referenced = records
            .iter()
            .find(|record| record.location_kind == MediaLocationKind::Referenced)
            .unwrap();
        assert_eq!(
            referenced.stored_path,
            referenced_path.to_string_lossy().into_owned()
        );
        let library_item = records
            .iter()
            .find(|record| record.location_kind == MediaLocationKind::Library)
            .unwrap();
        assert_eq!(library_item.stored_path, join_path(&["旅行", "b.jpg"]));
    }

    #[test]
    fn move_reports_missing_files() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let inserted = store
            .add_media(&[library_record(
                &join_path(&["照片", "gone.jpg"]),
                "gone.jpg",
            )])
            .unwrap();

        let result = move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            None,
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.moved_count, 0);
        assert_eq!(result.failed_count, 1);
        assert_eq!(result.skipped_count, 0);
        assert_eq!(result.errors, vec!["gone.jpg：文件不存在。"]);
    }

    #[test]
    fn move_rolls_the_file_back_when_the_record_cannot_be_updated() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        // 第二条记录已经占用了目标路径，因此第一条记录的数据库更新会失败。
        create_file(&workspace, "Library/照片/a.jpg", "moving");
        let inserted = store
            .add_media(&[
                library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
                library_record("a.jpg", "a.jpg"),
            ])
            .unwrap();

        let result = move_media(
            &library_model,
            store.as_ref(),
            &inserted[..1],
            None,
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.moved_count, 0);
        assert_eq!(result.failed_count, 1);
        assert_eq!(result.errors.len(), 1);
        let root = Path::new(library_model.root_path());
        assert!(root.join("照片").join("a.jpg").is_file());
        assert!(!root.join("a.jpg").exists());

        let query = MediaQuery {
            location_kind: Some(MediaLocationKind::Library),
            folder: Some("照片".to_string()),
            ..MediaQuery::default()
        };
        let records = store.query_media(&query).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].stored_path, join_path(&["照片", "a.jpg"]));
    }

    #[test]
    fn move_rejects_targets_outside_the_library_or_missing_folders() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let inserted = store
            .add_media(&[library_record("a.jpg", "a.jpg")])
            .unwrap();

        assert_invalid_message(
            move_media(
                &library_model,
                store.as_ref(),
                &inserted,
                Some(".."),
                None,
                &cancel,
            ),
            "目标文件夹不在资源库内。",
        );
        assert_invalid_message(
            move_media(
                &library_model,
                store.as_ref(),
                &inserted,
                Some(Library::DATA_DIRECTORY_NAME),
                None,
                &cancel,
            ),
            "目标文件夹不在资源库内。",
        );
        assert!(matches!(
            move_media(
                &library_model,
                store.as_ref(),
                &inserted,
                Some("不存在的文件夹"),
                None,
                &cancel,
            ),
            Err(Error::NotFound(message)) if message == "目标文件夹不存在。"
        ));
    }

    #[test]
    fn move_counts_every_record_separately() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/照片/a.jpg", "a");
        create_file(&workspace, "Library/照片/b.jpg", "b");

        let inserted = store
            .add_media(&[
                library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["照片", "b.jpg"]), "b.jpg"),
                library_record(&join_path(&["照片", "gone.jpg"]), "gone.jpg"),
            ])
            .unwrap();

        let result = move_media(
            &library_model,
            store.as_ref(),
            &inserted,
            None,
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.moved_count, 2);
        assert_eq!(result.failed_count, 1);
        assert_eq!(result.skipped_count, 0);

        let root_query = MediaQuery {
            location_kind: Some(MediaLocationKind::Library),
            folder: Some(String::new()),
            include_subfolders: false,
            ..MediaQuery::default()
        };
        assert_eq!(store.query_media(&root_query).unwrap().len(), 2);

        let folder_query = MediaQuery {
            location_kind: Some(MediaLocationKind::Library),
            folder: Some("照片".to_string()),
            ..MediaQuery::default()
        };
        assert_eq!(store.query_media(&folder_query).unwrap().len(), 1);
    }

    #[test]
    fn move_reports_progress_for_every_file_including_skipped_ones() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/照片/a.jpg", "a");
        let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");
        fs::create_dir_all(Path::new(library_model.root_path()).join("旅行")).unwrap();

        let inserted = store
            .add_media(&[
                library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
                referenced_record(&referenced_path),
            ])
            .unwrap();

        let (result, values) = run_with_progress(|progress| {
            move_media(
                &library_model,
                store.as_ref(),
                &inserted,
                Some("旅行"),
                Some(progress),
                &cancel,
            )
            .unwrap()
        });

        assert_eq!(result.moved_count, 1);
        assert_eq!(result.skipped_count, 1);
        // 外部引用的文件会被跳过，但仍计为已处理：这个数字表示列表中有多少
        // 已完成操作，而不是有多少被移动。
        assert_eq!(
            values,
            vec![
                MediaOperationProgress::new(2, 0),
                MediaOperationProgress::new(2, 1),
                MediaOperationProgress::new(2, 2),
            ]
        );
    }

    #[test]
    fn move_progress_includes_failures_and_initial_cancel_reports_start_only() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let inserted = store
            .add_media(&[
                library_record(&join_path(&["照片", "gone.jpg"]), "gone.jpg"),
                library_record("a.jpg", "a.jpg"),
            ])
            .unwrap();

        let (result, values) = run_with_progress(|progress| {
            move_media(
                &library_model,
                store.as_ref(),
                &inserted,
                None,
                Some(progress),
                &cancel,
            )
            .unwrap()
        });

        assert_eq!(result.failed_count, 1);
        assert_eq!(result.skipped_count, 1);
        assert_eq!(
            values,
            vec![
                MediaOperationProgress::new(2, 0),
                MediaOperationProgress::new(2, 1),
                MediaOperationProgress::new(2, 2),
            ]
        );

        let cancelled = CancelToken::new();
        cancelled.cancel();
        let (result, values) = run_with_progress(|progress| {
            move_media(
                &library_model,
                store.as_ref(),
                &inserted,
                None,
                Some(progress),
                &cancelled,
            )
        });
        assert!(matches!(result, Err(Error::Cancelled)));
        assert_eq!(values, vec![MediaOperationProgress::new(2, 0)]);
    }

    #[test]
    fn rename_renames_the_file_and_updates_the_record() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let source = create_file(&workspace, "Library/照片/a.jpg", "content");
        let inserted = store
            .add_media(&[library_record(&join_path(&["照片", "a.jpg"]), "a.jpg")])
            .unwrap();

        let renamed_path = rename_media(
            &library_model,
            store.as_ref(),
            &inserted[0],
            "  新名字  ",
            &cancel,
        )
        .unwrap();

        assert_eq!(renamed_path, join_path(&["照片", "新名字.jpg"]));
        assert!(!source.exists());
        assert_eq!(
            fs::read_to_string(
                Path::new(library_model.root_path())
                    .join("照片")
                    .join("新名字.jpg")
            )
            .unwrap(),
            "content"
        );

        let records = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].id, inserted[0].id);
        assert_eq!(records[0].stored_path, join_path(&["照片", "新名字.jpg"]));
        assert_eq!(records[0].folder, "照片");
        assert_eq!(records[0].file_name, "新名字.jpg");
    }

    #[test]
    fn rename_keeps_the_extension_when_the_name_contains_dots() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/photo.2024.jpg", "content");
        let inserted = store
            .add_media(&[library_record(
                &join_path(&["旅行", "photo.2024.jpg"]),
                "photo.2024.jpg",
            )])
            .unwrap();

        let renamed_path = rename_media(
            &library_model,
            store.as_ref(),
            &inserted[0],
            "summer",
            &cancel,
        )
        .unwrap();

        assert_eq!(renamed_path, join_path(&["旅行", "summer.jpg"]));
        assert!(
            Path::new(library_model.root_path())
                .join("旅行")
                .join("summer.jpg")
                .is_file()
        );
        assert_eq!(
            store.query_media(&MediaQuery::default()).unwrap()[0].file_name,
            "summer.jpg"
        );
    }

    #[test]
    fn rename_can_change_only_the_case() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/a.jpg", "content");
        let inserted = store
            .add_media(&[library_record("a.jpg", "a.jpg")])
            .unwrap();

        let renamed_path =
            rename_media(&library_model, store.as_ref(), &inserted[0], "A", &cancel).unwrap();

        assert_eq!(renamed_path, "A.jpg");
        assert!(Path::new(library_model.root_path()).join("A.jpg").is_file());
        assert_eq!(
            store.query_media(&MediaQuery::default()).unwrap()[0].file_name,
            "A.jpg"
        );
    }

    #[test]
    fn rename_with_the_same_name_changes_nothing() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let source = create_file(&workspace, "Library/a.jpg", "content");
        let inserted = store
            .add_media(&[library_record("a.jpg", "a.jpg")])
            .unwrap();

        let renamed_path =
            rename_media(&library_model, store.as_ref(), &inserted[0], "a", &cancel).unwrap();

        assert_eq!(renamed_path, "a.jpg");
        assert!(source.is_file());
    }

    #[test]
    fn rename_rejects_referenced_files() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");
        let inserted = store
            .add_media(&[referenced_record(&referenced_path)])
            .unwrap();

        assert_invalid_contains(
            rename_media(
                &library_model,
                store.as_ref(),
                &inserted[0],
                "renamed",
                &cancel,
            ),
            "外部引用",
        );
        assert!(referenced_path.is_file());
        assert_eq!(
            store.query_media(&MediaQuery::default()).unwrap()[0].stored_path,
            referenced_path.to_string_lossy().into_owned()
        );
    }

    #[test]
    fn rename_rejects_an_existing_target() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let source = create_file(&workspace, "Library/a.jpg", "a");
        create_file(&workspace, "Library/b.jpg", "b");
        let inserted = store
            .add_media(&[library_record("a.jpg", "a.jpg")])
            .unwrap();

        assert_invalid_message(
            rename_media(&library_model, store.as_ref(), &inserted[0], "b", &cancel),
            "文件“b.jpg”已存在。",
        );
        assert!(source.is_file());
        assert_eq!(
            fs::read_to_string(Path::new(library_model.root_path()).join("b.jpg")).unwrap(),
            "b"
        );
        assert_eq!(
            store.query_media(&MediaQuery::default()).unwrap()[0].file_name,
            "a.jpg"
        );
    }

    #[test]
    fn rename_rejects_an_existing_directory_with_the_target_file_name() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/a.jpg", "a");
        fs::create_dir_all(Path::new(library_model.root_path()).join("b.jpg")).unwrap();
        let inserted = store
            .add_media(&[library_record("a.jpg", "a.jpg")])
            .unwrap();

        assert_invalid_message(
            rename_media(&library_model, store.as_ref(), &inserted[0], "b", &cancel),
            "文件夹“b.jpg”已存在。",
        );
        assert!(Path::new(library_model.root_path()).join("a.jpg").is_file());
    }

    #[test]
    fn rename_rejects_invalid_names() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let source = create_file(&workspace, "Library/a.jpg", "content");
        let inserted = store
            .add_media(&[library_record("a.jpg", "a.jpg")])
            .unwrap();

        for name in [
            "", "   ", "a\\b", "a/b", "a:b", "a?b", "..", ".", "末尾.", "CON", "nul",
        ] {
            assert_invalid(rename_media(
                &library_model,
                store.as_ref(),
                &inserted[0],
                name,
                &cancel,
            ));
            assert!(source.is_file());
            assert_eq!(
                store.query_media(&MediaQuery::default()).unwrap()[0].file_name,
                "a.jpg"
            );
        }
    }

    #[test]
    fn rename_reports_missing_files() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let inserted = store
            .add_media(&[library_record("gone.jpg", "gone.jpg")])
            .unwrap();

        assert_not_found_contains(
            rename_media(
                &library_model,
                store.as_ref(),
                &inserted[0],
                "renamed",
                &cancel,
            ),
            "gone.jpg",
        );
    }

    #[test]
    fn rename_rolls_the_file_back_when_the_record_cannot_be_updated() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        // 第二条记录已经占用了目标路径，因此第一条记录的数据库更新会失败。
        let source = create_file(&workspace, "Library/a.jpg", "moving");
        let inserted = store
            .add_media(&[
                library_record("a.jpg", "a.jpg"),
                library_record("b.jpg", "b.jpg"),
            ])
            .unwrap();

        assert_other_contains(
            rename_media(&library_model, store.as_ref(), &inserted[0], "b", &cancel),
            "记录更新失败",
        );
        assert!(source.is_file());
        assert!(!Path::new(library_model.root_path()).join("b.jpg").exists());

        let records = store.query_media(&MediaQuery::default()).unwrap();
        let record = records
            .iter()
            .find(|record| record.id == inserted[0].id)
            .unwrap();
        assert_eq!(record.file_name, "a.jpg");
        assert_eq!(record.stored_path, "a.jpg");
    }

    #[test]
    fn rename_checks_cancellation_before_validation() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/a.jpg", "content");
        let inserted = store
            .add_media(&[library_record("a.jpg", "a.jpg")])
            .unwrap();
        cancel.cancel();

        assert!(matches!(
            rename_media(&library_model, store.as_ref(), &inserted[0], "", &cancel),
            Err(Error::Cancelled)
        ));
    }

    #[test]
    fn rename_folder_renames_the_folder_and_updates_the_records_inside_it() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        create_file(&workspace, "Library/旅行/2024/b.jpg", "b");
        create_file(&workspace, "Library/旅行2/c.jpg", "c");
        let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");

        store
            .add_media(&[
                library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["旅行", "2024", "b.jpg"]), "b.jpg"),
                library_record(&join_path(&["旅行2", "c.jpg"]), "c.jpg"),
                referenced_record(&referenced_path),
            ])
            .unwrap();

        let renamed_folder =
            rename_folder(&library_model, store.as_ref(), "旅行", "  相册  ", &cancel).unwrap();

        assert_eq!(renamed_folder, "相册");
        let root = Path::new(library_model.root_path());
        assert!(!root.join("旅行").exists());
        assert!(root.join("相册").join("a.jpg").is_file());
        assert!(root.join("相册").join("2024").join("b.jpg").is_file());
        assert!(root.join("旅行2").join("c.jpg").is_file());
        assert!(referenced_path.is_file());

        let records = store.query_media(&MediaQuery::default()).unwrap();
        let direct = records
            .iter()
            .find(|record| record.file_name == "a.jpg")
            .unwrap();
        assert_eq!(direct.stored_path, join_path(&["相册", "a.jpg"]));
        assert_eq!(direct.folder, "相册");

        let nested = records
            .iter()
            .find(|record| record.file_name == "b.jpg")
            .unwrap();
        assert_eq!(nested.stored_path, join_path(&["相册", "2024", "b.jpg"]));
        assert_eq!(nested.folder, join_path(&["相册", "2024"]));

        // 名字只是以重命名后名称开头的文件夹，其记录保持不变。
        let sibling = records
            .iter()
            .find(|record| record.file_name == "c.jpg")
            .unwrap();
        assert_eq!(sibling.stored_path, join_path(&["旅行2", "c.jpg"]));

        let referenced = records
            .iter()
            .find(|record| record.location_kind == MediaLocationKind::Referenced)
            .unwrap();
        assert_eq!(
            referenced.stored_path,
            referenced_path.to_string_lossy().into_owned()
        );
    }

    #[test]
    fn rename_folder_can_change_only_the_case() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/travel/a.jpg", "content");
        let inserted = store
            .add_media(&[library_record(&join_path(&["travel", "a.jpg"]), "a.jpg")])
            .unwrap();

        let renamed_folder =
            rename_folder(&library_model, store.as_ref(), "travel", "Travel", &cancel).unwrap();

        assert_eq!(renamed_folder, "Travel");
        let root = Path::new(library_model.root_path());
        let directory_names: Vec<String> = fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(directory_names.iter().any(|name| name == "Travel"));

        let records = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(records[0].id, inserted[0].id);
        assert_eq!(records[0].stored_path, join_path(&["Travel", "a.jpg"]));
        assert_eq!(records[0].folder, "Travel");
    }

    #[test]
    fn rename_folder_rejects_an_existing_target() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        create_file(&workspace, "Library/相册/b.jpg", "b");

        store
            .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
            .unwrap();

        assert_invalid_message(
            rename_folder(&library_model, store.as_ref(), "旅行", "相册", &cancel),
            "文件夹“相册”已存在。",
        );

        let root = Path::new(library_model.root_path());
        assert!(root.join("旅行").is_dir());
        assert!(root.join("相册").join("b.jpg").is_file());
        assert_eq!(
            store.query_media(&MediaQuery::default()).unwrap()[0].stored_path,
            join_path(&["旅行", "a.jpg"])
        );
    }

    #[test]
    fn rename_folder_rejects_an_existing_file_with_the_target_name() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        create_file(&workspace, "Library/相册", "file");

        assert_invalid_message(
            rename_folder(&library_model, store.as_ref(), "旅行", "相册", &cancel),
            "文件夹“相册”已存在。",
        );
        assert!(Path::new(library_model.root_path()).join("旅行").is_dir());
    }

    #[test]
    fn rename_folder_rejects_invalid_names() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/a.jpg", "content");
        store
            .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
            .unwrap();

        for name in ["", "   ", ".", "..", "a\\b", "a/b", "a:b", "末尾."] {
            assert_invalid(rename_folder(
                &library_model,
                store.as_ref(),
                "旅行",
                name,
                &cancel,
            ));
            assert!(Path::new(library_model.root_path()).join("旅行").is_dir());
            assert_eq!(
                store.query_media(&MediaQuery::default()).unwrap()[0].stored_path,
                join_path(&["旅行", "a.jpg"])
            );
        }
    }

    #[test]
    fn rename_folder_rejects_the_library_root_and_folders_outside_the_library() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        for folder in ["", "   ", ".", "..", Library::DATA_DIRECTORY_NAME] {
            assert_invalid(rename_folder(
                &library_model,
                store.as_ref(),
                folder,
                "重命名",
                &cancel,
            ));
        }
    }

    #[test]
    fn rename_folder_reports_missing_folders() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        assert!(matches!(
            rename_folder(&library_model, store.as_ref(), "旅行", "相册", &cancel),
            Err(Error::NotFound(message)) if message == "文件夹“旅行”不存在。"
        ));
    }

    #[test]
    fn rename_folder_rolls_the_folder_back_when_the_records_cannot_be_updated() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        // 目标文件夹只存在于数据库中，因此磁盘上的文件夹可以重命名，但它新记录的
        // 唯一路径已经被占用。
        let source = create_file(&workspace, "Library/旅行/a.jpg", "moving");
        let inserted = store
            .add_media(&[
                library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["相册", "a.jpg"]), "a.jpg"),
            ])
            .unwrap();

        assert_other_contains(
            rename_folder(&library_model, store.as_ref(), "旅行", "相册", &cancel),
            "记录更新失败",
        );
        let root = Path::new(library_model.root_path());
        assert!(source.is_file());
        assert!(!root.join("相册").exists());

        let records = store.query_media(&MediaQuery::default()).unwrap();
        let record = records
            .iter()
            .find(|record| record.id == inserted[0].id)
            .unwrap();
        assert_eq!(record.stored_path, join_path(&["旅行", "a.jpg"]));
    }

    #[test]
    fn rename_folder_updates_only_the_selected_nested_subtree() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/2024/a.jpg", "a");
        create_file(&workspace, "Library/旅行/2024x/b.jpg", "b");
        store
            .add_media(&[
                library_record(&join_path(&["旅行", "2024", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["旅行", "2024x", "b.jpg"]), "b.jpg"),
            ])
            .unwrap();

        let renamed = rename_folder(
            &library_model,
            store.as_ref(),
            &join_path(&["旅行", "2024"]),
            "2025",
            &cancel,
        )
        .unwrap();

        assert_eq!(renamed, join_path(&["旅行", "2025"]));
        let records = store.query_media(&MediaQuery::default()).unwrap();
        let nested = records
            .iter()
            .find(|record| record.file_name == "a.jpg")
            .unwrap();
        assert_eq!(nested.stored_path, join_path(&["旅行", "2025", "a.jpg"]));
        let sibling = records
            .iter()
            .find(|record| record.file_name == "b.jpg")
            .unwrap();
        assert_eq!(sibling.stored_path, join_path(&["旅行", "2024x", "b.jpg"]));
    }

    #[test]
    fn rename_folder_checks_cancellation_before_validation() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();
        cancel.cancel();

        assert!(matches!(
            rename_folder(&library_model, store.as_ref(), "", "", &cancel),
            Err(Error::Cancelled)
        ));
    }

    #[test]
    fn rename_folder_clears_its_journal_after_success_and_after_rollback() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();
        let journal = pending_rename_path(&library_model);

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        // 目标文件夹“相册”只存在于数据库中：磁盘上可以改名，但记录的新路径已被占用。
        store
            .add_media(&[
                library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["相册", "a.jpg"]), "a.jpg"),
            ])
            .unwrap();

        rename_folder(&library_model, store.as_ref(), "旅行", "照片", &cancel).unwrap();
        assert!(!journal.exists());

        // 记录改写失败并恢复原名之后同样不留日志。
        assert_other_contains(
            rename_folder(&library_model, store.as_ref(), "照片", "相册", &cancel),
            "记录更新失败",
        );
        assert!(!journal.exists());
        assert!(!recover_pending_folder_renames(&library_model, store.as_ref()).unwrap());
    }

    /// 模拟“磁盘已改名、记录未改写”时留下的日志。
    fn write_journal(
        library: &Library,
        old_folder: &str,
        new_folder: &str,
        phase: FolderRenamePhase,
    ) {
        write_pending_rename(
            library,
            &PendingFolderRename {
                old_folder: old_folder.to_string(),
                new_folder: new_folder.to_string(),
                phase,
                temporary_folder: None,
            },
        )
        .unwrap();
    }

    #[test]
    fn pending_folder_rename_is_recovered_when_the_disk_rename_completed() {
        for phase in [FolderRenamePhase::Prepared, FolderRenamePhase::Renamed] {
            let workspace = tempfile::tempdir().unwrap();
            let library_model = create_test_library(&workspace);
            let store = open_test_store(&library_model);

            create_file(&workspace, "Library/旅行/2024/a.jpg", "a");
            store
                .add_media(&[library_record(
                    &join_path(&["旅行", "2024", "a.jpg"]),
                    "a.jpg",
                )])
                .unwrap();

            // 磁盘改名已完成，记录仍指向旧名。
            let root = Path::new(library_model.root_path());
            fs::rename(root.join("旅行"), root.join("相册")).unwrap();
            write_journal(&library_model, "旅行", "相册", phase);

            assert!(recover_pending_folder_renames(&library_model, store.as_ref()).unwrap());
            assert!(!pending_rename_path(&library_model).exists());

            let records = store.query_media(&MediaQuery::default()).unwrap();
            assert_eq!(
                records[0].stored_path,
                join_path(&["相册", "2024", "a.jpg"])
            );
            assert_eq!(records[0].folder, join_path(&["相册", "2024"]));
        }
    }

    #[test]
    fn pending_folder_rename_is_recovered_after_a_case_only_rename() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);

        create_file(&workspace, "Library/travel/a.jpg", "a");
        store
            .add_media(&[library_record(&join_path(&["travel", "a.jpg"]), "a.jpg")])
            .unwrap();

        let root = Path::new(library_model.root_path());
        move_directory(&root.join("travel"), &root.join("Travel")).unwrap();
        write_journal(
            &library_model,
            "travel",
            "Travel",
            FolderRenamePhase::Prepared,
        );

        assert!(recover_pending_folder_renames(&library_model, store.as_ref()).unwrap());
        let records = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(records[0].stored_path, join_path(&["Travel", "a.jpg"]));
    }

    #[test]
    fn pending_folder_rename_in_renamed_phase_survives_a_recreated_old_folder() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        store
            .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
            .unwrap();

        let root = Path::new(library_model.root_path());
        fs::rename(root.join("旅行"), root.join("相册")).unwrap();
        // 改名之后别处又建了一个同名文件夹：日志已进入“已改名”阶段，记录仍应改写。
        fs::create_dir(root.join("旅行")).unwrap();
        write_journal(&library_model, "旅行", "相册", FolderRenamePhase::Renamed);

        assert!(recover_pending_folder_renames(&library_model, store.as_ref()).unwrap());
        let records = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(records[0].stored_path, join_path(&["相册", "a.jpg"]));
    }

    #[test]
    fn pending_folder_rename_is_dropped_when_the_disk_rename_did_not_happen() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        store
            .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
            .unwrap();

        // 日志刚写好就崩溃：磁盘上仍是旧名，记录无需改动。
        write_journal(&library_model, "旅行", "相册", FolderRenamePhase::Prepared);

        assert!(!recover_pending_folder_renames(&library_model, store.as_ref()).unwrap());
        assert!(!pending_rename_path(&library_model).exists());
        let records = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(records[0].stored_path, join_path(&["旅行", "a.jpg"]));
    }

    #[test]
    fn tampered_pending_folder_rename_is_dropped_without_touching_records() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        store
            .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
            .unwrap();

        for (old_folder, new_folder) in [
            (r"C:\Windows", "相册"),
            ("旅行", r"..\..\outside"),
            ("旅行", ".frameshelf"),
            ("旅行", "旅行"),
        ] {
            write_journal(
                &library_model,
                old_folder,
                new_folder,
                FolderRenamePhase::Renamed,
            );
            assert!(!recover_pending_folder_renames(&library_model, store.as_ref()).unwrap());
            assert!(!pending_rename_path(&library_model).exists());
        }

        let records = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(records[0].stored_path, join_path(&["旅行", "a.jpg"]));
    }

    #[test]
    fn delete_folder_removes_the_folder_its_contents_and_the_records() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        create_file(&workspace, "Library/旅行/2024/b.jpg", "b");
        create_file(&workspace, "Library/旅行/2024/笔记.txt", "not imported");
        create_file(&workspace, "Library/旅行2/c.jpg", "c");
        let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");

        let inserted = store
            .add_media(&[
                library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["旅行", "2024", "b.jpg"]), "b.jpg"),
                library_record(&join_path(&["旅行", "2024", "gone.jpg"]), "gone.jpg"),
                library_record(&join_path(&["旅行2", "c.jpg"]), "c.jpg"),
                referenced_record(&referenced_path),
            ])
            .unwrap();

        let removed_thumbnail = create_file(
            &workspace,
            &format!(
                "Library/{}/{}/{}.jpg",
                Library::DATA_DIRECTORY_NAME,
                Library::THUMBNAIL_DIRECTORY_NAME,
                inserted[0].id
            ),
            "thumbnail",
        );
        let kept_thumbnail = create_file(
            &workspace,
            &format!(
                "Library/{}/{}/{}.jpg",
                Library::DATA_DIRECTORY_NAME,
                Library::THUMBNAIL_DIRECTORY_NAME,
                inserted[3].id
            ),
            "thumbnail",
        );

        let recycle_bin = RecordingRecycleBin::new();
        let removed_count = delete_folder(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            "旅行",
            &cancel,
        )
        .unwrap();

        assert_eq!(removed_count, 3);
        assert_eq!(
            recycle_bin.folders(),
            vec![Path::new(library_model.root_path()).join("旅行")]
        );

        // 该文件夹及其中的一切都不在了，包括从未导入过的文件。
        let root = Path::new(library_model.root_path());
        assert!(!root.join("旅行").exists());
        assert!(root.join("旅行2").join("c.jpg").is_file());
        assert!(referenced_path.is_file());
        assert!(!removed_thumbnail.exists());
        assert!(kept_thumbnail.is_file());

        let remaining = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(remaining.len(), 2);
        let paths: Vec<&str> = remaining
            .iter()
            .map(|record| record.stored_path.as_str())
            .collect();
        let c_path = join_path(&["旅行2", "c.jpg"]);
        let ref_path = referenced_path.to_string_lossy().into_owned();
        assert!(paths.contains(&c_path.as_str()));
        assert!(paths.contains(&ref_path.as_str()));
    }

    #[test]
    fn delete_folder_keeps_the_records_when_the_folder_cannot_be_deleted() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        store
            .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
            .unwrap();

        let recycle_bin = RecordingRecycleBin::failing("文件正被占用。");

        assert_other_contains(
            delete_folder(
                &library_model,
                store.as_ref(),
                &recycle_bin,
                "旅行",
                &cancel,
            ),
            "文件正被占用。",
        );
        assert!(Path::new(library_model.root_path()).join("旅行").is_dir());
        assert_eq!(store.query_media(&MediaQuery::default()).unwrap().len(), 1);
    }

    #[test]
    fn delete_folder_rejects_the_library_root_and_folders_outside_the_library() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();
        let recycle_bin = RecordingRecycleBin::new();

        for folder in ["", "   ", ".", "..", Library::DATA_DIRECTORY_NAME] {
            assert_invalid(delete_folder(
                &library_model,
                store.as_ref(),
                &recycle_bin,
                folder,
                &cancel,
            ));
        }

        assert!(recycle_bin.folders().is_empty());
        let root = Path::new(library_model.root_path());
        assert!(root.is_dir());
        assert!(library_model.data_directory().is_dir());
    }

    #[test]
    fn delete_folder_removes_the_records_when_the_folder_is_already_gone() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        // 「旅行」被手动移出了资源库：它的记录仍在，但文件夹已经不存在了。
        create_file(&workspace, "Library/旅行2/c.jpg", "c");
        let inserted = store
            .add_media(&[
                library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["旅行", "2024", "b.jpg"]), "b.jpg"),
                library_record(&join_path(&["旅行2", "c.jpg"]), "c.jpg"),
            ])
            .unwrap();

        let removed_thumbnail = create_file(
            &workspace,
            &format!(
                "Library/{}/{}/{}.jpg",
                Library::DATA_DIRECTORY_NAME,
                Library::THUMBNAIL_DIRECTORY_NAME,
                inserted[0].id
            ),
            "thumbnail",
        );
        let kept_thumbnail = create_file(
            &workspace,
            &format!(
                "Library/{}/{}/{}.jpg",
                Library::DATA_DIRECTORY_NAME,
                Library::THUMBNAIL_DIRECTORY_NAME,
                inserted[2].id
            ),
            "thumbnail",
        );

        let recycle_bin = RecordingRecycleBin::new();
        let removed_count = delete_folder(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            "旅行",
            &cancel,
        )
        .unwrap();

        // 磁盘上已无内容可送往回收站，但记录和缩略图都已被清除。
        assert_eq!(removed_count, 2);
        assert!(recycle_bin.folders().is_empty());
        assert!(!removed_thumbnail.exists());
        assert!(kept_thumbnail.is_file());

        let remaining = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].stored_path, join_path(&["旅行2", "c.jpg"]));
    }

    #[test]
    fn delete_folder_checks_cancellation_before_recycling() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();
        cancel.cancel();

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        store
            .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
            .unwrap();

        let recycle_bin = RecordingRecycleBin::new();
        assert!(matches!(
            delete_folder(
                &library_model,
                store.as_ref(),
                &recycle_bin,
                "旅行",
                &cancel,
            ),
            Err(Error::Cancelled)
        ));
        assert!(recycle_bin.folders().is_empty());
        assert!(Path::new(library_model.root_path()).join("旅行").is_dir());
        assert_eq!(store.query_media(&MediaQuery::default()).unwrap().len(), 1);
    }

    #[test]
    fn delete_nested_folder_cascades_only_inside_it() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        create_file(&workspace, "Library/旅行/2024/b.jpg", "b");
        store
            .add_media(&[
                library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["旅行", "2024", "b.jpg"]), "b.jpg"),
            ])
            .unwrap();

        let recycle_bin = RecordingRecycleBin::new();
        let removed_count = delete_folder(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            &join_path(&["旅行", "2024"]),
            &cancel,
        )
        .unwrap();

        assert_eq!(removed_count, 1);
        let root = Path::new(library_model.root_path());
        assert!(root.join("旅行").join("a.jpg").is_file());
        assert!(!root.join("旅行").join("2024").exists());
        let remaining = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].file_name, "a.jpg");
    }

    #[test]
    fn delete_folder_wraps_cancelled_recycle_bin() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        let recycle_bin = RecordingRecycleBin::cancelled();

        assert!(matches!(
            delete_folder(
                &library_model,
                store.as_ref(),
                &recycle_bin,
                "旅行",
                &cancel,
            ),
            Err(Error::Cancelled)
        ));
    }

    #[test]
    fn delete_media_files_removes_library_files_and_treats_missing_ones_as_removed() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let present = create_file(&workspace, "Library/旅行/a.jpg", "a");
        let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");

        let records = store
            .add_media(&[
                library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["旅行", "gone.jpg"]), "gone.jpg"),
                referenced_record(&referenced_path),
                referenced_record(&workspace.path().join("外部").join("gone.jpg")),
            ])
            .unwrap();

        let recycle_bin = RecordingRecycleBin::new();
        let result = delete_media_files(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            &records,
            None,
            &cancel,
        )
        .unwrap();

        // 每条记录都可以移除：存在的文件被删除，缺失的文件本就不在，而外部引用的
        // 文件永远不会被触碰。
        let mut expected_ids: Vec<i64> = records.iter().map(|record| record.id).collect();
        expected_ids.sort_unstable();
        let mut actual_ids = result.removable_ids.clone();
        actual_ids.sort_unstable();
        assert_eq!(actual_ids, expected_ids);
        assert!(result.failures.is_empty());
        assert_eq!(recycle_bin.files(), vec![present.clone()]);
        assert!(!present.exists());
        assert!(referenced_path.is_file());

        // 按任务要求，函数已经删除可移除 id 的记录；再次删除是幂等的。
        assert!(
            store
                .query_media(&MediaQuery::default())
                .unwrap()
                .is_empty()
        );
        store.remove_media(&result.removable_ids).unwrap();
        assert!(
            store
                .query_media(&MediaQuery::default())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn delete_media_files_keeps_the_record_when_the_file_cannot_be_deleted() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        let records = store
            .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
            .unwrap();

        let recycle_bin = RecordingRecycleBin::failing("文件正被占用。");
        let result = delete_media_files(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            &records,
            None,
            &cancel,
        )
        .unwrap();

        assert!(result.removable_ids.is_empty());
        assert_eq!(result.failures, vec!["a.jpg：文件正被占用。"]);
        assert!(
            Path::new(library_model.root_path())
                .join("旅行")
                .join("a.jpg")
                .is_file()
        );
        assert_eq!(store.query_media(&MediaQuery::default()).unwrap().len(), 1);
    }

    #[test]
    fn delete_media_files_treats_a_file_that_disappeared_before_deletion_as_removed() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        let records = store
            .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
            .unwrap();

        let recycle_bin = RecordingRecycleBin::missing();
        let result = delete_media_files(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            &records,
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.removable_ids, vec![records[0].id]);
        assert!(result.failures.is_empty());
        assert!(
            store
                .query_media(&MediaQuery::default())
                .unwrap()
                .is_empty()
        );

        let workspace_io = tempfile::tempdir().unwrap();
        let library_io = create_test_library(&workspace_io);
        let store_io = open_test_store(&library_io);
        create_file(&workspace_io, "Library/旅行/a.jpg", "a");
        let records_io = store_io
            .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
            .unwrap();
        let result_io = delete_media_files(
            &library_io,
            store_io.as_ref(),
            &RecordingRecycleBin::missing_io(),
            &records_io,
            None,
            &cancel,
        )
        .unwrap();
        assert_eq!(result_io.removable_ids, vec![records_io[0].id]);
        assert!(result_io.failures.is_empty());
    }

    #[test]
    fn delete_media_files_reports_progress_for_every_record() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        create_file(&workspace, "Library/旅行/gone.jpg", "gone");
        let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");

        let records = store
            .add_media(&[
                library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["旅行", "missing.jpg"]), "missing.jpg"),
                referenced_record(&referenced_path),
            ])
            .unwrap();

        let recycle_bin = RecordingRecycleBin::new();
        let (result, values) = run_with_progress(|progress| {
            delete_media_files(
                &library_model,
                store.as_ref(),
                &recycle_bin,
                &records,
                Some(progress),
                &cancel,
            )
            .unwrap()
        });

        assert_eq!(result.removable_ids.len(), 3);
        // 第一个文件之前报告一次，之后每条记录报告一次，包括缺失的资源库文件
        // 和从未被触碰的外部引用文件。
        assert_eq!(
            values,
            vec![
                MediaOperationProgress::new(3, 0),
                MediaOperationProgress::new(3, 1),
                MediaOperationProgress::new(3, 2),
                MediaOperationProgress::new(3, 3),
            ]
        );
    }

    #[test]
    fn delete_media_files_progress_includes_failed_records_and_respects_cancel() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/旅行/a.jpg", "a");
        create_file(&workspace, "Library/旅行/b.jpg", "b");
        let records = store
            .add_media(&[
                library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["旅行", "b.jpg"]), "b.jpg"),
            ])
            .unwrap();

        let recycle_bin = RecordingRecycleBin::failing("文件正被占用。");
        let (result, values) = run_with_progress(|progress| {
            delete_media_files(
                &library_model,
                store.as_ref(),
                &recycle_bin,
                &records,
                Some(progress),
                &cancel,
            )
            .unwrap()
        });

        assert!(result.removable_ids.is_empty());
        assert_eq!(result.failures.len(), 2);
        assert_eq!(
            values,
            vec![
                MediaOperationProgress::new(2, 0),
                MediaOperationProgress::new(2, 1),
                MediaOperationProgress::new(2, 2),
            ]
        );
        assert_eq!(store.query_media(&MediaQuery::default()).unwrap().len(), 2);

        let cancelled = CancelToken::new();
        cancelled.cancel();
        let (result, values) = run_with_progress(|progress| {
            delete_media_files(
                &library_model,
                store.as_ref(),
                &RecordingRecycleBin::new(),
                &records,
                Some(progress),
                &cancelled,
            )
        });
        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(values.is_empty());
    }

    #[test]
    fn rename_batch_names_the_files_in_order_and_updates_the_records() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let first = create_file(&workspace, "Library/照片/a.jpg", "a");
        let second = create_file(&workspace, "Library/照片/b.jpg", "b");
        let third = create_file(&workspace, "Library/照片/c.jpg", "c");

        let records = store
            .add_media(&[
                library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["照片", "b.jpg"]), "b.jpg"),
                library_record(&join_path(&["照片", "c.jpg"]), "c.jpg"),
            ])
            .unwrap();

        let (result, values) = run_with_progress(|progress| {
            rename_media_batch(
                &library_model,
                store.as_ref(),
                &records,
                "  假期  ",
                Some(progress),
                &cancel,
            )
            .unwrap()
        });

        assert_eq!(result.renamed_count, 3);
        assert_eq!(result.skipped_count, 0);
        assert_eq!(result.failed_count, 0);
        assert!(result.errors.is_empty());

        let folder = Path::new(library_model.root_path()).join("照片");
        assert!(!first.exists());
        assert!(!second.exists());
        assert!(!third.exists());
        assert_eq!(
            fs::read_to_string(folder.join("假期 (1).jpg")).unwrap(),
            "a"
        );
        assert_eq!(
            fs::read_to_string(folder.join("假期 (2).jpg")).unwrap(),
            "b"
        );
        assert_eq!(
            fs::read_to_string(folder.join("假期 (3).jpg")).unwrap(),
            "c"
        );

        let stored: HashMap<i64, MediaRecord> = store
            .query_media(&MediaQuery::default())
            .unwrap()
            .into_iter()
            .map(|record| (record.id, record))
            .collect();

        assert_eq!(stored[&records[0].id].file_name, "假期 (1).jpg");
        assert_eq!(stored[&records[1].id].file_name, "假期 (2).jpg");
        assert_eq!(stored[&records[2].id].file_name, "假期 (3).jpg");
        assert!(stored.values().all(|record| record.folder == "照片"));
        assert_eq!(
            values,
            vec![
                MediaOperationProgress::new(3, 0),
                MediaOperationProgress::new(3, 1),
                MediaOperationProgress::new(3, 2),
                MediaOperationProgress::new(3, 3),
            ]
        );
    }

    #[test]
    fn rename_batch_skips_referenced_files() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/照片/a.jpg", "a");
        create_file(&workspace, "Library/照片/b.jpg", "b");
        let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");

        let records = store
            .add_media(&[
                library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
                referenced_record(&referenced_path),
                library_record(&join_path(&["照片", "b.jpg"]), "b.jpg"),
            ])
            .unwrap();

        let result = rename_media_batch(
            &library_model,
            store.as_ref(),
            &records,
            "假期",
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.renamed_count, 2);
        assert_eq!(result.skipped_count, 1);
        assert_eq!(result.failed_count, 0);
        assert!(referenced_path.is_file());

        let folder = Path::new(library_model.root_path()).join("照片");
        assert!(folder.join("假期 (1).jpg").is_file());
        assert!(folder.join("假期 (2).jpg").is_file());

        let referenced = store
            .query_media(&MediaQuery::default())
            .unwrap()
            .into_iter()
            .find(|record| record.id == records[1].id)
            .unwrap();
        assert_eq!(
            referenced.stored_path,
            referenced_path.to_string_lossy().into_owned()
        );
    }

    #[test]
    fn rename_batch_reports_missing_files_without_renumbering_the_rest() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/照片/a.jpg", "a");
        create_file(&workspace, "Library/照片/b.jpg", "b");

        let records = store
            .add_media(&[
                library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["照片", "gone.jpg"]), "gone.jpg"),
                library_record(&join_path(&["照片", "b.jpg"]), "b.jpg"),
            ])
            .unwrap();

        let result = rename_media_batch(
            &library_model,
            store.as_ref(),
            &records,
            "假期",
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.renamed_count, 2);
        assert_eq!(result.failed_count, 1);
        assert_eq!(result.errors.len(), 1);
        assert!(result.errors[0].contains("gone.jpg"));

        // 缺失的文件不占用编号：其余文件的编号保持连续。
        let folder = Path::new(library_model.root_path()).join("照片");
        assert!(folder.join("假期 (1).jpg").is_file());
        assert!(folder.join("假期 (2).jpg").is_file());
    }

    #[test]
    fn rename_batch_skips_names_that_are_already_in_use() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/照片/a.jpg", "a");
        create_file(&workspace, "Library/照片/b.jpg", "b");
        let existing = create_file(&workspace, "Library/照片/假期 (1).jpg", "existing");

        let records = store
            .add_media(&[
                library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["照片", "b.jpg"]), "b.jpg"),
            ])
            .unwrap();

        let result = rename_media_batch(
            &library_model,
            store.as_ref(),
            &records,
            "假期",
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.renamed_count, 2);

        let folder = Path::new(library_model.root_path()).join("照片");
        assert_eq!(fs::read_to_string(&existing).unwrap(), "existing");
        assert_eq!(
            fs::read_to_string(folder.join("假期 (2).jpg")).unwrap(),
            "a"
        );
        assert_eq!(
            fs::read_to_string(folder.join("假期 (3).jpg")).unwrap(),
            "b"
        );
    }

    #[test]
    fn rename_batch_skips_the_names_of_files_that_are_still_waiting() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/照片/a (1).jpg", "one");
        create_file(&workspace, "Library/照片/a (2).jpg", "two");

        let records = store
            .add_media(&[
                library_record(&join_path(&["照片", "a (1).jpg"]), "a (1).jpg"),
                library_record(&join_path(&["照片", "a (2).jpg"]), "a (2).jpg"),
            ])
            .unwrap();

        // 按显示顺序，两个文件正好想要对方的名字。仍被尚未重命名的文件占用的名字
        // 会被跳过，因此两个文件都不会被覆盖，也不会出现两条记录短暂共用同一个路径。
        let result = rename_media_batch(
            &library_model,
            store.as_ref(),
            &[records[1].clone(), records[0].clone()],
            "a (1)",
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.renamed_count, 2);
        assert_eq!(result.failed_count, 0);
        assert!(result.errors.is_empty());

        let folder = Path::new(library_model.root_path()).join("照片");
        assert_eq!(fs::read_to_string(folder.join("a (3).jpg")).unwrap(), "two");
        assert_eq!(fs::read_to_string(folder.join("a (4).jpg")).unwrap(), "one");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);

        let renamed: HashMap<i64, MediaRecord> = store
            .query_media(&MediaQuery::default())
            .unwrap()
            .into_iter()
            .map(|record| (record.id, record))
            .collect();
        assert_eq!(renamed[&records[1].id].file_name, "a (3).jpg");
        assert_eq!(renamed[&records[0].id].file_name, "a (4).jpg");
    }

    #[test]
    fn rename_batch_rejects_invalid_names_before_touching_the_files() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let first = create_file(&workspace, "Library/照片/a.jpg", "a");
        let second = create_file(&workspace, "Library/照片/b.jpg", "b");

        let records = store
            .add_media(&[
                library_record(&join_path(&["照片", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["照片", "b.jpg"]), "b.jpg"),
            ])
            .unwrap();

        for name in ["", "   ", "a\\b", "a/b", "a:b", "..", "末尾.", "CON"] {
            assert_invalid(rename_media_batch(
                &library_model,
                store.as_ref(),
                &records,
                name,
                None,
                &cancel,
            ));
            assert!(first.is_file());
            assert!(second.is_file());

            let mut stored: Vec<String> = store
                .query_media(&MediaQuery::default())
                .unwrap()
                .into_iter()
                .map(|record| record.file_name)
                .collect();
            stored.sort();
            assert_eq!(stored, vec!["a.jpg".to_string(), "b.jpg".to_string()]);
        }
    }

    #[test]
    fn rename_batch_numbers_across_folders_and_validates_generated_names() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        create_file(&workspace, "Library/A/a.jpg", "a");
        create_file(&workspace, "Library/B/b.jpg", "b");
        let records = store
            .add_media(&[
                library_record(&join_path(&["A", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["B", "b.jpg"]), "b.jpg"),
            ])
            .unwrap();

        let result = rename_media_batch(
            &library_model,
            store.as_ref(),
            &records,
            "假期",
            None,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.renamed_count, 2);
        let root = Path::new(library_model.root_path());
        assert_eq!(
            fs::read_to_string(root.join("A").join("假期 (1).jpg")).unwrap(),
            "a"
        );
        assert_eq!(
            fs::read_to_string(root.join("B").join("假期 (2).jpg")).unwrap(),
            "b"
        );

        let too_long = "a".repeat(251);
        let source_a = root.join("A").join("假期 (1).jpg");
        let source_b = root.join("B").join("假期 (2).jpg");
        let updated = store.query_media(&MediaQuery::default()).unwrap();
        let result = rename_media_batch(
            &library_model,
            store.as_ref(),
            &updated,
            &too_long,
            None,
            &cancel,
        );
        assert_invalid(result);
        assert!(source_a.is_file());
        assert!(source_b.is_file());
        assert!(fs::read_dir(root.join("A")).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("aaaa")
        }));
    }

    #[test]
    fn rename_batch_with_only_referenced_files_returns_skipped_counts() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let referenced_path = create_file(&workspace, "外部/ref.jpg", "referenced");
        let records = store
            .add_media(&[referenced_record(&referenced_path)])
            .unwrap();

        let (result, values) = run_with_progress(|progress| {
            rename_media_batch(
                &library_model,
                store.as_ref(),
                &records,
                "假期",
                Some(progress),
                &cancel,
            )
            .unwrap()
        });

        assert_eq!(result.renamed_count, 0);
        assert_eq!(result.skipped_count, 1);
        assert_eq!(result.failed_count, 0);
        assert!(result.errors.is_empty());
        assert_eq!(
            values,
            vec![
                MediaOperationProgress::new(1, 0),
                MediaOperationProgress::new(1, 1),
            ]
        );
    }

    #[test]
    fn rename_batch_checks_cancellation_before_progress() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();
        cancel.cancel();

        let records = store
            .add_media(&[library_record("a.jpg", "a.jpg")])
            .unwrap();
        let (result, values) = run_with_progress(|progress| {
            rename_media_batch(
                &library_model,
                store.as_ref(),
                &records,
                "b",
                Some(progress),
                &cancel,
            )
        });

        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(values.is_empty());
    }

    #[test]
    fn find_missing_media_reports_progress_like_browse_view() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        // 两条记录对应的文件不在磁盘上：检查时应当报告进度并返回它们。
        let inserted = store
            .add_media(&[
                library_record("a.jpg", "a.jpg"),
                library_record("b.jpg", "b.jpg"),
            ])
            .unwrap();

        let (missing, reports) = run_with_progress(|progress| {
            find_missing_media(&library_model, store.as_ref(), Some(progress), &cancel).unwrap()
        });

        // 第一块之前报告一次，之后报告一次；总数是待检查的文件数。
        assert_eq!(
            reports,
            vec![
                MediaOperationProgress::new(2, 0),
                MediaOperationProgress::new(2, 2),
            ]
        );
        let mut missing_ids: Vec<i64> = missing.iter().map(|record| record.id).collect();
        missing_ids.sort_unstable();
        let mut expected_ids: Vec<i64> = inserted.iter().map(|record| record.id).collect();
        expected_ids.sort_unstable();
        assert_eq!(missing_ids, expected_ids);
    }

    #[test]
    fn find_missing_media_uses_chunks_of_48_and_reports_only_missing_records() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let mut records = Vec::new();
        let mut expected_missing_names = Vec::new();

        for index in 0..50 {
            let file_name = format!("f{index:02}.jpg");
            let stored_path = file_name.clone();

            if index % 2 == 0 {
                create_file(&workspace, &format!("Library/{file_name}"), "present");
            } else {
                expected_missing_names.push(file_name.clone());
            }

            records.push(library_record(&stored_path, &file_name));
        }

        create_file(&workspace, "外部/present.jpg", "present");
        records.push(referenced_record(
            &workspace.path().join("外部").join("present.jpg"),
        ));
        records.push(referenced_record(
            &workspace.path().join("外部").join("gone.jpg"),
        ));
        expected_missing_names.push("gone.jpg".to_string());

        store.add_media(&records).unwrap();

        let (missing, reports) = run_with_progress(|progress| {
            find_missing_media(&library_model, store.as_ref(), Some(progress), &cancel).unwrap()
        });

        let mut missing_names: Vec<String> = missing
            .iter()
            .map(|record| record.file_name.clone())
            .collect();
        missing_names.sort();
        expected_missing_names.sort();
        assert_eq!(missing_names, expected_missing_names);

        // 共 52 条记录：初始报告一次，第一块 48 条后报告一次，第二块 4 条后报告一次。
        assert_eq!(
            reports,
            vec![
                MediaOperationProgress::new(52, 0),
                MediaOperationProgress::new(52, 48),
                MediaOperationProgress::new(52, 52),
            ]
        );
    }

    #[test]
    fn find_missing_media_returns_no_progress_for_empty_library_and_respects_cancel() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let (missing, reports) = run_with_progress(|progress| {
            find_missing_media(&library_model, store.as_ref(), Some(progress), &cancel).unwrap()
        });
        assert!(missing.is_empty());
        assert!(reports.is_empty());

        store
            .add_media(&[
                library_record("a.jpg", "a.jpg"),
                library_record("b.jpg", "b.jpg"),
            ])
            .unwrap();
        cancel.cancel();

        let (result, reports) = run_with_progress(|progress| {
            find_missing_media(&library_model, store.as_ref(), Some(progress), &cancel)
        });
        assert!(matches!(result, Err(Error::Cancelled)));
        assert_eq!(reports, vec![MediaOperationProgress::new(2, 0)]);
    }

    #[test]
    fn find_missing_media_stops_between_chunks_when_progress_cancels() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let records: Vec<MediaRecord> = (0..50)
            .map(|index| library_record(&format!("f{index:02}.jpg"), &format!("f{index:02}.jpg")))
            .collect();
        store.add_media(&records).unwrap();

        let values = RefCell::new(Vec::new());
        let reporter_token = cancel.clone();
        let sink = |progress: MediaOperationProgress| {
            values.borrow_mut().push(progress.clone());

            if progress.completed == 0 {
                reporter_token.cancel();
            }
        };

        let result = find_missing_media(&library_model, store.as_ref(), Some(&sink), &cancel);

        assert!(matches!(result, Err(Error::Cancelled)));
        assert_eq!(
            values.into_inner(),
            vec![MediaOperationProgress::new(50, 0)]
        );
    }

    #[test]
    fn folder_order_pin_and_rename_preserve_position() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let root = Path::new(library_model.root_path());
        fs::create_dir_all(root.join("照片")).unwrap();
        fs::create_dir_all(root.join("旅行")).unwrap();
        fs::create_dir_all(root.join("相册")).unwrap();
        create_file(&workspace, "Library/照片/a.jpg", "a");
        let inserted = store
            .add_media(&[library_record(&join_path(&["照片", "a.jpg"]), "a.jpg")])
            .unwrap();

        let initial = store.get_folder_order().unwrap();
        assert_eq!(initial.mode, FolderSortMode::Name);
        assert!(initial.folders.is_empty());

        let pinned = pin_first(&initial.folders, "照片").unwrap();
        let pinned = pin_first(&pinned, "旅行").unwrap();
        assert_eq!(pinned, vec!["旅行".to_string(), "照片".to_string()]);

        store
            .save_folder_order(&FolderOrderState {
                mode: FolderSortMode::Manual,
                folders: pinned,
            })
            .unwrap();

        let renamed =
            rename_folder(&library_model, store.as_ref(), "照片", "新照片", &cancel).unwrap();
        assert_eq!(renamed, "新照片");
        assert_eq!(
            store.query_media(&MediaQuery::default()).unwrap()[0].stored_path,
            join_path(&["新照片", "a.jpg"])
        );

        let state = store.get_folder_order().unwrap();
        let updated = rename_in_order(&state.folders, "照片", &renamed).unwrap();
        store
            .save_folder_order(&FolderOrderState {
                mode: state.mode,
                folders: updated,
            })
            .unwrap();

        let after = store.get_folder_order().unwrap();
        assert_eq!(after.mode, FolderSortMode::Manual);
        assert_eq!(
            after.folders,
            vec!["旅行".to_string(), "新照片".to_string()]
        );
        assert_eq!(inserted.len(), 1);
    }

    #[test]
    fn folder_order_delete_removes_entry_and_preserves_others() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);
        let cancel = CancelToken::new();

        let root = Path::new(library_model.root_path());
        fs::create_dir_all(root.join("照片")).unwrap();
        create_file(&workspace, "Library/旅行/a.jpg", "a");
        store
            .add_media(&[library_record(&join_path(&["旅行", "a.jpg"]), "a.jpg")])
            .unwrap();

        store
            .save_folder_order(&FolderOrderState {
                mode: FolderSortMode::Manual,
                folders: vec!["旅行".to_string(), "照片".to_string()],
            })
            .unwrap();

        let recycle_bin = RecordingRecycleBin::new();
        delete_folder(
            &library_model,
            store.as_ref(),
            &recycle_bin,
            "旅行",
            &cancel,
        )
        .unwrap();

        let state = store.get_folder_order().unwrap();
        let updated = remove_from_order(&state.folders, "旅行").unwrap();
        store
            .save_folder_order(&FolderOrderState {
                mode: state.mode,
                folders: updated,
            })
            .unwrap();

        let after = store.get_folder_order().unwrap();
        assert_eq!(after.mode, FolderSortMode::Manual);
        assert_eq!(after.folders, vec!["照片".to_string()]);
    }

    #[test]
    fn pending_delete_recovery_removes_only_records_whose_files_are_gone() {
        let workspace = tempfile::tempdir().unwrap();
        let library_model = create_test_library(&workspace);
        let store = open_test_store(&library_model);

        create_file(&workspace, "Library/gone/a.jpg", "a");
        create_file(&workspace, "Library/still/keep.jpg", "keep");
        let inserted = store
            .add_media(&[
                library_record(&join_path(&["gone", "a.jpg"]), "a.jpg"),
                library_record(&join_path(&["still", "keep.jpg"]), "keep.jpg"),
            ])
            .unwrap();

        // gone 目录已进回收站（磁盘消失），still 仍在磁盘上。
        fs::remove_dir_all(Path::new(library_model.root_path()).join("gone")).unwrap();
        let journal_path = library_model
            .data_directory()
            .join("pending-delete-test.jsonl");
        let entries = [
            PendingDeleteEntry::Folder {
                folder: "gone".to_string(),
            },
            PendingDeleteEntry::Media {
                id: inserted[1].id,
                stored_path: join_path(&["still", "keep.jpg"]),
            },
        ];
        let text = entries
            .iter()
            .map(|entry| serde_json::to_string(entry).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&journal_path, format!("{text}\n")).unwrap();

        let errors = recover_pending_deletes(&library_model, store.as_ref());
        assert!(errors.is_empty(), "{errors:?}");
        let remaining = store.query_media(&MediaQuery::default()).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].stored_path, join_path(&["still", "keep.jpg"]));
        assert!(!journal_path.exists());
    }
}
