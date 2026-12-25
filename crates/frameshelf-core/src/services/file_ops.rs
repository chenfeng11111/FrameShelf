//! 不覆盖已有目标的文件复制与移动（导入与整理共用）。
//!
//! `std::fs::rename` 在 Windows 上会静默替换已存在的目标，而“先检查再重命名”留有竞态窗口：
//! 外部进程在检查之后创建同名文件，它就会被覆盖。这里统一提供：
//!
//! - [`copy_file`]：以 `create_new` 打开目标（已存在时原子失败），复制完成后落盘；
//! - [`move_file_no_replace`]：同卷先建立硬链接再删除源文件（目标已存在时原子失败），
//!   不支持硬链接的文件系统与跨卷都退回“复制 + 落盘 + 删除源文件”。
//!
//! 任何一步失败时源文件都保持完好，不会出现“文件已离开原位置却没有登记”的状态。

use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::SystemTime;

use crate::cancel::CancelToken;
use crate::error::{Error, Result};

/// 复制文件时使用的缓冲区大小。
pub(crate) const COPY_BUFFER_SIZE: usize = 1024 * 1024;

/// 复制文件并把最后修改时间设为 `last_write_time`。
///
/// 目标以 `CreateNew` 打开，绝不覆盖已有文件；复制失败或取消时删除不完整的目标文件。
/// 返回前内容已落盘（`sync_all`），断电后不会出现“记录已在、文件内容只有一半”的状态。
pub(crate) fn copy_file(
    source_path: &Path,
    target_path: &Path,
    last_write_time: SystemTime,
    cancel: &CancelToken,
) -> Result<()> {
    create_target_directory(target_path)?;

    let mut source = File::open(source_path)?;
    // 目标已存在时在这里失败：它不是本次复制创建的文件，后续的清理绝不能删除它。
    let mut target = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target_path)?;

    let result = (|| -> Result<()> {
        let mut buffer = vec![0u8; COPY_BUFFER_SIZE];

        loop {
            cancel.check()?;
            let read = source.read(&mut buffer)?;

            if read == 0 {
                break;
            }

            target.write_all(&buffer[..read])?;
        }

        target.set_times(FileTimes::new().set_modified(last_write_time))?;
        target.sync_all()?;
        Ok(())
    })();

    if let Err(error) = result {
        // 目标文件是本次复制创建的：删除半截内容，源文件完好。
        let _ = fs::remove_file(target_path);
        return Err(error);
    }

    Ok(())
}

/// 移动文件且绝不覆盖已有目标；`cancel` 已取消时返回 [`Error::Cancelled`]。
///
/// 目标已存在时返回 [`io::ErrorKind::AlreadyExists`]。同卷优先使用硬链接（原子地
/// “目标已存在即失败”）；文件系统不支持硬链接（FAT/exFAT、部分网络共享）时退回
/// 检查后重命名；跨卷时先完整复制并落盘，再删除源文件。
pub(crate) fn move_file_no_replace(
    source_path: &Path,
    target_path: &Path,
    cancel: &CancelToken,
) -> Result<()> {
    cancel.check()?;
    create_target_directory(target_path)?;

    if fs::symlink_metadata(target_path).is_ok() {
        return Err(already_exists(target_path));
    }

    match fs::hard_link(source_path, target_path) {
        Ok(()) => match remove_source_file(source_path) {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = fs::remove_file(target_path);
                Err(Error::Io(error))
            }
        },
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            Err(already_exists(target_path))
        }
        // 不支持硬链接或跨卷（FAT/exFAT、部分网络共享）统一走复制，目标由 create_new
        // 原子拒绝覆盖，避免回退到会替换已有目标的 rename。
        Err(_) => copy_then_remove_source(source_path, target_path, cancel),
    }
}

/// 删除源文件；Windows 上只读文件需要先临时去掉只读属性（删除失败时恢复）。
#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn remove_source_file(path: &Path) -> io::Result<()> {
    let metadata = fs::metadata(path)?;
    let permissions = metadata.permissions();
    if !permissions.readonly() {
        return fs::remove_file(path);
    }
    let mut writable = permissions.clone();
    writable.set_readonly(false);
    fs::set_permissions(path, writable)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::set_permissions(path, permissions);
            Err(error)
        }
    }
}

/// 非 Windows 平台只读由目录权限控制，直接从文件属性移除只读位没有意义。
#[cfg(not(windows))]
fn remove_source_file(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

/// 同卷/跨卷统一移动：完整复制并落盘成功后才删除源文件。
fn copy_then_remove_source(
    source_path: &Path,
    target_path: &Path,
    cancel: &CancelToken,
) -> Result<()> {
    let modified = fs::metadata(source_path)?.modified()?;
    copy_file(source_path, target_path, modified, cancel)?;

    if let Err(error) = remove_source_file(source_path) {
        // 副本已完整落盘但源文件删不掉：撤销副本，避免同一文件在两处各有一份。
        let _ = fs::remove_file(target_path);
        return Err(Error::Io(error));
    }

    Ok(())
}

fn create_target_directory(target_path: &Path) -> io::Result<()> {
    if let Some(target_directory) = target_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(target_directory)?;
    }

    Ok(())
}

