use std::io;
use std::path::Path;

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{Library, MediaLocationKind, MediaOperationProgress, MediaRecord, MoveResult};
use crate::services::{file_ops, path_guard};
use crate::traits::LibraryBackend;

use super::names::find_free_target_path;
use super::shared::{
    eq_ignore_case, error_text, normalize_path, path_text, report_progress, try_move_back,
};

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

fn parent_relative(stored_path: &str) -> String {
    Path::new(stored_path)
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default()
}
