use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{ImportMode, ImportRequest, MediaRecord};
use crate::services::file_ops;
use crate::services::library::{format_utc_now, format_utc_time};
use crate::traits::LibraryBackend;

use super::journal::ImportJournal;
use super::paths::folder_of;
use super::plan::ImportPlan;
use super::timestamp::parse_timestamp;

/// 每批写入存储层的媒体记录数量。
pub(super) const BATCH_SIZE: usize = 100;

/// 处理单个导入计划；IO 错误由调用方按旧版规则记为单文件失败。
///
/// 传输成功后读取目标元数据失败时，会先把文件恢复原状（移动模式移回原处、复制模式删除
/// 副本），绝不留下“文件已进库、却没有记录”的状态。
pub(super) fn process_plan(
    request: &ImportRequest,
    plan: &ImportPlan,
    file_name: &str,
    errors: &mut Vec<String>,
    copied_bytes: &mut i64,
    journal: &mut ImportJournal,
    cancel: &CancelToken,
) -> Result<PendingRecord> {
    cancel.check()?;

    let mut transfer: Option<Transfer> = None;

    if plan.needs_transfer {
        let source_path = Path::new(&plan.item.file_path);
        let target_path = Path::new(&plan.full_path);

        if request.mode == ImportMode::Move {
            journal
                .record(request.mode, source_path, &plan.stored_path)
                .map_err(Error::Io)?;
            move_file(source_path, target_path, cancel)?;
            transfer = Some(Transfer {
                source: source_path.to_path_buf(),
                target: target_path.to_path_buf(),
                moved: true,
            });
        } else {
            let timestamp = parse_timestamp(&plan.item.last_write_time).ok_or_else(|| {
                Error::Io(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("无效的文件修改时间：{}", plan.item.last_write_time),
                ))
            })?;

            journal
                .record(request.mode, source_path, &plan.stored_path)
                .map_err(Error::Io)?;
            file_ops::copy_file(source_path, target_path, timestamp, cancel)?;
            transfer = Some(Transfer {
                source: source_path.to_path_buf(),
                target: target_path.to_path_buf(),
                moved: false,
            });
        }

        *copied_bytes += plan.item.size_bytes;
    } else if plan.source_left_in_place {
        errors.push(format!(
            "{file_name}：资源库中已有相同文件，原文件保留在原位置。"
        ));
    }

    let target_metadata = match fs::metadata(&plan.full_path) {
        Ok(metadata) => metadata,
        Err(error) => {
            return Err(abort_after_transfer(transfer, file_name, error, errors));
        }
    };
    let size_bytes = match i64::try_from(target_metadata.len()) {
        Ok(size_bytes) => size_bytes,
        Err(_) => {
            return Err(abort_after_transfer(
                transfer,
                file_name,
                io::Error::new(io::ErrorKind::InvalidData, "文件大小超出范围。"),
                errors,
            ));
        }
    };
    let last_write_time = match target_metadata.modified() {
        Ok(modified) => format_utc_time(modified),
        Err(error) => {
            return Err(abort_after_transfer(transfer, file_name, error, errors));
        }
    };

    Ok(PendingRecord {
        record: MediaRecord {
            id: 0,
            location_kind: plan.location_kind,
            stored_path: plan.stored_path.clone(),
            folder: folder_of(&plan.stored_path),
            file_name: Path::new(&plan.stored_path)
                .file_name()
                .ok_or_else(|| Error::Other(format!("无效的目标路径：{}", plan.stored_path)))?
                .to_string_lossy()
                .into_owned(),
            kind: plan.item.kind,
            size_bytes,
            last_write_time,
            imported_at: format_utc_now(),
            rating: 0,
        },
        transfer,
    })
}

/// 传输成功后无法登记时：把文件恢复原状，并返回原始 IO 错误。
fn abort_after_transfer(
    transfer: Option<Transfer>,
    file_name: &str,
    error: io::Error,
    errors: &mut Vec<String>,
) -> Error {
    if let Some(transfer) = &transfer
        && let Err(rollback_error) = rollback_transfer(transfer)
    {
        errors.push(format!(
            "{file_name}：文件保留在 {}，请手动处理（{rollback_error}）。",
            transfer.target.display()
        ));
    }
    Error::Io(error)
}

/// 撤销一次已完成的传输：移动模式把文件移回原处（绝不覆盖原位置已有文件），
/// 复制模式删除库内的副本（源文件完好）。
fn rollback_transfer(transfer: &Transfer) -> io::Result<()> {
    if transfer.moved {
        if fs::symlink_metadata(&transfer.source).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "原位置已存在同名文件",
            ));
        }

        // 回滚不可取消，也不覆盖原位置上的文件；跨卷时同样退回“复制 + 删除”。
        file_ops::move_file_no_replace(&transfer.target, &transfer.source, &CancelToken::new())
            .map_err(|error| match error {
                Error::Io(error) => error,
                other => io::Error::other(other.to_string()),
            })
    } else {
        fs::remove_file(&transfer.target)
    }
}

/// 把当前批次写入存储层并清空。
///
/// 写库失败时逐条补偿：已传输的文件被恢复原状（移回原处 / 删除副本）并记为失败，
/// 整个导入不会中止，也**绝不会留下未登记的文件**。
pub(super) fn flush_batch(
    store: &dyn LibraryBackend,
    batch: &mut Vec<PendingRecord>,
    errors: &mut Vec<String>,
    imported_count: &mut i32,
    skipped_count: &mut i32,
    failed_count: &mut i32,
) -> Result<()> {
    if batch.is_empty() {
        return Ok(());
    }

    let records: Vec<MediaRecord> = batch.iter().map(|pending| pending.record.clone()).collect();

    match store.add_media(&records) {
        Ok(inserted) => {
            *imported_count += inserted.len() as i32;
            *skipped_count += records.len().saturating_sub(inserted.len()) as i32;
            batch.clear();
        }
        Err(error) => {
            let reason = error.to_string();
            for pending in batch.drain(..) {
                let mut message =
                    format!("{}：写入资源库失败（{reason}）", pending.record.file_name);
                match &pending.transfer {
                    Some(transfer) => match rollback_transfer(transfer) {
                        Ok(()) => message.push_str("，文件已恢复原状。"),
                        Err(rollback_error) => message.push_str(&format!(
                            "；文件保留在 {}，请手动处理（{rollback_error}）。",
                            transfer.target.display()
                        )),
                    },
                    None => message.push('。'),
                }
                errors.push(message);
                *failed_count += 1;
            }
        }
    }

    Ok(())
}

/// 移动文件（对应旧版 `MoveFile`）：不覆盖已有目标、保留时间戳，失败时源文件保持完好。
///
/// 同卷优先使用硬链接（目标已存在时原子失败），跨卷退回“复制 + 落盘 + 删除源文件”。
fn move_file(source_path: &Path, target_path: &Path, cancel: &CancelToken) -> Result<()> {
    file_ops::move_file_no_replace(source_path, target_path, cancel)
}

/// 一次已完成的文件传输；写库失败或无法登记时用于把文件恢复原状。
#[derive(Debug, Clone)]
struct Transfer {
    source: PathBuf,
    target: PathBuf,
    /// `true` 表示移动（源文件已离开原位置），`false` 表示复制（目标只是副本）。
    moved: bool,
}

/// 等待写入存储层的一条记录，附带可回滚的传输信息。
#[derive(Debug, Clone)]
pub(super) struct PendingRecord {
    record: MediaRecord,
    transfer: Option<Transfer>,
}