fn already_exists(target_path: &Path) -> Error {
    Error::Io(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("目标文件已存在：{}", target_path.display()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    #[test]
    fn copy_refuses_to_overwrite_and_cleans_up_on_cancel() {
        let workspace = tempfile::tempdir().unwrap();
        let source = workspace.path().join("source.jpg");
        let target = workspace.path().join("target.jpg");
        write(&source, "source");
        write(&target, "existing");

        let error =
            copy_file(&source, &target, SystemTime::now(), &CancelToken::new()).unwrap_err();
        assert!(
            matches!(error, Error::Io(ref error) if error.kind() == io::ErrorKind::AlreadyExists)
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "existing");

        // 复制途中取消：半截目标被删除。
        let fresh_target = workspace.path().join("fresh.jpg");
        let cancel = CancelToken::new();
        cancel.cancel();
        assert!(matches!(
            copy_file(&source, &fresh_target, SystemTime::now(), &cancel),
            Err(Error::Cancelled)
        ));
        assert!(!fresh_target.exists());
    }

    #[test]
    fn move_never_replaces_an_existing_target() {
        let workspace = tempfile::tempdir().unwrap();
        let source = workspace.path().join("source.jpg");
        let target = workspace.path().join("target.jpg");
        write(&source, "source");
        write(&target, "existing");

        let error = move_file_no_replace(&source, &target, &CancelToken::new()).unwrap_err();
        assert!(
            matches!(error, Error::Io(ref error) if error.kind() == io::ErrorKind::AlreadyExists)
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), "source");
        assert_eq!(fs::read_to_string(&target).unwrap(), "existing");
    }

    #[test]
    fn move_relocates_the_file_and_keeps_its_content_and_timestamp() {
        let workspace = tempfile::tempdir().unwrap();
        let source = workspace.path().join("source.jpg");
        let target = workspace.path().join("nested").join("target.jpg");
        write(&source, "payload");

        let modified = fs::metadata(&source).unwrap().modified().unwrap();
        move_file_no_replace(&source, &target, &CancelToken::new()).unwrap();

        assert!(!source.exists());
        assert_eq!(fs::read_to_string(&target).unwrap(), "payload");
        assert_eq!(fs::metadata(&target).unwrap().modified().unwrap(), modified);
    }

    #[test]
    fn move_relocates_readonly_file() {
        let workspace = tempfile::tempdir().unwrap();
        let source = workspace.path().join("readonly.jpg");
        let target = workspace.path().join("target.jpg");
        write(&source, "payload");
        let mut permissions = fs::metadata(&source).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&source, permissions).unwrap();

        move_file_no_replace(&source, &target, &CancelToken::new()).unwrap();

        assert!(!source.exists());
        assert_eq!(fs::read_to_string(&target).unwrap(), "payload");
    }

    #[test]
    fn move_reports_cancellation_before_touching_the_files() {
        let workspace = tempfile::tempdir().unwrap();
        let source = workspace.path().join("source.jpg");
        let target = workspace.path().join("target.jpg");
        write(&source, "payload");

        let cancel = CancelToken::new();
        cancel.cancel();
        assert!(matches!(
            move_file_no_replace(&source, &target, &cancel),
            Err(Error::Cancelled)
        ));
        assert!(source.exists());
        assert!(!target.exists());
    }

    #[test]
    fn cross_volume_fallback_copies_before_removing_the_source() {
        let workspace = tempfile::tempdir().unwrap();
        let source = workspace.path().join("source.jpg");
        let target = workspace.path().join("target.jpg");
        write(&source, "payload");
        write(&target, "existing");

        let modified = fs::metadata(&source).unwrap().modified().unwrap();

        // 目标已存在：源文件保持完好，已有目标不被覆盖。
        let error = copy_then_remove_source(&source, &target, &CancelToken::new()).unwrap_err();
        assert!(
            matches!(error, Error::Io(ref error) if error.kind() == io::ErrorKind::AlreadyExists)
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), "payload");
        assert_eq!(fs::read_to_string(&target).unwrap(), "existing");

        fs::remove_file(&target).unwrap();
        copy_then_remove_source(&source, &target, &CancelToken::new()).unwrap();
        assert!(!source.exists());
        assert_eq!(fs::read_to_string(&target).unwrap(), "payload");
        assert_eq!(fs::metadata(&target).unwrap().modified().unwrap(), modified);
    }
}
