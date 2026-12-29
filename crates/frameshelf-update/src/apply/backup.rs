use std::fs;
use std::path::{Path, PathBuf};

use super::fs_ops::{
    BACKUP_MARKER_NAME, backup_prefix, is_owned_backup, rename_with_retry, sibling_with_suffix,
    write_update_marker,
};
use super::process::restart_old_version;

fn relocate_backups_into(
    target: &Path,
    entries: &[(PathBuf, String)],
    skip: Option<&str>,
    notes: &mut Vec<String>,
) {
    for (path, name) in entries {
        if skip == Some(name.as_str()) || !path.exists() {
            continue;
        }
        let dest = target.join(name);
        if dest.exists() {
            notes.push(format!("旧版本备份目标已存在，保留在 {}", path.display()));
            continue;
        }
        if let Err(error) = rename_with_retry(path, &dest, 8) {
            notes.push(format!(
                "无法把旧版本备份移回安装目录（保留在 {}）：{error}",
                path.display()
            ));
        }
    }
}

/// 新版本无法启动时把旧版本改回原位；每一步都检查结果，失败时保留所有目录。
pub(super) fn rollback_to_backup(
    backup: &Path,
    target: &Path,
    reason: &str,
    restart_args: &[String],
) -> String {
    let mut notes = vec![reason.to_string()];
    let failed = match sibling_with_suffix(target, "failed") {
        Ok(path) => path,
        Err(error) => {
            notes.push(format!("{error}；旧版本保留在 {}", backup.display()));
            return notes.join("；");
        }
    };

    // 备份现在位于安装目录内，回滚前先把安装目录内的所有备份移到同级临时位置，
    // 这样既能把旧版本改回原位，也不会在清理失败的新版本时连带删除历史备份。
    let mut moved_backups: Vec<(PathBuf, String)> = Vec::new();
    let mut evacuation_failed = false;
    if let Ok(prefix) = backup_prefix(target)
        && let Ok(entries) = fs::read_dir(target)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if !is_owned_backup(&path, &prefix) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let dest = target.with_file_name(&name);
            if dest.exists() {
                evacuation_failed = true;
                notes.push(format!(
                    "无法移出旧版本备份（目标已存在）：{}",
                    path.display()
                ));
                continue;
            }
            match rename_with_retry(&path, &dest, 8) {
                Ok(()) => moved_backups.push((dest, name)),
                Err(error) => {
                    evacuation_failed = true;
                    notes.push(format!("无法移出旧版本备份：{error}"));
                }
            }
        }
    }

    let restore_backup = if backup.starts_with(target) && backup != target {
        let name = backup
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        let restored = name.as_deref().and_then(|name| {
            moved_backups
                .iter()
                .find(|(_, moved_name)| moved_name == name)
                .map(|(path, _)| path.clone())
        });
        match restored {
            Some(path) => path,
            None => {
                notes.push(format!("回滚失败：无法移出旧版本备份 {}", backup.display()));
                relocate_backups_into(target, &moved_backups, None, &mut notes);
                return notes.join("；");
            }
        }
    } else {
        backup.to_path_buf()
    };
    let restore_name = restore_backup
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());

    match rename_with_retry(target, &failed, 8) {
        Ok(()) => {
            if let Err(error) = write_update_marker(&failed, "failed") {
                notes.push(format!(
                    "无法标记失败的新版本目录 {}：{error}",
                    failed.display()
                ));
            }
            match rename_with_retry(&restore_backup, target, 8) {
                Ok(()) => {
                    notes.push("已恢复旧版本".to_string());
                    relocate_backups_into(
                        target,
                        &moved_backups,
                        restore_name.as_deref(),
                        &mut notes,
                    );
                    if let Err(error) = restart_old_version(target, restart_args) {
                        notes.push(error);
                    }
                    // 失败的新版本目录只是副本；只有确认没有遗留历史备份时才删除。
                    if evacuation_failed {
                        notes.push(format!(
                            "失败的新版本目录保留在 {}（其中可能包含未能移出的旧版本备份）",
                            failed.display()
                        ));
                    } else if let Err(error) = fs::remove_dir_all(&failed) {
                        notes.push(format!("无法清理 {}：{error}", failed.display()));
                    }
                }
                Err(error) => {
                    notes.push(format!("回滚失败：{error}"));
                    if rename_with_retry(&failed, target, 8).is_ok() {
                        relocate_backups_into(target, &moved_backups, None, &mut notes);
                        notes.push(format!("旧版本保留在 {}", restore_backup.display()));
                    } else {
                        notes.push(format!(
                            "安装目录现在缺失；旧版本保留在 {}，新版本保留在 {}",
                            restore_backup.display(),
                            failed.display()
                        ));
                    }
                }
            }
        }
        Err(error) => {
            notes.push(format!("无法移开失败的新版本目录：{error}"));
            relocate_backups_into(target, &moved_backups, None, &mut notes);
            notes.push(format!("旧版本保留在 {}", restore_backup.display()));
        }
    }

    notes.join("；")
}

/// 备份是否标记为 `preserve=1`（含链接/同名冲突等未能合并进新版本的内容）。
pub(super) fn backup_preserved(backup: &Path) -> bool {
    fs::read_to_string(backup.join(BACKUP_MARKER_NAME))
        .is_ok_and(|marker| marker.lines().any(|line| line.trim() == "preserve=1"))
}

/// 重启成功后删除旧版本备份；`preserve=1` 的备份保留不删。
pub(super) fn discard_backup_after_restart(backup: &Path) -> Result<bool, String> {
    if backup_preserved(backup) {
        return Ok(false);
    }
    fs::remove_dir_all(backup)
        .map_err(|error| format!("无法清理 {}：{error}", backup.display()))?;
    Ok(true)
}
