use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::Library;
use crate::services::path_guard;
use crate::traits::LibraryBackend;

use super::names::validate_folder_name;
use super::shared::{eq_ignore_case, error_text, normalize_path, path_text};

/// 文件夹重命名的事前日志（位于数据目录）：磁盘改名与记录改写之间崩溃时据此补齐。
const PENDING_FOLDER_RENAME_FILE: &str = "pending-folder-rename.json";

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
pub(super) enum FolderRenamePhase {
    /// 日志已落盘，磁盘上的重命名可能尚未发生。
    Prepared,
    /// 磁盘上的重命名已完成，数据库记录尚未改写。
    Renamed,
}

/// 一次进行中的文件夹重命名（资源库相对路径）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PendingFolderRename {
    pub(super) old_folder: String,
    pub(super) new_folder: String,
    pub(super) phase: FolderRenamePhase,
    /// 仅大小写重命名第二次改名与回滚都失败时目录停留的临时相对路径。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) temporary_folder: Option<String>,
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

pub(super) fn pending_rename_path(library: &Library) -> PathBuf {
    library.data_directory().join(PENDING_FOLDER_RENAME_FILE)
}

/// 原子写入日志并落盘；写入失败时调用方必须放弃本次重命名。
pub(super) fn write_pending_rename(library: &Library, pending: &PendingFolderRename) -> Result<()> {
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

/// 目录移动失败：普通 I/O 错误表示目录未动或已恢复；`StuckAt` 表示目录停留在临时名，
/// 必须保留重命名日志供下次打开恢复。
#[derive(Debug)]
pub(super) enum DirectoryMoveError {
    Io(io::Error),
    StuckAt(PathBuf, String),
}

/// 移动目录。Windows 会拒绝目标仅大小写不同的移动，因此这种重命名会先经由同一父目录下的
/// 临时文件夹中转。
pub(super) fn move_directory(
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

static RENAME_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_suffix() -> String {
    let counter = RENAME_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("{nanos:032x}{counter:016x}")
}
