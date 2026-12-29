use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::control::append_log;

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

/// 标记旧版本备份目录的标记文件（`has_owned_marker` 据此识别助手创建的备份）。
pub(super) const BACKUP_MARKER_NAME: &str = ".frameshelf-backup";

/// 标记更新助手创建的临时目录（`.new-*` / `.failed-*`）；清理只处理带此标记的目录。
pub(super) const UPDATE_MARKER_NAME: &str = ".frameshelf-update";

pub(super) fn unique_timestamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

/// 安装目录旁的同级目录：`<名称>.<suffix>-<时间戳>`。
pub(super) fn sibling_with_suffix(target: &Path, suffix: &str) -> Result<PathBuf, String> {
    Ok(target.with_file_name(named_with_suffix(target, suffix)?))
}

/// `<名称>.<suffix>-<时间戳>`，用于安装目录内的备份目录与同级临时目录。
pub(super) fn named_with_suffix(target: &Path, suffix: &str) -> Result<String, String> {
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "安装目录名称无效".to_string())?;
    Ok(format!("{name}.{suffix}-{}", unique_timestamp()))
}

/// 安装目录内旧版本备份的名称前缀：`<名称>.old-`。
pub(super) fn backup_prefix(target: &Path) -> Result<String, String> {
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "安装目录名称无效".to_string())?;
    Ok(format!("{name}.old-"))
}

/// 是否是由更新助手创建、可识别为旧版本备份的目录。
pub(super) fn is_owned_backup(path: &Path, prefix: &str) -> bool {
    path.is_dir()
        && !is_reparse_point(path)
        && has_owned_marker(path, BACKUP_MARKER_NAME)
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(prefix))
}

pub(super) fn rename_with_retry(from: &Path, to: &Path, attempts: u32) -> Result<(), String> {
    let mut last_error = None;
    for attempt in 0..attempts {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last_error = Some(error);
                if attempt + 1 < attempts {
                    thread::sleep(Duration::from_millis(250));
                }
            }
        }
    }
    Err(format!(
        "重命名失败 {} -> {}：{}",
        from.display(),
        to.display(),
        last_error
            .map(|error| error.to_string())
            .unwrap_or_default()
    ))
}

pub(super) fn is_reparse_point(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    fs::symlink_metadata(path).map_or(true, |metadata| {
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    })
}

pub(super) fn write_update_marker(directory: &Path, kind: &str) -> Result<(), String> {
    let marker = format!("created={}\nkind={kind}\n", unique_timestamp());
    fs::write(directory.join(UPDATE_MARKER_NAME), marker).map_err(|error| {
        format!(
            "无法写入更新目录标记 {}：{error}",
            directory.join(UPDATE_MARKER_NAME).display()
        )
    })
}

/// 目录是否由更新助手创建（带有效标记）；外部同名目录绝不据此删除或恢复。
pub(super) fn has_owned_marker(directory: &Path, marker_name: &str) -> bool {
    fs::read_to_string(directory.join(marker_name))
        .is_ok_and(|text| text.lines().any(|line| line.trim().starts_with("created=")))
}

pub(super) fn remove_update_marker(directory: &Path) {
    let path = directory.join(UPDATE_MARKER_NAME);
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => append_log(&format!(
            "failed to remove update marker {}: {error}",
            path.display()
        )),
    }
}

/// Quick writability probe for the installation directory before downloading.
pub fn target_dir_writable(install_dir: &Path) -> bool {
    let probe = install_dir.join(format!(".frameshelf-write-test-{}", std::process::id()));
    match File::create(&probe) {
        Ok(mut file) => {
            let _ = file.write_all(b"ok");
            drop(file);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}
