use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::control::append_log;
use super::fs_ops::{
    BACKUP_MARKER_NAME, has_owned_marker, is_reparse_point, sibling_with_suffix,
    write_update_marker,
};
use crate::package::verify_staged_against_files;

/// 递归复制目录。目录联接与符号链接不会被跟随（其目标可能位于目录之外），
/// 只在日志中记录；调用方据此决定是否继续。
fn copy_dir_recursive(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| format!("无法创建目录 {}：{error}", to.display()))?;
    for entry in
        fs::read_dir(from).map_err(|error| format!("无法读取目录 {}：{error}", from.display()))?
    {
        let entry = entry.map_err(|error| format!("读取目录失败：{error}"))?;
        let path = entry.path();
        let dest = to.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|error| format!("无法读取 {}：{error}", path.display()))?;

        if is_reparse_point(&path) {
            append_log(&format!("复制时跳过目录联接/符号链接：{}", path.display()));
            continue;
        }

        if file_type.is_dir() {
            copy_dir_recursive(&path, &dest)?;
        } else if file_type.is_file() {
            fs::copy(&path, &dest)
                .map_err(|error| format!("无法复制文件 {}：{error}", path.display()))?;
        }
    }
    Ok(())
}

/// 把 `old_dir` 中不在载荷里的内容复制到 `new_dir`。
///
/// - 载荷中已有同名文件：保留载荷版本，旧文件保留在 `.old-*` 备份中并要求永不自动清理；
/// - 载荷中已有同名目录：逐项合并，载荷之外的文件仍然保留；
/// - 载荷中没有的条目（卸载程序、`sources/`、用户文件等）：整项复制；
/// - 无法复制的链接或与载荷冲突的条目同样标记为需要保留备份。
///
/// 返回 `true` 表示安装目录中有无法完全复制进新目录的内容，旧版本备份不得自动清理。
fn preserve_extra_entries(old_dir: &Path, new_dir: &Path) -> Result<bool, String> {
    let mut preserve_backup = false;
    for entry in fs::read_dir(old_dir)
        .map_err(|error| format!("无法读取目录 {}：{error}", old_dir.display()))?
    {
        let entry = entry.map_err(|error| format!("读取目录失败：{error}"))?;
        let old_path = entry.path();
        let new_path = new_dir.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|error| format!("无法读取 {}：{error}", old_path.display()))?;

        if is_reparse_point(&old_path) {
            // 链接指向的数据不在安装目录内，不会被本次更新触碰；链接本身无法在不跟随的
            // 前提下可靠复制，因此保留在 `.old-*` 备份中并禁止自动清理。
            preserve_backup = true;
            append_log(&format!(
                "保留内容时跳过目录联接/符号链接（旧版本备份将保留，不自动清理）：{}",
                old_path.display()
            ));
            continue;
        }

        if file_type.is_dir()
            && has_owned_marker(&old_path, BACKUP_MARKER_NAME)
            && old_path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".old-"))
        {
            // 安装目录内已有的旧版本备份不复制进新版本，避免备份嵌套或被重复携带。
            append_log(&format!(
                "跳过旧版本备份目录（保留在原安装目录备份中）：{}",
                old_path.display()
            ));
            continue;
        }

        if file_type.is_dir() {
            if new_path.is_dir() {
                preserve_backup |= preserve_extra_entries(&old_path, &new_path)?;
            } else if !new_path.exists() {
                copy_dir_recursive(&old_path, &new_path)?;
            } else {
                preserve_backup = true;
                append_log(&format!(
                    "旧目录与载荷同名条目类型冲突，旧内容保留在旧版本备份中：{}",
                    old_path.display()
                ));
            }
        } else if file_type.is_file() {
            if !new_path.exists() {
                fs::copy(&old_path, &new_path)
                    .map_err(|error| format!("无法复制文件 {}：{error}", old_path.display()))?;
            } else {
                preserve_backup = true;
                append_log(&format!(
                    "旧文件与载荷同名，旧文件保留在旧版本备份中：{}",
                    old_path.display()
                ));
            }
        }
    }
    Ok(preserve_backup)
}

/// 在安装目录旁准备替换用的新目录：载荷副本 + 载荷之外内容的副本。
///
/// 返回准备好的暂存目录以及“旧版本备份不得自动清理”的标记。
fn prepare_replacement_inner(
    source: &Path,
    target: &Path,
    verify: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(PathBuf, bool), String> {
    if !source.is_dir() {
        return Err(format!("更新暂存目录不存在：{}", source.display()));
    }
    if !target.is_dir() {
        return Err(format!("安装目录不存在：{}", target.display()));
    }

    let staging = sibling_with_suffix(target, "new")?;
    if staging.exists() {
        fs::remove_dir_all(&staging)
            .map_err(|error| format!("无法清理 {}：{error}", staging.display()))?;
    }

    let mut preserve_backup = false;
    let prepared = copy_dir_recursive(source, &staging)
        .and_then(|()| verify(&staging))
        .and_then(|()| {
            preserve_backup = preserve_extra_entries(target, &staging)?;
            Ok(())
        });

    if let Err(error) = prepared {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    if let Err(error) = write_update_marker(&staging, "staging") {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    Ok((staging, preserve_backup))
}

/// 在安装目录旁准备替换用的新目录：载荷副本（校验 `files.sha256`）+ 载荷之外内容的副本。
///
/// 任何一步失败都会删除准备中的目录并返回错误；安装目录保持原样。
pub fn prepare_replacement(source: &Path, target: &Path) -> Result<PathBuf, String> {
    prepare_replacement_inner(source, target, crate::package::verify_staged_directory)
        .map(|(staging, _)| staging)
}

pub(super) fn prepare_replacement_signed(
    source: &Path,
    target: &Path,
    expected: &BTreeMap<String, String>,
) -> Result<(PathBuf, bool), String> {
    prepare_replacement_inner(source, target, |staging| {
        verify_staged_against_files(staging, expected)
    })
}
