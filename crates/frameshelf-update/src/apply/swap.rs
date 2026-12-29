use std::fs;
use std::path::{Path, PathBuf};

use super::control::append_log;
use super::fs_ops::{
    BACKUP_MARKER_NAME, backup_prefix, is_owned_backup, named_with_suffix, remove_update_marker,
    rename_with_retry, unique_timestamp,
};
use super::staging::prepare_replacement;

/// 切换安装目录：`target` → 同级临时 `.old-<时间戳>`，然后 `staging` → `target`，
/// 最后把旧版本目录移入 `target` 内保存（`target/<名称>.old-<时间戳>`）。
///
/// 返回备份目录路径。第二次改名失败时会改回旧目录并检查结果；回滚也失败时旧版本
/// 保留在临时备份路径，错误信息中包含该路径。旧安装目录内已有的备份会先移入新安装
/// 目录，避免嵌套进新的旧版本备份。
pub fn switch_directories(staging: &Path, target: &Path) -> Result<PathBuf, String> {
    switch_directories_with_preserve(staging, target, false)
}

pub(super) fn switch_directories_with_preserve(
    staging: &Path,
    target: &Path,
    preserve_backup: bool,
) -> Result<PathBuf, String> {
    let backup_name = named_with_suffix(target, "old")?;
    let temp_backup = target.with_file_name(&backup_name);
    rename_with_retry(target, &temp_backup, 8)?;
    let marker = if preserve_backup {
        format!("created={}\npreserve=1\n", unique_timestamp())
    } else {
        format!("created={}\n", unique_timestamp())
    };
    if let Err(error) = fs::write(temp_backup.join(BACKUP_MARKER_NAME), &marker) {
        append_log(&format!(
            "failed to write backup marker in {}: {error}",
            temp_backup.display()
        ));
    }
    if let Err(error) = rename_with_retry(staging, target, 8) {
        let _ = fs::remove_file(temp_backup.join(BACKUP_MARKER_NAME));
        return Err(match rename_with_retry(&temp_backup, target, 8) {
            Ok(()) => format!("替换安装目录失败，已回滚：{error}"),
            Err(rollback_error) => format!(
                "替换安装目录失败：{error}；回滚也失败：{rollback_error}。旧版本保留在 {}",
                temp_backup.display()
            ),
        });
    }

    // 把旧安装目录里已经存在的旧版本备份移到新安装目录的顶层，随后再把本次旧版本目录
    // 整体移入安装目录；拿不到旧备份时给本次备份标记 preserve=1，避免连带删除旧备份。
    let prefix = backup_prefix(target)?;
    let mut has_nested_backups = false;
    if let Ok(entries) = fs::read_dir(&temp_backup) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !is_owned_backup(&path, &prefix) {
                continue;
            }
            let dest = target.join(entry.file_name());
            if dest.exists() {
                has_nested_backups = true;
                append_log(&format!(
                    "旧版本备份目标已存在，保留嵌套备份：{}",
                    dest.display()
                ));
                continue;
            }
            if let Err(error) = rename_with_retry(&path, &dest, 8) {
                has_nested_backups = true;
                append_log(&format!("移出旧版本备份失败：{error}"));
            }
        }
    }
    if preserve_backup || has_nested_backups {
        let marker = format!("created={}\npreserve=1\n", unique_timestamp());
        if let Err(error) = fs::write(temp_backup.join(BACKUP_MARKER_NAME), marker) {
            append_log(&format!(
                "failed to update backup marker in {}: {error}",
                temp_backup.display()
            ));
        }
    }
    remove_update_marker(target);

    let final_backup = target.join(&backup_name);
    match rename_with_retry(&temp_backup, &final_backup, 8) {
        Ok(()) => Ok(final_backup),
        Err(error) => {
            // 新版本已就位；保留同级临时备份作为回退，不因归档位置失败而破坏本次更新。
            append_log(&format!(
                "failed to move backup into install directory: {error}；旧版本备份保留在 {}",
                temp_backup.display()
            ));
            Ok(temp_backup)
        }
    }
}

/// Prepare and switch in one step, keeping the previous target as a backup directory.
/// Returns the backup path. On failure the original target is left in place.
pub fn swap_directory(source: &Path, target: &Path) -> Result<PathBuf, String> {
    let staging = prepare_replacement(source, target)?;
    switch_directories(&staging, target)
}
