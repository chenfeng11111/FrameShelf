use std::fs;
use std::io;
use std::path::Path;

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{
    Library, MediaLocationKind, MediaOperationProgress, MediaRecord, MediaRemovalResult,
};
use crate::services::path_guard;
use crate::traits::{LibraryBackend, RecycleBin};

use super::delete_journal::PendingDeleteJournal;
use super::shared::{delete_thumbnails, error_text, normalize_path, path_text, report_progress};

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
