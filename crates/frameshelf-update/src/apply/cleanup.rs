use std::fs;
use std::path::{Path, PathBuf};

use super::backup::backup_preserved;
use super::control::{
    APPLY_LOCK_NAME, APPLY_REQUEST_NAME, append_log, helper_in_progress, updates_root,
};
use super::fs_ops::{
    BACKUP_MARKER_NAME, UPDATE_MARKER_NAME, has_owned_marker, is_owned_backup, is_reparse_point,
    rename_with_retry,
};
use crate::package::APP_EXE_NAME;

/// 清理暂存目录与下载包（只处理受控更新目录内的 `stage` 目录）。
pub(super) fn cleanup_stage(control_dir: &Path, source: &Path) {
    let Ok(root) = fs::canonicalize(control_dir) else {
        return;
    };
    let Some(stage_dir) = source.parent() else {
        return;
    };
    if stage_dir.file_name().and_then(|name| name.to_str()) != Some("stage")
        || !stage_dir.starts_with(&root)
    {
        return;
    }
    let _ = fs::remove_dir_all(stage_dir);

    if let Some(work_dir) = stage_dir.parent()
        && let Ok(entries) = fs::read_dir(work_dir)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.ends_with(".zip") || name.ends_with(".part") {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
}

/// 安装目录缺失而存在同级 `.old-*` 时（上次助手在两次改名之间中断），把旧版本改回原位。
pub fn recover_interrupted_install(install_dir: &Path) -> bool {
    if install_dir.is_dir() {
        return false;
    }
    let Some(parent) = install_dir.parent() else {
        return false;
    };
    let Some(name) = install_dir.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let prefix = format!("{name}.old-");

    let entries = match fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(error) => {
            append_log(&format!(
                "failed to scan install parent {}: {error}",
                parent.display()
            ));
            return false;
        }
    };
    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && !is_reparse_point(path)
                && has_owned_marker(path, BACKUP_MARKER_NAME)
                && path.join(APP_EXE_NAME).is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&prefix))
        })
        .collect();
    candidates.sort();

    let Some(newest) = candidates.pop() else {
        return false;
    };
    match rename_with_retry(&newest, install_dir, 8) {
        Ok(()) => {
            append_log(&format!(
                "recovered interrupted install: {} -> {}",
                newest.display(),
                install_dir.display()
            ));
            true
        }
        Err(error) => {
            append_log(&format!("recover interrupted install failed: {error}"));
            false
        }
    }
}

fn remove_stale_dir(path: &Path) {
    if let Err(error) = fs::remove_dir_all(path) {
        append_log(&format!(
            "failed to remove stale update directory {}: {error}",
            path.display()
        ));
    }
}

/// Best-effort cleanup of leftover update directories on startup.
///
/// - 安装目录缺失时先尝试从带标记的 `.old-*` 恢复；恢复不了就什么都不删；
/// - 只删除带更新标记的 `.new-*` / `.failed-*`（都只是副本）；
/// - 安装目录内（以及兼容旧布局时安装目录同级）的 `.old-*` 只在带备份标记、未标记
///   `preserve=1`、且当前安装目录完好时才删除（重启成功后无需保留备份，过期与否都会清理）；
/// - 更新助手仍在运行时不动受控更新目录。
pub fn cleanup_stale_artifacts(install_dir: &Path) {
    let root = updates_root();
    // 助手正在运行时不触碰任何目录、请求或锁文件，避免与更新过程互相干扰。
    if helper_in_progress(&root) {
        return;
    }
    let recovered = recover_interrupted_install(install_dir);

    let (Some(parent), Some(name)) = (
        install_dir.parent(),
        install_dir.file_name().and_then(|name| name.to_str()),
    ) else {
        return;
    };
    if !recovered && !install_dir.is_dir() {
        // 没有可恢复的安装目录：不做任何删除，避免毁掉唯一的副本。
        return;
    }

    let old_prefix = format!("{name}.old-");
    let new_prefix = format!("{name}.new-");
    let failed_prefix = format!("{name}.failed-");
    // 只有安装目录完整且其中文件仍与清单哈希一致时才认为健康，避免 exe 存在但已损坏时删掉备份。
    let install_healthy = crate::package::verify_staged_directory(install_dir).is_ok();

    // 旧版本备份现在保存在安装目录内。重启成功后不再需要保留备份；启动清理在安装目录
    // 完整时补删助手未及清理的备份。
    if install_healthy && let Ok(entries) = fs::read_dir(install_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if is_owned_backup(&path, &old_prefix) && !backup_preserved(&path) {
                remove_stale_dir(&path);
            }
        }
    }

    if let Ok(entries) = fs::read_dir(parent) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || is_reparse_point(&path) {
                continue;
            }
            let file_name = entry.file_name();
            let file_name = file_name.to_string_lossy();
            if file_name.starts_with(&new_prefix) && has_owned_marker(&path, UPDATE_MARKER_NAME) {
                // 上次助手在切换前中断留下的副本；原件仍在安装目录（或已恢复的旧版本）中。
                remove_stale_dir(&path);
            } else if file_name.starts_with(&failed_prefix)
                && has_owned_marker(&path, UPDATE_MARKER_NAME)
            {
                // 启动失败的新版本副本；旧版本已改回原位，原件都在旧版本里。
                remove_stale_dir(&path);
            } else if file_name.starts_with(&old_prefix)
                && is_owned_backup(&path, &old_prefix)
                && install_healthy
                && !backup_preserved(&path)
            {
                // 兼容旧布局（备份位于安装目录同级）或归档移入安装目录失败时的残留。
                remove_stale_dir(&path);
            }
        }
    }

    let _ = fs::remove_file(root.join(APPLY_LOCK_NAME));
    let _ = fs::remove_file(root.join(APPLY_REQUEST_NAME));
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && !is_reparse_point(&path) {
                // Updates are only staged while the app is running; at startup
                // every leftover version directory is stale (including the
                // helper's temporary copy from a completed update).
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
}
