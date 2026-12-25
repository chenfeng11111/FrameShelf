//! 媒体导入服务（枚举候选、复制 / 剪切移动 / 仅引用导入）。
//!
//! 对应旧版 `Services/ImportService.cs`（以及 `IImportService.cs`）：通过复制、移动或
//! 就地引用的方式，把媒体文件导入资源库。
//!
//! 与旧版保持一致的行为细节：
//! - [`enumerate_candidates`] 列出给定文件与文件夹中受支持的媒体文件但不导入；不支持
//!   的文件以及资源库数据目录 `.frameshelf` 中的所有内容（不区分大小写）都被排除；
//!   文件夹按 `recursive` 决定是否递归，结果保持来源顺序并按规范化后的完整路径去重。
//! - [`import`] 支持三种方式（复制 / 剪切移动 / 仅引用）；资源库中已登记的项会被跳过
//!   （由存储层按 `(location_kind, stored_path)` 去重并计入 `skipped_count`）。
//! - 复制、移动导入文件夹时在目标文件夹下重建“源文件夹名 + 相对子路径”；已经在资源库内
//!   的源文件直接登记为库内文件，不复制也不移动。
//! - 目标位置已有同名文件时：只有大小、完整精度的修改时间与文件内容都相同才视为相同文件，
//!   此时不传输并直接登记目标文件（移动模式下原文件保留在原处并记录一条说明）；否则按
//!   `名称 (1).扩展名` 的顺序寻找空闲文件名，绝不覆盖已有文件。
//! - 剪切移动从不覆盖已有目标：同卷优先使用硬链接（目标已存在时原子失败），跨卷退回
//!   “复制 + 落盘 + 删除源文件”；扫描来源文件夹时不进入目录联接与符号链接目录。
//! - 剪切移动完成后清理因此变空的源文件夹（先删最深层级，仍含其他文件或位于资源库内
//!   的文件夹保持不动）。
//! - 进度对每个候选文件报告一次；取消时已处理的批次会先写入存储层，已导入的项保留在
//!   资源库中，随后返回 [`Error::Cancelled`]。
//! - 写库失败或传输后无法登记时，已传输的文件会被恢复原状（移动模式移回原处、复制模式
//!   删除副本）并记为单文件失败，整个导入不会中止，也绝不会留下未登记的文件。
//! - 入库使用存储层的批量写入（每批 100 条）。
//!
//! 模型补充约定：[`MediaItem::last_write_time`] 在 Rust 模型中是文本字段，本模块按
//! 旧版 UTC `"O"` 格式（`yyyy-MM-ddTHH:mm:ss.fffffff+00:00`）生成与解析它；扫描器生成的
//! 时间戳文本直接复用。复制时把目标文件的最后修改时间设为该时间，写入记录时从目标文件
//! 的实际元数据读取大小与修改时间（与旧版 `FileInfo` 一致）。

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{
    ImportMode, ImportProgress, ImportRequest, ImportResult, Library, MediaItem, MediaKind,
    MediaLocationKind, MediaQuery, MediaRecord,
};
use crate::rules::media_formats;
use crate::services::path_guard;
use crate::traits::LibraryBackend;

use super::file_ops::{self, COPY_BUFFER_SIZE};
use super::library::{format_utc_now, format_utc_time};
use super::scanner;

/// 每批写入存储层的媒体记录数量。
const BATCH_SIZE: usize = 100;

/// 导入服务的无状态包装类型。
#[derive(Debug, Clone, Copy, Default)]
pub struct ImportService;

impl ImportService {
    /// 创建服务实例。
    pub const fn new() -> Self {
        Self
    }

    /// 列出在给定文件和文件夹中找到的受支持媒体文件，但不执行导入。
    ///
    /// 不支持的文件以及资源库数据目录 `.frameshelf` 中的所有内容都会被排除。
    pub fn enumerate_candidates(
        &self,
        source_paths: &[String],
        recursive: bool,
        cancel: &CancelToken,
    ) -> Result<Vec<MediaItem>> {
        enumerate_candidates(source_paths, recursive, cancel)
    }

    /// 导入 `request.source_paths` 中找到的媒体文件。
    ///
    /// 资源库中已登记的项会被跳过；取消时已导入的项保留在资源库中。
    pub fn import(
        &self,
        library: &Library,
        store: &dyn LibraryBackend,
        request: &ImportRequest,
        progress: Option<&dyn Fn(ImportProgress)>,
        cancel: &CancelToken,
    ) -> Result<ImportResult> {
        import(library, store, request, progress, cancel)
    }
}

/// 列出在给定文件和文件夹中找到的受支持媒体文件，但不执行导入。
///
/// 不支持的文件以及资源库数据目录 `.frameshelf` 中的所有内容都会被排除；文件夹按
/// `recursive` 决定是否递归。路径不存在或无效时忽略该路径；结果保持来源顺序并按规范化后
/// 的完整路径（不区分大小写）去重。取消时返回 [`Error::Cancelled`]。
pub fn enumerate_candidates(
    source_paths: &[String],
    recursive: bool,
    cancel: &CancelToken,
) -> Result<Vec<MediaItem>> {
    let candidates = enumerate_candidates_core(source_paths, recursive, cancel)?;
    Ok(candidates
        .into_iter()
        .map(|candidate| candidate.item)
        .collect())
}

/// 导入 `request.source_paths` 中找到的媒体文件。
///
/// - 资源库中已登记的项会被跳过并计入 [`ImportResult::skipped_count`]；
/// - 复制 / 剪切移动 / 仅引用三种方式的行为见模块文档；
/// - 单个文件的 IO 失败（读取、复制、移动、读取目标元数据等）计入
///   [`ImportResult::failed_count`] 并写入 [`ImportResult::errors`]，不中断其余文件；
/// - 取消时先把当前批次写入存储层（已导入的项保留），随后返回 [`Error::Cancelled`]。
pub fn import(
    library: &Library,
    store: &dyn LibraryBackend,
    request: &ImportRequest,
    progress: Option<&dyn Fn(ImportProgress)>,
    cancel: &CancelToken,
) -> Result<ImportResult> {
    // 旧版通过带取消令牌的 Task.Run 启动导入，预先取消会在开始前直接抛出。
    cancel.check()?;

    let candidates = enumerate_candidates_core(&request.source_paths, request.recursive, cancel)?;
    let plans = build_plans(library, request, &candidates, cancel)?;

    let total_bytes: i64 = plans
        .iter()
        .filter(|plan| plan.needs_transfer)
        .map(|plan| plan.item.size_bytes)
        .sum();
    let total_files = plans.len() as i32;
    let mut journal = ImportJournal::create(library)?;
    let mut batch: Vec<PendingRecord> = Vec::with_capacity(BATCH_SIZE);
    let mut errors: Vec<String> = Vec::new();
    let mut processed_files: i32 = 0;
    let mut copied_bytes: i64 = 0;
    let mut imported_count: i32 = 0;
    let mut skipped_count: i32 = 0;
    let mut failed_count: i32 = 0;

    let report = |processed_files: i32, copied_bytes: i64, file_name: &str| {
        if let Some(report) = progress {
            report(ImportProgress {
                processed_files,
                total_files,
                copied_bytes,
                total_bytes,
                current_file: Some(file_name.to_string()),
            });
        }
    };

    for plan in plans {
        let file_name = plan.item.file_name.clone();

        let step = process_plan(
            request,
            &plan,
            &file_name,
            &mut errors,
            &mut copied_bytes,
            &mut journal,
            cancel,
        );

        let pending = match step {
            Ok(pending) => pending,
            Err(Error::Cancelled) => {
                // 取消前先把已完成项落库；落库失败时这些文件会被恢复原状。
                flush_batch(
                    store,
                    &mut batch,
                    &mut errors,
                    &mut imported_count,
                    &mut skipped_count,
                    &mut failed_count,
                )?;
                // 取消时可能处于传输中途，日志保留给下次打开检查并清理未登记文件。
                journal.preserve_for_recovery();
                return Err(Error::Cancelled);
            }
            Err(Error::Io(io_error)) => {
                processed_files += 1;
                failed_count += 1;
                errors.push(format!("{file_name}：{io_error}"));
                report(processed_files, copied_bytes, &file_name);
                continue;
            }
            Err(other) => {
                flush_batch(
                    store,
                    &mut batch,
                    &mut errors,
                    &mut imported_count,
                    &mut skipped_count,
                    &mut failed_count,
                )?;
                if !errors.is_empty() {
                    journal.preserve_for_recovery();
                }
                return Err(other);
            }
        };

        batch.push(pending);

        if batch.len() >= BATCH_SIZE {
            flush_batch(
                store,
                &mut batch,
                &mut errors,
                &mut imported_count,
                &mut skipped_count,
                &mut failed_count,
            )?;
        }

        processed_files += 1;
        report(processed_files, copied_bytes, &file_name);
    }

    flush_batch(
        store,
        &mut batch,
        &mut errors,
        &mut imported_count,
        &mut skipped_count,
        &mut failed_count,
    )?;

    if request.mode == ImportMode::Move {
        // 被剪切进资源库的文件夹一旦变空，就会从其原位置消失。
        remove_empty_source_directories(library, &candidates);
    }

    if !errors.is_empty() || failed_count > 0 {
        journal.preserve_for_recovery();
    }

    Ok(ImportResult {
        imported_count,
        skipped_count,
        failed_count,
        errors,
    })
}

/// 处理单个导入计划；IO 错误由调用方按旧版规则记为单文件失败。
///
/// 传输成功后读取目标元数据失败时，会先把文件恢复原状（移动模式移回原处、复制模式删除
/// 副本），绝不留下“文件已进库、却没有记录”的状态。
fn process_plan(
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
fn flush_batch(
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

/// 枚举候选并保留每个候选的来源根目录（文件夹来源用于重建目录结构）。
fn enumerate_candidates_core(
    source_paths: &[String],
    recursive: bool,
    cancel: &CancelToken,
) -> Result<Vec<Candidate>> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut candidates: Vec<Candidate> = Vec::new();

    for source_path in source_paths {
        cancel.check()?;

        if source_path.trim().is_empty() {
            continue;
        }

        let full_path = normalize_full_path(source_path);
        let path = Path::new(&full_path);

        if path.is_dir() {
            let items = match scanner::scan_folder(&full_path, recursive, cancel) {
                Ok(items) => items,
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(Error::NotFound(_)) | Err(Error::Invalid(_)) => continue,
                Err(error) => return Err(error),
            };

            cancel.check()?;

            for item in items {
                cancel.check()?;
                add_candidate(&mut candidates, &mut seen, item, Some(full_path.clone()));
            }
        } else if path.is_file()
            && let Some(kind) = media_formats::get_kind(&full_path)
        {
            let item = build_media_item(path, &full_path, kind)?;
            add_candidate(&mut candidates, &mut seen, item, None);
        }
    }

    return Ok(candidates);

    fn add_candidate(
        candidates: &mut Vec<Candidate>,
        seen: &mut HashSet<String>,
        item: MediaItem,
        source_root: Option<String>,
    ) {
        let item_path = Path::new(&item.file_path);

        if !item_path.is_file() || is_inside_data_directory(&item.file_path) {
            return;
        }

        let canonical_path = normalize_full_path(&item.file_path);

        if seen.insert(path_key(&canonical_path)) {
            candidates.push(Candidate { item, source_root });
        }
    }
}

/// 为单个文件构造 [`MediaItem`]（对应旧版 `MediaItem.FromFile`）。
fn build_media_item(path: &Path, full_path: &str, kind: MediaKind) -> Result<MediaItem> {
    let metadata = fs::metadata(path)?;
    let file_name = path
        .file_name()
        .ok_or_else(|| Error::Other(format!("无效的文件路径：{}", path.display())))?
        .to_string_lossy()
        .into_owned();
    let size_bytes = i64::try_from(metadata.len()).map_err(|_| {
        Error::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            "文件大小超出范围。",
        ))
    })?;

    Ok(MediaItem {
        file_path: full_path.to_string(),
        file_name,
        kind,
        size_bytes,
        last_write_time: format_utc_time(metadata.modified()?),
    })
}

/// 生成导入计划（对应旧版 `BuildPlans`）。
fn build_plans(
    library: &Library,
    request: &ImportRequest,
    candidates: &[Candidate],
    cancel: &CancelToken,
) -> Result<Vec<ImportPlan>> {
    let target_folder = normalize_target_folder(request.target_folder.as_deref())?;
    let mut claimed_targets: HashSet<String> = HashSet::new();
    let mut plans: Vec<ImportPlan> = Vec::with_capacity(candidates.len());

    for candidate in candidates {
        cancel.check()?;

        let item = &candidate.item;

        // 已经在资源库内（且真实路径也在库内）的源文件直接登记为库内文件，不复制也不移动。
        if path_guard::is_within_library(library, Path::new(&item.file_path)) {
            let Some(relative_path) = library.try_get_relative_path(&item.file_path) else {
                continue;
            };
            if !path_guard::is_safe_stored_path(&relative_path) {
                continue;
            }

            let full_path = join_root(library.root_path(), &relative_path);
            claimed_targets.insert(path_key(&full_path));

            plans.push(ImportPlan {
                item: item.clone(),
                location_kind: MediaLocationKind::Library,
                stored_path: relative_path,
                full_path,
                needs_transfer: false,
                source_left_in_place: false,
            });

            continue;
        }

        if request.mode == ImportMode::Reference {
            let full_path = normalize_full_path(&item.file_path);

            plans.push(ImportPlan {
                item: item.clone(),
                location_kind: MediaLocationKind::Referenced,
                stored_path: full_path.clone(),
                full_path,
                needs_transfer: false,
                source_left_in_place: false,
            });

            continue;
        }

        let relative_target = build_target_relative_path(candidate, &target_folder);
        let desired_path = join_root(library.root_path(), &relative_target);
        let target_is_file = Path::new(&desired_path).is_file();
        let (target_path, needs_transfer, source_left_in_place) =
            if target_is_file && is_same_file(Path::new(&desired_path), item) {
                // 相同的文件已在资源库中。移动模式下会保留原文件：
                // 源文件只会通过移动其本身来移除。
                (desired_path, false, request.mode == ImportMode::Move)
            } else if target_is_file || claimed_targets.contains(&path_key(&desired_path)) {
                (
                    find_free_target_path(&desired_path, &claimed_targets)?,
                    true,
                    false,
                )
            } else {
                (desired_path, true, false)
            };

        claimed_targets.insert(path_key(&target_path));

        let Some(stored_path) = library.try_get_relative_path(&target_path) else {
            return Err(Error::Invalid(format!(
                "目标路径不在资源库内：{target_path}"
            )));
        };
        if !path_guard::is_safe_stored_path(&stored_path)
            || !path_guard::is_within_library(library, Path::new(&target_path))
        {
            return Err(Error::Invalid(format!(
                "目标路径不在资源库内：{target_path}"
            )));
        }

        plans.push(ImportPlan {
            item: item.clone(),
            location_kind: MediaLocationKind::Library,
            stored_path,
            full_path: target_path,
            needs_transfer,
            source_left_in_place,
        });
    }

    Ok(plans)
}

/// 构造目标相对路径（对应旧版 `BuildTargetRelativePath`）。
fn build_target_relative_path(candidate: &Candidate, target_folder: &str) -> String {
    let mut path = PathBuf::new();

    if !target_folder.is_empty() {
        path.push(target_folder);
    }

    if let Some(source_root) = &candidate.source_root {
        let root = Path::new(source_root);
        let folder_name = root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();

        if !folder_name.is_empty() {
            path.push(folder_name);
        }

        let relative_path = Path::new(&candidate.item.file_path)
            .strip_prefix(root)
            .map(Path::to_path_buf)
            .unwrap_or_else(|_| PathBuf::from(&candidate.item.file_name));

        path.push(relative_path);
    } else {
        path.push(&candidate.item.file_name);
    }

    path.to_string_lossy().into_owned()
}

/// 规范化目标文件夹：空白视为资源库根目录；过滤空段、`.` 与 `..`（对应旧版
/// `NormalizeTargetFolder`）；任何一段名为 `.frameshelf`（不区分大小写）时拒绝。
fn normalize_target_folder(target_folder: Option<&str>) -> Result<String> {
    let Some(target_folder) = target_folder else {
        return Ok(String::new());
    };

    if target_folder.trim().is_empty() {
        return Ok(String::new());
    }

    let segments: Vec<&str> = target_folder
        .split(['\\', '/'])
        .filter(|segment| !segment.is_empty() && *segment != "." && *segment != "..")
        .collect();

    if segments
        .iter()
        .any(|segment| segment.eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME))
    {
        return Err(Error::Invalid(
            "目标文件夹不能是资源库的数据目录。".to_string(),
        ));
    }

    if segments.is_empty() {
        return Ok(String::new());
    }

    let mut path = PathBuf::new();
    for segment in segments {
        path.push(segment);
    }

    Ok(path.to_string_lossy().into_owned())
}

/// 判断目标文件与源文件是否相同。
///
/// 只有大小、完整精度的修改时间和文件内容都一致才视为相同文件（从而跳过传输）；
/// 任何一项无法确认时都按重名冲突处理，绝不把不同的内容当成同一个文件。
fn is_same_file(target: &Path, source: &MediaItem) -> bool {
    let Ok(metadata) = fs::metadata(target) else {
        return false;
    };
    let Ok(target_modified) = metadata.modified() else {
        return false;
    };
    let Some(source_modified) = parse_timestamp(&source.last_write_time) else {
        return false;
    };

    if i64::try_from(metadata.len()) != Ok(source.size_bytes) {
        return false;
    }
    if target_modified != source_modified {
        return false;
    }

    files_have_same_content(target, Path::new(&source.file_path)).unwrap_or(false)
}

/// 逐字节比较两个文件的内容。
fn files_have_same_content(left: &Path, right: &Path) -> io::Result<bool> {
    let mut left_file = File::open(left)?;
    let mut right_file = File::open(right)?;
    let mut left_buffer = vec![0u8; COPY_BUFFER_SIZE];
    let mut right_buffer = vec![0u8; COPY_BUFFER_SIZE];

    loop {
        let left_read = read_full(&mut left_file, &mut left_buffer)?;
        let right_read = read_full(&mut right_file, &mut right_buffer)?;
        if left_read != right_read || left_buffer[..left_read] != right_buffer[..right_read] {
            return Ok(false);
        }
        if left_read == 0 {
            return Ok(true);
        }
    }
}

/// 读满缓冲区或到达文件末尾。
fn read_full(file: &mut File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        let read = file.read(&mut buffer[filled..])?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(filled)
}

/// 在目标目录中寻找空闲文件名：`名称 (1).扩展名`、`名称 (2).扩展名`……
fn find_free_target_path(desired_path: &str, claimed_targets: &HashSet<String>) -> Result<String> {
    let desired = Path::new(desired_path);
    let stem = desired
        .file_stem()
        .ok_or_else(|| Error::Invalid(format!("无效的目标路径：{desired_path}")))?
        .to_string_lossy()
        .into_owned();
    let extension = desired
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();

    for index in 1u64.. {
        let candidate = desired.with_file_name(format!("{stem} ({index}){extension}"));
        let candidate_text = candidate.to_string_lossy().into_owned();

        if !Path::new(&candidate_text).is_file()
            && !claimed_targets.contains(&path_key(&candidate_text))
        {
            return Ok(candidate_text);
        }
    }

    unreachable!("空闲文件名查找不会无限循环")
}

/// 移动文件（对应旧版 `MoveFile`）：不覆盖已有目标、保留时间戳，失败时源文件保持完好。
///
/// 同卷优先使用硬链接（目标已存在时原子失败），跨卷退回“复制 + 落盘 + 删除源文件”。
fn move_file(source_path: &Path, target_path: &Path, cancel: &CancelToken) -> Result<()> {
    file_ops::move_file_no_replace(source_path, target_path, cancel)
}

/// 删除移动导入之后已变空的文件夹，先处理最深的层级。
///
/// 仍然存放其他文件的文件夹，以及资源库内的所有内容，都保持不动（对应旧版
/// `RemoveEmptySourceDirectories`）。
fn remove_empty_source_directories(library: &Library, candidates: &[Candidate]) {
    let mut seen_roots: HashSet<String> = HashSet::new();
    let mut roots: Vec<String> = Vec::new();

    for candidate in candidates {
        if let Some(root) = &candidate.source_root
            && seen_roots.insert(path_key(root))
        {
            roots.push(root.clone());
        }
    }

    for root in roots {
        let root_path = Path::new(&root);

        if !root_path.is_dir()
            || path_guard::is_reparse_point(root_path)
            || library.contains_folder(&root)
        {
            continue;
        }

        let mut directories = match collect_directories_recursive(root_path) {
            Ok(directories) => directories,
            Err(_) => continue,
        };
        directories.push(root);

        directories.sort_by_key(|directory| Reverse(directory.len()));

        for directory in directories {
            if library.contains_folder(&directory) {
                continue;
            }

            let Ok(mut entries) = fs::read_dir(&directory) else {
                continue;
            };

            if entries.next().is_none() {
                // 该文件夹保留：它不为空或无法删除。
                let _ = fs::remove_dir(&directory);
            }
        }
    }
}

/// 递归收集目录下的全部子目录（不含 `root` 自身）。
///
/// 目录联接与符号链接目录不会被收集：清理空目录绝不能伸到它们指向的位置。
fn collect_directories_recursive(root: &Path) -> io::Result<Vec<String>> {
    let mut directories = Vec::new();
    let mut pending = vec![root.to_path_buf()];

    while let Some(current) = pending.pop() {
        for entry in fs::read_dir(&current)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let path = entry.path();
            let is_directory = file_type.is_dir() || (file_type.is_symlink() && path.is_dir());

            if is_directory && !path_guard::is_reparse_point(&path) {
                directories.push(path.to_string_lossy().into_owned());
                pending.push(path);
            }
        }
    }

    Ok(directories)
}

/// 判断路径的任意一段是否名为 `.frameshelf`（不区分大小写）。
fn is_inside_data_directory(path: &str) -> bool {
    path.split(['\\', '/'])
        .filter(|segment| !segment.is_empty())
        .any(|segment| segment.eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME))
}

/// 生成用于不区分大小写比较的路径键。
fn path_key(path: &str) -> String {
    path.to_lowercase()
}

/// 路径规范化（绝对路径并做词法规范化，与旧版 `Path.GetFullPath` 对齐）。
fn normalize_full_path(path: &str) -> String {
    Library::new(path, String::new()).root_path().to_string()
}

/// 把相对路径拼到资源库根目录下，并规范化为完整路径。
fn join_root(root_path: &str, relative_path: &str) -> String {
    let combined = Path::new(root_path).join(relative_path);
    normalize_full_path(&combined.to_string_lossy())
}

/// 取存储路径的目录部分；位于根目录（没有目录）时返回空字符串。
fn folder_of(stored_path: &str) -> String {
    Path::new(stored_path)
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 把时刻向下截断到整秒后，返回自 Unix 纪元起的秒数。
#[cfg(test)]
fn epoch_second_floor(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
        Err(error) => {
            let duration = error.duration();
            let seconds = i64::try_from(duration.as_secs()).unwrap_or(i64::MAX);

            if duration.subsec_nanos() == 0 {
                -seconds
            } else {
                -seconds - 1
            }
        }
    }
}

/// 解析旧版 UTC `"O"` 格式（也兼容带 `Z` 或 `±HH:MM` 偏移的 ISO 8601 文本）为时刻。
fn parse_timestamp(text: &str) -> Option<SystemTime> {
    let trimmed = text.trim();
    let bytes = trimmed.as_bytes();

    if bytes.len() < 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't' | b' ')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }

    let year = i64::from(parse_digits(&bytes[0..4])?);
    let month = parse_digits(&bytes[5..7])?;
    let day = parse_digits(&bytes[8..10])?;
    let hour = parse_digits(&bytes[11..13])?;
    let minute = parse_digits(&bytes[14..16])?;
    let second = parse_digits(&bytes[17..19])?;

    if !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }

    let mut index = 19;
    let mut nanos = 0u32;

    if index < bytes.len() && matches!(bytes[index], b'.' | b',') {
        index += 1;
        let start = index;
        let mut factor = 100_000_000u32;

        while index < bytes.len() && bytes[index].is_ascii_digit() {
            if factor > 0 {
                nanos += u32::from(bytes[index] - b'0') * factor;
                factor /= 10;
            }
            index += 1;
        }

        if index == start {
            return None;
        }
    }

    let mut offset_seconds: i64 = 0;

    if index < bytes.len() {
        match bytes[index] {
            b'Z' | b'z' => {
                index += 1;
            }
            sign @ (b'+' | b'-') => {
                let direction = if sign == b'+' { 1 } else { -1 };
                index += 1;

                if index + 2 > bytes.len() {
                    return None;
                }

                let offset_hour = parse_digits(&bytes[index..index + 2])?;
                index += 2;

                if index < bytes.len() && bytes[index] == b':' {
                    index += 1;
                }

                let offset_minute = if index == bytes.len() {
                    0
                } else if index + 2 <= bytes.len() {
                    let value = parse_digits(&bytes[index..index + 2])?;
                    index += 2;
                    value
                } else {
                    return None;
                };

                if offset_hour > 23 || offset_minute > 59 {
                    return None;
                }

                offset_seconds = i64::from(direction)
                    * (i64::from(offset_hour) * 3_600 + i64::from(offset_minute) * 60);
            }
            _ => return None,
        }
    }

    if index != bytes.len() {
        return None;
    }

    let days = days_from_civil(year, month, day);
    let total_seconds = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second))?
        .checked_sub(offset_seconds)?;

    system_time_from_parts(total_seconds, nanos)
}

fn parse_digits(bytes: &[u8]) -> Option<u32> {
    let mut value = 0u32;

    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + u32::from(byte - b'0');
    }

    Some(value)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn system_time_from_parts(seconds: i64, nanos: u32) -> Option<SystemTime> {
    if seconds >= 0 {
        UNIX_EPOCH.checked_add(Duration::new(u64::try_from(seconds).ok()?, nanos))
    } else {
        let absolute_seconds = seconds.unsigned_abs();

        if nanos == 0 {
            UNIX_EPOCH.checked_sub(Duration::from_secs(absolute_seconds))
        } else {
            UNIX_EPOCH.checked_sub(Duration::new(
                absolute_seconds.checked_sub(1)?,
                1_000_000_000 - nanos,
            ))
        }
    }
}

/// 把公历 `(年, 月, 日)` 转换为自 1970-01-01 起的天数（Howard Hinnant 算法）。
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = (year - era * 400) as u64;
    let month_piece = if month > 2 { month - 3 } else { month + 9 } as u64;
    let day_of_year = (153 * month_piece + 2) / 5 + u64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;

    era * 146_097 + day_of_era as i64 - 719_468
}

/// 枚举候选：媒体项及其来源根目录（`None` 表示来源是单个文件）。
#[derive(Debug, Clone)]
struct Candidate {
    item: MediaItem,
    source_root: Option<String>,
}

/// 单个文件的导入计划。
#[derive(Debug, Clone)]
struct ImportPlan {
    item: MediaItem,
    location_kind: MediaLocationKind,
    stored_path: String,
    full_path: String,
    /// 当文件必须复制或移动到 `full_path` 时为 `true`。
    needs_transfer: bool,
    /// 当因资源库中已存在相同文件而跳过移动时为 `true`。
    source_left_in_place: bool,
}

/// 导入日志文件名前缀/后缀；每条已开始但尚未确认落库传输都会在传输前追加并落盘。
const IMPORT_JOURNAL_PREFIX: &str = "import-";
const IMPORT_JOURNAL_SUFFIX: &str = ".jsonl";

static IMPORT_JOURNAL_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 导入日志中的一条记录：记录传输的源路径、资源库内相对路径与模式，供崩溃后回滚。
///
/// 同时记录源文件大小与修改时间，恢复时只处理元数据吻合的文件，避免把外部竞态创建的同名
/// 合法文件误当成未登记副本删除或移走。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ImportJournalEntry {
    mode: ImportMode,
    source: String,
    stored_path: String,
    size: u64,
    modified_secs: u64,
    modified_nanos: u32,
}

impl ImportJournalEntry {
    fn matches_target(&self, target: &Path) -> bool {
        let Ok(metadata) = fs::metadata(target) else {
            return false;
        };
        if metadata.len() != self.size {
            return false;
        }
        let Ok(modified) = metadata.modified() else {
            return false;
        };
        let Ok(actual) = modified.duration_since(UNIX_EPOCH) else {
            return false;
        };
        let recorded_secs = i128::from(self.modified_secs);
        let actual_secs = i128::from(actual.as_secs());
        if actual_secs == recorded_secs {
            return actual.subsec_nanos().abs_diff(self.modified_nanos) <= 2_000;
        }
        // 文件系统时间戳精度差异（最多 2 秒）内也视为同一次传输。
        let recorded = recorded_secs * 1_000_000_000 + i128::from(self.modified_nanos);
        let actual = actual_secs * 1_000_000_000 + i128::from(actual.subsec_nanos());
        (actual - recorded).abs() <= 2_000_000_000
    }
}

/// 单次导入的追加日志；正常结束且无遗留错误时删除，进程崩溃时保留供下次打开恢复。
struct ImportJournal {
    path: PathBuf,
    file: Option<File>,
    preserve: bool,
}

impl ImportJournal {
    fn create(library: &Library) -> Result<Self> {
        let directory = library.data_directory();
        fs::create_dir_all(&directory)?;
        for _ in 0..16 {
            let sequence = IMPORT_JOURNAL_COUNTER.fetch_add(1, Ordering::Relaxed);
            let millis = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_millis())
                .unwrap_or(0);
            let path = directory.join(format!(
                "{IMPORT_JOURNAL_PREFIX}{}-{millis}-{sequence}{IMPORT_JOURNAL_SUFFIX}",
                std::process::id()
            ));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => {
                    return Ok(Self {
                        path,
                        file: Some(file),
                        preserve: false,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(Error::Io(error)),
            }
        }
        Err(Error::Other("无法创建导入恢复日志".to_string()))
    }

    fn record(&mut self, mode: ImportMode, source: &Path, stored_path: &str) -> io::Result<()> {
        if !matches!(mode, ImportMode::Copy | ImportMode::Move) {
            return Ok(());
        }
        let metadata = fs::metadata(source)?;
        let modified = metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("源文件修改时间无效：{}", source.display()),
                )
            })?;
        let entry = ImportJournalEntry {
            mode,
            source: source.to_string_lossy().into_owned(),
            stored_path: stored_path.to_string(),
            size: metadata.len(),
            modified_secs: modified.as_secs(),
            modified_nanos: modified.subsec_nanos(),
        };
        let mut line =
            serde_json::to_string(&entry).map_err(|error| io::Error::other(error.to_string()))?;
        line.push('\n');
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("导入日志文件不可用"))?;
        file.write_all(line.as_bytes())?;
        file.flush()?;
        file.sync_data()?;
        Ok(())
    }

    fn preserve_for_recovery(&mut self) {
        self.preserve = true;
    }
}

impl Drop for ImportJournal {
    fn drop(&mut self) {
        self.file.take();
        if !self.preserve
            && let Err(error) = fs::remove_file(&self.path)
        {
            eprintln!(
                "FrameShelf: failed to remove import journal {}: {error}",
                self.path.display()
            );
        }
    }
}

/// 在打开资源库时检查并恢复上次中断导入遗留的传输。
///
/// 只有数据库中尚未登记的传输才会被回滚：复制模式删除库内副本，移动模式把文件移回原处
/// （原位置已有文件时只删除库内副本）。已登记的记录保持不动。返回遇到的错误说明；
/// 存在错误的日志文件会保留以便下次打开继续重试。
pub fn recover_pending_imports(library: &Library, store: &dyn LibraryBackend) -> Vec<String> {
    let directory = library.data_directory();
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            return vec![format!(
                "无法读取导入恢复日志目录 {}：{error}",
                directory.display()
            )];
        }
    };
    let mut journals: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .map(|name| {
                        let name = name.to_string_lossy();
                        name.starts_with(IMPORT_JOURNAL_PREFIX)
                            && name.ends_with(IMPORT_JOURNAL_SUFFIX)
                    })
                    .unwrap_or(false)
        })
        .collect();
    journals.sort();
    if journals.is_empty() {
        return Vec::new();
    }

    let committed_records = match store.query_media(&MediaQuery {
        location_kind: Some(MediaLocationKind::Library),
        ..MediaQuery::default()
    }) {
        Ok(records) => records,
        Err(error) => {
            return vec![format!(
                "无法检查导入恢复日志（{error}），日志已保留待下次打开重试"
            )];
        }
    };
    let committed: HashSet<String> = committed_records
        .iter()
        .map(|record| path_key(&record.stored_path))
        .collect();

    let mut results = Vec::new();
    for journal in journals {
        let had_errors = recover_import_journal(library, &committed, &journal, &mut results);
        if !had_errors && let Err(error) = fs::remove_file(&journal) {
            results.push(format!(
                "无法删除已处理的导入恢复日志 {}：{error}",
                journal.display()
            ));
        }
    }
    results
}

fn recover_import_journal(
    library: &Library,
    committed: &HashSet<String>,
    journal: &Path,
    errors: &mut Vec<String>,
) -> bool {
    let text = match fs::read_to_string(journal) {
        Ok(text) => text,
        Err(error) => {
            errors.push(format!(
                "无法读取导入恢复日志 {}：{error}",
                journal.display()
            ));
            return true;
        }
    };
    let mut had_errors = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let entry: ImportJournalEntry = match serde_json::from_str(line) {
            Ok(entry) => entry,
            Err(error) => {
                errors.push(format!("导入恢复日志包含无法解析的记录：{error}"));
                had_errors = true;
                continue;
            }
        };
        if let Err(error) = recover_import_entry(library, committed, &entry) {
            errors.push(error);
            had_errors = true;
        }
    }
    had_errors
}

fn recover_import_entry(
    library: &Library,
    committed: &HashSet<String>,
    entry: &ImportJournalEntry,
) -> std::result::Result<(), String> {
    if !path_guard::is_safe_stored_path(&entry.stored_path) {
        return Err(format!("导入恢复日志包含不安全路径：{}", entry.stored_path));
    }
    if committed.contains(&path_key(&entry.stored_path)) {
        return Ok(());
    }

    let Some(target) = path_guard::resolve_library_record_path(library, &entry.stored_path) else {
        return Err(format!(
            "导入恢复日志的目标路径不在资源库内：{}",
            entry.stored_path
        ));
    };
    if fs::symlink_metadata(&target).is_err() {
        return Ok(());
    }
    if !entry.matches_target(&target) {
        // 无法确认目标文件由本次导入创建（例如外部进程竞态创建的合法同名文件）：
        // 宁可保留文件，也绝不误删或误移。
        return Ok(());
    }

    let source = PathBuf::from(&entry.source);
    if source.as_os_str().is_empty() {
        return Err(format!("导入恢复日志缺少源路径：{}", entry.stored_path));
    }
    if path_guard::is_within_library(library, &source) {
        return Err(format!(
            "导入恢复日志的源路径位于资源库内：{}",
            source.display()
        ));
    }

    match entry.mode {
        ImportMode::Copy => fs::remove_file(&target)
            .map_err(|error| format!("无法回滚未登记的副本 {}：{error}", target.display())),
        ImportMode::Move => {
            if fs::symlink_metadata(&source).is_ok() {
                if !entry.matches_target(&source) {
                    return Err(format!(
                        "原位置存在同名但内容不同的文件，库内文件保留在 {}（源位置：{}）",
                        target.display(),
                        source.display()
                    ));
                }
                // 原位置仍在且与原文件元数据一致（硬链接/复制后尚未删除源文件，或回滚完成了一半）：
                // 只清理库内副本。
                return fs::remove_file(&target).map_err(|error| {
                    format!("无法清理重复的库内文件 {}：{error}", target.display())
                });
            }
            if let Some(parent) = source.parent() {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("无法恢复源文件夹 {}：{error}", parent.display()))?;
            }
            file_ops::move_file_no_replace(&target, &source, &CancelToken::new())
                .map_err(|error| format!("无法把未登记文件移回 {}：{error}", source.display()))
        }
        ImportMode::Reference => Err(format!("导入恢复日志包含未知模式：{}", entry.mode.as_str())),
    }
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
struct PendingRecord {
    record: MediaRecord,
    transfer: Option<Transfer>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        FolderEntry, FolderOrderState, MediaMarker, MediaMetadata, MediaQuery, Tag, TagGroup,
        VideoDurationEntry,
    };
    use crate::services::library::{create, open_store};
    use crate::store::SqliteLibraryStore;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::Arc;
    use tempfile::TempDir;

    fn create_test_library(workspace: &TempDir) -> Library {
        let root = workspace.path().join("Library");
        create(root.to_str().unwrap(), "测试资源库").unwrap()
    }

    fn open_test_store(library: &Library) -> Arc<SqliteLibraryStore> {
        open_store(library).unwrap()
    }

    fn path_text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    fn workspace_path(workspace: &TempDir, relative: &str) -> PathBuf {
        let mut path = workspace.path().to_path_buf();
        for part in relative.split(['\\', '/']) {
            if !part.is_empty() {
                path.push(part);
            }
        }
        path
    }

    fn create_file(
        workspace: &TempDir,
        relative: &str,
        content: &[u8],
        timestamp: Option<SystemTime>,
    ) -> PathBuf {
        let path = workspace_path(workspace, relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, content).unwrap();

        if let Some(time) = timestamp {
            set_modified_time(&path, time);
        }

        path
    }

    fn set_modified_time(path: &Path, time: SystemTime) {
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_times(fs::FileTimes::new().set_modified(time))
            .unwrap();
    }

    fn utc_time(
        year: i64,
        month: u32,
        day: u32,
        hour: u32,
        minute: u32,
        second: u32,
    ) -> SystemTime {
        let days = days_from_civil(year, month, day);
        let seconds =
            days * 86_400 + i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second);
        UNIX_EPOCH + Duration::from_secs(seconds as u64)
    }

    fn read_string(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn query_all(store: &dyn LibraryBackend) -> Vec<MediaRecord> {
        store.query_media(&MediaQuery::default()).unwrap()
    }

    fn single_record(store: &dyn LibraryBackend) -> MediaRecord {
        let records = query_all(store);
        assert_eq!(records.len(), 1);
        records.into_iter().next().unwrap()
    }

    fn all_files(root: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut pending = vec![root.to_path_buf()];

        while let Some(directory) = pending.pop() {
            let Ok(entries) = fs::read_dir(&directory) else {
                continue;
            };

            for entry in entries {
                let entry = entry.unwrap();
                let file_type = entry.file_type().unwrap();

                if file_type.is_dir() {
                    pending.push(entry.path());
                } else if file_type.is_file() {
                    files.push(entry.path());
                }
            }
        }

        files.sort();
        files
    }

    fn is_data_path(path: &Path) -> bool {
        path.components().any(|component| match component {
            std::path::Component::Normal(name) => name
                .to_string_lossy()
                .eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME),
            _ => false,
        })
    }

    fn media_files(library: &Library) -> Vec<PathBuf> {
        all_files(Path::new(library.root_path()))
            .into_iter()
            .filter(|path| !is_data_path(path))
            .collect()
    }

    fn modified_second(path: &Path) -> i64 {
        let modified = fs::metadata(path).unwrap().modified().unwrap();
        epoch_second_floor(modified)
    }

    #[test]
    fn copy_mode_preserves_folder_structure_and_timestamps() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let timestamp = utc_time(2024, 4, 5, 6, 7, 8);
        let next_day = timestamp + Duration::from_secs(86_400);
        let source_folder = workspace_path(&workspace, "来源");
        let first_source = create_file(&workspace, r"来源\旅行\a.jpg", b"image-a", Some(timestamp));
        let second_source = create_file(
            &workspace,
            r"来源\旅行\sub\b.mp4",
            &[1, 2, 3, 4, 5],
            Some(next_day),
        );

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source_folder)],
                mode: ImportMode::Copy,
                target_folder: Some("导入".to_string()),
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 2);
        assert_eq!(result.skipped_count, 0);
        assert_eq!(result.failed_count, 0);
        assert!(result.errors.is_empty());

        let records = query_all(store.as_ref());
        assert_eq!(records.len(), 2);

        let first = records
            .iter()
            .find(|record| record.file_name == "a.jpg")
            .unwrap();
        assert_eq!(first.location_kind, MediaLocationKind::Library);
        assert_eq!(
            first.stored_path,
            Path::new("导入")
                .join("来源")
                .join("旅行")
                .join("a.jpg")
                .to_string_lossy()
        );
        assert_eq!(
            first.folder,
            Path::new("导入")
                .join("来源")
                .join("旅行")
                .to_string_lossy()
        );

        let second = records
            .iter()
            .find(|record| record.file_name == "b.mp4")
            .unwrap();
        assert_eq!(
            second.stored_path,
            Path::new("导入")
                .join("来源")
                .join("旅行")
                .join("sub")
                .join("b.mp4")
                .to_string_lossy()
        );
        assert_eq!(
            second.folder,
            Path::new("导入")
                .join("来源")
                .join("旅行")
                .join("sub")
                .to_string_lossy()
        );
        assert_eq!(second.kind, MediaKind::Video);

        let first_target = first.resolve_path(library.root_path()).unwrap();
        let second_target = second.resolve_path(library.root_path()).unwrap();

        assert!(first_target.is_file());
        assert!(second_target.is_file());
        assert_eq!(read_string(&first_target), "image-a");
        assert_eq!(fs::read(&second_target).unwrap(), vec![1, 2, 3, 4, 5]);
        assert_eq!(
            modified_second(&first_target),
            modified_second(&first_source)
        );
        assert_eq!(
            modified_second(&second_target),
            modified_second(&second_source)
        );
        assert_eq!(
            modified_second(&first_target),
            epoch_second_floor(timestamp)
        );
        assert_eq!(
            modified_second(&second_target),
            epoch_second_floor(next_day)
        );
        assert!(first_source.is_file());
        assert!(second_source.is_file());
    }

    #[test]
    fn reference_mode_copies_nothing_and_stores_absolute_paths() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let source = create_file(
            &workspace,
            r"外部\ref.jpg",
            b"referenced",
            Some(utc_time(2024, 1, 2, 3, 4, 5)),
        );
        let source_text = path_text(&source);

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![source_text.clone()],
                mode: ImportMode::Reference,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 1);

        let record = single_record(store.as_ref());
        assert_eq!(record.location_kind, MediaLocationKind::Referenced);
        assert_eq!(record.stored_path, source_text);
        assert_eq!(
            record.folder,
            path_text(Path::new(&source_text).parent().unwrap())
        );
        assert_eq!(record.resolve_path(library.root_path()).unwrap(), source);
        assert!(!Path::new(library.root_path()).join("ref.jpg").exists());
        assert!(media_files(&library).is_empty());
    }

    fn source_inside_library_is_registered_without_copying(mode: ImportMode) {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let source = create_file(
            &workspace,
            r"Library\子目录\inside.jpg",
            b"inside",
            Some(utc_time(2024, 2, 3, 4, 5, 6)),
        );

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source)],
                mode,
                target_folder: Some("导入".to_string()),
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 1);

        let record = single_record(store.as_ref());
        assert_eq!(record.location_kind, MediaLocationKind::Library);
        assert_eq!(
            record.stored_path,
            Path::new("子目录").join("inside.jpg").to_string_lossy()
        );
        assert_eq!(record.folder, "子目录");
        assert!(source.is_file());
        assert_eq!(media_files(&library).len(), 1);
    }

    #[test]
    fn source_inside_library_is_registered_without_copying_copy() {
        source_inside_library_is_registered_without_copying(ImportMode::Copy);
    }

    #[test]
    fn source_inside_library_is_registered_without_copying_reference() {
        source_inside_library_is_registered_without_copying(ImportMode::Reference);
    }

    #[test]
    fn source_inside_library_is_registered_without_copying_move() {
        source_inside_library_is_registered_without_copying(ImportMode::Move);
    }

    #[test]
    fn identical_existing_target_is_registered_without_copying() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let timestamp = utc_time(2024, 3, 4, 5, 6, 7);
        let source = create_file(&workspace, r"来源\a.jpg", b"same-content", Some(timestamp));
        let existing_target = create_file(
            &workspace,
            r"Library\a.jpg",
            b"same-content",
            Some(timestamp),
        );

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source)],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 1);
        assert_eq!(result.skipped_count, 0);

        let record = single_record(store.as_ref());
        assert_eq!(record.stored_path, "a.jpg");
        assert!(existing_target.is_file());
        assert_eq!(media_files(&library).len(), 1);
    }

    #[test]
    fn different_existing_target_is_renamed() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let old_timestamp = utc_time(2020, 1, 1, 0, 0, 0);
        let source = create_file(
            &workspace,
            r"来源\a.jpg",
            b"new-content",
            Some(utc_time(2024, 1, 1, 0, 0, 0)),
        );
        let existing = create_file(
            &workspace,
            r"Library\a.jpg",
            b"old-content",
            Some(old_timestamp),
        );

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source)],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 1);

        let record = single_record(store.as_ref());
        assert_eq!(record.stored_path, "a (1).jpg");

        let renamed = Path::new(library.root_path()).join("a (1).jpg");
        assert!(renamed.is_file());
        assert_eq!(read_string(&renamed), "new-content");
        assert_eq!(read_string(&existing), "old-content");
        assert_eq!(media_files(&library).len(), 2);
    }

    #[test]
    fn importing_the_same_source_twice_skips_the_second_import() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let source = create_file(
            &workspace,
            r"来源\a.jpg",
            b"content",
            Some(utc_time(2024, 1, 1, 0, 0, 0)),
        );
        let request = ImportRequest {
            source_paths: vec![path_text(&source)],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        };

        let first = import(
            &library,
            store.as_ref(),
            &request,
            None,
            &CancelToken::new(),
        )
        .unwrap();
        let second = import(
            &library,
            store.as_ref(),
            &request,
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(first.imported_count, 1);
        assert_eq!(second.imported_count, 0);
        assert_eq!(second.skipped_count, 1);
        assert_eq!(second.failed_count, 0);
        assert_eq!(query_all(store.as_ref()).len(), 1);
        assert_eq!(media_files(&library).len(), 1);
    }

    #[test]
    fn unsupported_files_and_data_directory_content_are_ignored() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let source_folder = workspace_path(&workspace, "来源");
        create_file(&workspace, r"来源\picture.jpg", b"picture", None);
        create_file(&workspace, r"来源\notes.txt", b"notes", None);
        create_file(&workspace, r"来源\.frameshelf\hidden.jpg", b"hidden", None);

        let candidates =
            enumerate_candidates(&[path_text(&source_folder)], true, &CancelToken::new()).unwrap();

        assert_eq!(
            candidates
                .iter()
                .map(|item| item.file_name.as_str())
                .collect::<Vec<_>>(),
            vec!["picture.jpg"]
        );

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source_folder)],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 1);
        assert_eq!(query_all(store.as_ref()).len(), 1);
        assert!(!media_files(&library).iter().any(|path| {
            path_text(path)
                .to_ascii_lowercase()
                .contains(Library::DATA_DIRECTORY_NAME)
        }));
        assert!(
            !Path::new(library.root_path())
                .join(".frameshelf")
                .join("hidden.jpg")
                .exists()
        );
    }

    #[test]
    fn enumerate_candidates_keeps_source_order_deduplicates_and_skips_missing_paths() {
        let workspace = tempfile::tempdir().unwrap();
        create_file(&workspace, r"集合一\b.jpg", b"b", None);
        create_file(&workspace, r"集合一\a.jpg", b"a", None);
        let nested = create_file(&workspace, r"集合一\子\c.png", b"c", None);
        create_file(&workspace, r"集合一\skip.txt", b"skip", None);

        let candidates = enumerate_candidates(
            &[
                path_text(&workspace_path(&workspace, "集合一")),
                path_text(&nested),
                path_text(&workspace_path(&workspace, "不存在")),
                path_text(&workspace_path(&workspace, r"集合一\skip.txt")),
            ],
            true,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(
            candidates
                .iter()
                .map(|item| item.file_name.as_str())
                .collect::<Vec<_>>(),
            vec!["a.jpg", "b.jpg", "c.png"]
        );
    }

    #[test]
    fn pre_cancelled_token_throws() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);
        let source = create_file(&workspace, r"来源\a.jpg", b"a", None);

        let cancel = CancelToken::new();
        cancel.cancel();

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source)],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: true,
            },
            None,
            &cancel,
        );

        assert!(matches!(result, Err(Error::Cancelled)));
    }

    #[test]
    fn progress_is_reported_for_every_file() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        create_file(&workspace, r"来源\a.jpg", b"12345", None);
        create_file(&workspace, r"来源\b.jpg", b"1234567890", None);

        let values: RefCell<Vec<ImportProgress>> = RefCell::new(Vec::new());
        let report = |progress: ImportProgress| values.borrow_mut().push(progress);

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&workspace_path(&workspace, "来源"))],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: true,
            },
            Some(&report),
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 2);

        let values = values.borrow();
        assert_eq!(values.len(), 2);

        let last = values.last().unwrap();
        assert_eq!(last.processed_files, 2);
        assert_eq!(last.total_files, 2);
        assert_eq!(last.total_bytes, 15);
        assert_eq!(last.copied_bytes, 15);
        assert_eq!(values[0].processed_files, 1);
        assert!(
            last.current_file
                .as_deref()
                .is_some_and(|name| !name.is_empty())
        );
    }

    #[test]
    fn reference_mode_reports_zero_total_bytes() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);
        let source = create_file(&workspace, r"外部\a.jpg", b"abc", None);

        let values: RefCell<Vec<ImportProgress>> = RefCell::new(Vec::new());
        let report = |progress: ImportProgress| values.borrow_mut().push(progress);

        import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source)],
                mode: ImportMode::Reference,
                target_folder: None,
                recursive: true,
            },
            Some(&report),
            &CancelToken::new(),
        )
        .unwrap();

        let values = values.borrow();
        let last = values.last().unwrap();
        assert_eq!(last.total_bytes, 0);
        assert_eq!(last.copied_bytes, 0);
        assert_eq!(last.total_files, 1);
    }

    #[test]
    fn move_mode_moves_files_and_removes_the_empty_source_folder() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let timestamp = utc_time(2024, 4, 5, 6, 7, 8);
        let next_day = timestamp + Duration::from_secs(86_400);
        let source_folder = workspace_path(&workspace, "来源");
        let first_source = create_file(&workspace, r"来源\旅行\a.jpg", b"image-a", Some(timestamp));
        let second_source = create_file(
            &workspace,
            r"来源\旅行\sub\b.mp4",
            &[1, 2, 3, 4, 5],
            Some(next_day),
        );

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source_folder)],
                mode: ImportMode::Move,
                target_folder: Some("导入".to_string()),
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 2);
        assert_eq!(result.skipped_count, 0);
        assert_eq!(result.failed_count, 0);
        assert!(result.errors.is_empty());
        assert!(!first_source.exists());
        assert!(!second_source.exists());
        assert!(!source_folder.exists());

        let records = query_all(store.as_ref());
        let first = records
            .iter()
            .find(|record| record.file_name == "a.jpg")
            .unwrap();
        let second = records
            .iter()
            .find(|record| record.file_name == "b.mp4")
            .unwrap();

        assert_eq!(
            first.stored_path,
            Path::new("导入")
                .join("来源")
                .join("旅行")
                .join("a.jpg")
                .to_string_lossy()
        );
        assert_eq!(
            second.stored_path,
            Path::new("导入")
                .join("来源")
                .join("旅行")
                .join("sub")
                .join("b.mp4")
                .to_string_lossy()
        );
        assert_eq!(
            read_string(&first.resolve_path(library.root_path()).unwrap()),
            "image-a"
        );
        assert_eq!(
            fs::read(second.resolve_path(library.root_path()).unwrap()).unwrap(),
            vec![1, 2, 3, 4, 5]
        );
        assert_eq!(
            modified_second(&first.resolve_path(library.root_path()).unwrap()),
            epoch_second_floor(timestamp)
        );
    }

    #[test]
    fn move_mode_never_scans_or_cleans_through_linked_directories() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let source_folder = workspace_path(&workspace, "来源");
        create_file(&workspace, r"来源\a.jpg", b"image", None);

        // 链接指向来源目录之外：其中的媒体不能被导入，其中的空目录也不能被清理。
        let outside = workspace_path(&workspace, "外部");
        create_file(&workspace, r"外部\secret.jpg", b"secret", None);
        fs::create_dir_all(outside.join("empty-sub")).unwrap();
        let link = source_folder.join("link");
        if std::os::windows::fs::symlink_dir(&outside, &link).is_err() {
            // 创建符号链接需要特权；没有特权时跳过本测试。
            return;
        }

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source_folder)],
                mode: ImportMode::Move,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 1);
        assert!(outside.join("secret.jpg").is_file());
        assert!(outside.join("empty-sub").is_dir());
        assert!(link.exists());
    }

    #[test]
    fn move_mode_keeps_source_folders_that_still_hold_other_files() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let source_folder = workspace_path(&workspace, "来源");
        let source = create_file(&workspace, r"来源\a.jpg", b"image", None);
        let other = create_file(&workspace, r"来源\notes.txt", b"notes", None);

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source_folder)],
                mode: ImportMode::Move,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 1);
        assert!(!source.exists());
        assert!(other.is_file());
        assert!(source_folder.is_dir());
        assert_eq!(media_files(&library).len(), 1);
    }

    #[test]
    fn move_mode_keeps_the_original_when_an_identical_file_exists() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let timestamp = utc_time(2024, 3, 4, 5, 6, 7);
        let source = create_file(&workspace, r"来源\a.jpg", b"same-content", Some(timestamp));
        create_file(
            &workspace,
            r"Library\a.jpg",
            b"same-content",
            Some(timestamp),
        );

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source)],
                mode: ImportMode::Move,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 1);
        assert_eq!(result.failed_count, 0);
        assert!(source.is_file());
        assert_eq!(media_files(&library).len(), 1);

        assert_eq!(result.errors.len(), 1);
        assert!(result.errors[0].contains("原文件保留在原位置"));

        let record = single_record(store.as_ref());
        assert_eq!(record.stored_path, "a.jpg");
    }

    #[test]
    fn move_mode_renames_when_the_target_name_is_taken() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let source = create_file(
            &workspace,
            r"来源\a.jpg",
            b"new-content",
            Some(utc_time(2024, 1, 1, 0, 0, 0)),
        );
        create_file(
            &workspace,
            r"Library\a.jpg",
            b"old-content",
            Some(utc_time(2020, 1, 1, 0, 0, 0)),
        );

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source)],
                mode: ImportMode::Move,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 1);
        assert!(!source.exists());

        let record = single_record(store.as_ref());
        assert_eq!(record.stored_path, "a (1).jpg");
        assert_eq!(
            read_string(&Path::new(library.root_path()).join("a (1).jpg")),
            "new-content"
        );
        assert_eq!(
            read_string(&Path::new(library.root_path()).join("a.jpg")),
            "old-content"
        );
    }

    #[test]
    fn move_mode_reports_a_file_that_cannot_be_moved() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let source = create_file(&workspace, r"来源\a.jpg", b"locked", None);
        // 可移植地模拟“目标位置无法写入”：在目标路径上放一个目录，
        // 使移动失败而源文件保持完好（旧版测试通过独占共享锁实现同一目的）。
        fs::create_dir(Path::new(library.root_path()).join("a.jpg")).unwrap();

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source)],
                mode: ImportMode::Move,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 0);
        assert_eq!(result.failed_count, 1);
        assert_eq!(result.errors.len(), 1);
        assert!(source.is_file());
        assert!(media_files(&library).is_empty());
    }

    #[test]
    fn cancellation_keeps_already_imported_items() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        create_file(&workspace, r"来源\a.jpg", b"aaaaa", None);
        create_file(&workspace, r"来源\b.jpg", b"bbbbb", None);

        let cancel = CancelToken::new();
        let reports: RefCell<Vec<ImportProgress>> = RefCell::new(Vec::new());
        let report = |progress: ImportProgress| {
            reports.borrow_mut().push(progress);
            cancel.cancel();
        };

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&workspace_path(&workspace, "来源"))],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: true,
            },
            Some(&report),
            &cancel,
        );

        assert!(matches!(result, Err(Error::Cancelled)));

        let records = query_all(store.as_ref());
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(record.file_name, "a.jpg");
        assert!(record.resolve_path(library.root_path()).unwrap().is_file());
        assert_eq!(reports.borrow().len(), 1);
        assert!(
            !Path::new(library.root_path())
                .join("来源")
                .join("b.jpg")
                .exists()
        );
        assert!(workspace_path(&workspace, r"来源\a.jpg").is_file());
        assert!(workspace_path(&workspace, r"来源\b.jpg").is_file());
    }

    #[test]
    fn non_recursive_scan_skips_subdirectories() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let source_folder = workspace_path(&workspace, "来源");
        create_file(&workspace, r"来源\top.jpg", b"top", None);
        create_file(&workspace, r"来源\sub\nested.jpg", b"nested", None);

        let shallow =
            enumerate_candidates(&[path_text(&source_folder)], false, &CancelToken::new()).unwrap();
        assert_eq!(
            shallow
                .iter()
                .map(|item| item.file_name.as_str())
                .collect::<Vec<_>>(),
            vec!["top.jpg"]
        );

        let deep =
            enumerate_candidates(&[path_text(&source_folder)], true, &CancelToken::new()).unwrap();
        assert_eq!(
            deep.iter()
                .map(|item| item.file_name.as_str())
                .collect::<Vec<_>>(),
            vec!["nested.jpg", "top.jpg"]
        );

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source_folder)],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: false,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 1);
        let record = single_record(store.as_ref());
        assert_eq!(record.file_name, "top.jpg");
        assert!(
            !Path::new(library.root_path())
                .join("来源")
                .join("sub")
                .join("nested.jpg")
                .exists()
        );
    }

    #[test]
    fn direct_file_inside_data_directory_is_excluded() {
        let workspace = tempfile::tempdir().unwrap();
        let hidden = create_file(&workspace, r"来源\.frameshelf\hidden.jpg", b"hidden", None);
        let upper = create_file(&workspace, r"来源\.FrameShelf\upper.jpg", b"upper", None);

        let candidates = enumerate_candidates(
            &[path_text(&hidden), path_text(&upper)],
            true,
            &CancelToken::new(),
        )
        .unwrap();

        assert!(candidates.is_empty());
    }

    #[test]
    fn same_named_sources_in_one_import_are_renamed_sequentially() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let first = create_file(
            &workspace,
            r"集合一\a.jpg",
            b"first",
            Some(utc_time(2024, 1, 1, 0, 0, 0)),
        );
        let second = create_file(
            &workspace,
            r"集合二\a.jpg",
            b"second",
            Some(utc_time(2024, 1, 2, 0, 0, 0)),
        );

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&first), path_text(&second)],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 2);

        let records = query_all(store.as_ref());
        assert_eq!(records.len(), 2);
        assert!(records.iter().any(|record| record.stored_path == "a.jpg"));
        assert!(
            records
                .iter()
                .any(|record| record.stored_path == "a (1).jpg")
        );
        assert_eq!(
            read_string(&Path::new(library.root_path()).join("a.jpg")),
            "first"
        );
        assert_eq!(
            read_string(&Path::new(library.root_path()).join("a (1).jpg")),
            "second"
        );
    }

    #[test]
    fn imports_are_written_in_batches_when_exceeding_batch_size() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let source_folder = workspace_path(&workspace, "批量");
        fs::create_dir_all(&source_folder).unwrap();
        let count = BATCH_SIZE + 5;

        for index in 0..count {
            create_file(
                &workspace,
                &format!(r"批量\{index:03}.jpg"),
                format!("content-{index}").as_bytes(),
                None,
            );
        }

        let reports: RefCell<Vec<ImportProgress>> = RefCell::new(Vec::new());
        let report = |progress: ImportProgress| reports.borrow_mut().push(progress);

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source_folder)],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: true,
            },
            Some(&report),
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, count as i32);
        assert_eq!(result.skipped_count, 0);
        assert_eq!(result.failed_count, 0);
        assert_eq!(query_all(store.as_ref()).len(), count);
        assert_eq!(media_files(&library).len(), count);

        let reports = reports.borrow();
        assert_eq!(reports.len(), count);
        let last = reports.last().unwrap();
        assert_eq!(last.processed_files, count as i32);
        assert_eq!(last.total_files, count as i32);
    }

    #[test]
    fn target_folder_ignores_blank_and_dot_segments() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let source = create_file(&workspace, r"来源\a.jpg", b"content", None);
        let request = ImportRequest {
            source_paths: vec![path_text(&source)],
            mode: ImportMode::Copy,
            target_folder: Some(r"导入\.\旅行\..\相册".to_string()),
            recursive: true,
        };

        let result = import(
            &library,
            store.as_ref(),
            &request,
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 1);
        let record = single_record(store.as_ref());
        assert_eq!(
            record.stored_path,
            Path::new("导入")
                .join("旅行")
                .join("相册")
                .join("a.jpg")
                .to_string_lossy()
        );

        // 空白目标文件夹回退到资源库根目录。
        let second_source = create_file(&workspace, r"来源\b.jpg", b"content-b", None);
        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&second_source)],
                mode: ImportMode::Copy,
                target_folder: Some("   ".to_string()),
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 1);
        let records = query_all(store.as_ref());
        assert!(records.iter().any(|record| record.stored_path == "b.jpg"));
    }

    #[test]
    fn cancelled_enumeration_returns_cancelled_error() {
        let workspace = tempfile::tempdir().unwrap();
        let source = create_file(&workspace, r"来源\a.jpg", b"a", None);
        let cancel = CancelToken::new();
        cancel.cancel();

        let result = enumerate_candidates(&[path_text(&source)], true, &cancel);

        assert!(matches!(result, Err(Error::Cancelled)));
    }

    #[test]
    fn timestamp_parsing_handles_legacy_offsets_and_fractions() {
        let legacy = "2024-04-05T06:07:08.1234567+00:00";
        let parsed = parse_timestamp(legacy).unwrap();
        assert_eq!(
            epoch_second_floor(parsed),
            epoch_second_floor(utc_time(2024, 4, 5, 6, 7, 8))
        );
        assert_eq!(format_utc_time(parsed), legacy);

        let zulu = parse_timestamp("2024-04-05T06:07:08Z").unwrap();
        assert_eq!(format_utc_time(zulu), "2024-04-05T06:07:08.0000000+00:00");

        let offset = parse_timestamp("2024-04-05T14:07:08+08:00").unwrap();
        assert_eq!(format_utc_time(offset), "2024-04-05T06:07:08.0000000+00:00");

        assert!(parse_timestamp("not-a-timestamp").is_none());
        assert!(parse_timestamp("2024-02-30T00:00:00Z").is_none());
    }

    #[test]
    fn same_size_and_time_but_different_content_is_not_treated_as_identical() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let timestamp = utc_time(2024, 3, 4, 5, 6, 7);
        let source = create_file(&workspace, r"来源\a.jpg", b"AAAA", Some(timestamp));
        let existing = create_file(&workspace, r"Library\a.jpg", b"BBBB", Some(timestamp));

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source)],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        // 大小与修改时间相同但内容不同：必须按重名冲突处理，不能跳过传输。
        assert_eq!(result.imported_count, 1);
        let record = single_record(store.as_ref());
        assert_eq!(record.stored_path, "a (1).jpg");
        assert_eq!(
            read_string(&Path::new(library.root_path()).join("a (1).jpg")),
            "AAAA"
        );
        assert_eq!(read_string(&existing), "BBBB");
    }

    #[test]
    fn same_content_with_different_sub_second_time_is_not_treated_as_identical() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        let timestamp = utc_time(2024, 3, 4, 5, 6, 7);
        let source = create_file(
            &workspace,
            r"来源\a.jpg",
            b"same-content",
            Some(timestamp + Duration::from_millis(300)),
        );
        let existing = create_file(
            &workspace,
            r"Library\a.jpg",
            b"same-content",
            Some(timestamp),
        );

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source)],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        // 同一秒内但时间戳不同：不能只凭“截断到秒”认定为相同文件。
        assert_eq!(result.imported_count, 1);
        let record = single_record(store.as_ref());
        assert_eq!(record.stored_path, "a (1).jpg");
        assert_eq!(read_string(&existing), "same-content");
    }

    /// `add_media` 始终失败的后端，用于验证写库失败时的补偿。
    struct FailingAddStore {
        inner: Arc<SqliteLibraryStore>,
    }

    macro_rules! delegate_backend {
        ($($method:ident($($arg:ident: $arg_ty:ty),*) -> $ret:ty;)*) => {
            $(
                fn $method(&self, $($arg: $arg_ty),*) -> $ret {
                    self.inner.$method($($arg),*)
                }
            )*
        };
    }

    impl LibraryBackend for FailingAddStore {
        fn library(&self) -> &Library {
            self.inner.library()
        }

        fn add_media(&self, _records: &[MediaRecord]) -> Result<Vec<MediaRecord>> {
            Err(Error::Other("磁盘已满".to_string()))
        }

        delegate_backend! {
            query_media(query: &MediaQuery) -> Result<Vec<MediaRecord>>;
            count_media(query: &MediaQuery) -> Result<usize>;
            query_videos_without_metadata(scope: &MediaQuery, after_id: i64, limit: i64) -> Result<Vec<MediaRecord>>;
            count_videos_without_metadata(scope: &MediaQuery) -> Result<usize>;
            query_video_durations(scope: &MediaQuery) -> Result<Vec<VideoDurationEntry>>;
            remove_media(media_ids: &[i64]) -> Result<()>;
            remove_media_in_folder(folder: &str) -> Result<Vec<i64>>;
            move_media(media_id: i64, stored_path: &str, folder: &str) -> Result<()>;
            rename_media(media_id: i64, stored_path: &str, file_name: &str) -> Result<()>;
            rename_folder(old_folder: &str, new_folder: &str) -> Result<usize>;
            get_folders() -> Result<Vec<FolderEntry>>;
            get_folder_order() -> Result<FolderOrderState>;
            save_folder_order(state: &FolderOrderState) -> Result<()>;
            get_rating_note() -> Result<String>;
            save_rating_note(note: &str) -> Result<()>;
            set_rating(media_ids: &[i64], rating: i32) -> Result<()>;
            get_tags() -> Result<Vec<Tag>>;
            create_tag(name: &str, group_id: Option<i64>) -> Result<Tag>;
            rename_tag(tag_id: i64, name: &str) -> Result<()>;
            delete_tag(tag_id: i64) -> Result<()>;
            get_tag_groups() -> Result<Vec<TagGroup>>;
            create_tag_group(name: &str) -> Result<TagGroup>;
            rename_tag_group(group_id: i64, name: &str) -> Result<()>;
            delete_tag_group(group_id: i64) -> Result<()>;
            set_tag_group(tag_id: i64, group_id: Option<i64>) -> Result<()>;
            get_all_media_tags() -> Result<HashMap<i64, Vec<Tag>>>;
            add_tag_to_media(media_ids: &[i64], tag_id: i64) -> Result<()>;
            remove_tag_from_media(media_ids: &[i64], tag_id: i64) -> Result<()>;
            get_metadata(media_id: i64) -> Result<Option<MediaMetadata>>;
            save_metadata(media_id: i64, metadata: &MediaMetadata) -> Result<()>;
            get_markers(media_id: i64) -> Result<Vec<MediaMarker>>;
            add_marker(media_id: i64, position_ms: i64, note: Option<&str>) -> Result<MediaMarker>;
            update_marker_note(marker_id: i64, note: Option<&str>) -> Result<()>;
            remove_marker(marker_id: i64) -> Result<()>;
        }
    }

    #[test]
    fn move_mode_restores_files_when_the_batch_cannot_be_written() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);
        let failing = FailingAddStore {
            inner: Arc::clone(&store),
        };

        let source_root = workspace_path(&workspace, "来源");
        let first = create_file(&workspace, r"来源\a.jpg", b"image-a", None);
        let second = create_file(&workspace, r"来源\旅行\b.mp4", b"video-b", None);

        let result = import(
            &library,
            &failing,
            &ImportRequest {
                source_paths: vec![path_text(&source_root)],
                mode: ImportMode::Move,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 0);
        assert_eq!(result.failed_count, 2);
        assert!(
            result
                .errors
                .iter()
                .all(|error| error.contains("写入资源库失败") && error.contains("文件已恢复原状")),
            "{:?}",
            result.errors
        );
        // 文件已移回原处，库内没有未登记的文件。
        assert_eq!(read_string(&first), "image-a");
        assert_eq!(read_string(&second), "video-b");
        assert!(media_files(&library).is_empty());
        assert!(query_all(store.as_ref()).is_empty());
    }

    #[test]
    fn copy_mode_removes_the_copy_when_the_batch_cannot_be_written() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);
        let failing = FailingAddStore {
            inner: Arc::clone(&store),
        };

        let source = create_file(&workspace, r"来源\a.jpg", b"image-a", None);

        let result = import(
            &library,
            &failing,
            &ImportRequest {
                source_paths: vec![path_text(&source)],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(result.imported_count, 0);
        assert_eq!(result.failed_count, 1);
        // 源文件完好，库内不留副本。
        assert_eq!(read_string(&source), "image-a");
        assert!(media_files(&library).is_empty());
        assert!(query_all(store.as_ref()).is_empty());
    }

    #[test]
    fn target_folder_inside_the_data_directory_is_rejected() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);
        let source = create_file(&workspace, r"来源\a.jpg", b"image-a", None);

        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&source)],
                mode: ImportMode::Copy,
                target_folder: Some(r"导入\.frameshelf".to_string()),
                recursive: true,
            },
            None,
            &CancelToken::new(),
        );

        assert!(matches!(result, Err(Error::Invalid(_))), "{result:?}");
        assert!(media_files(&library).is_empty());
    }

    #[test]
    fn recovery_journal_rolls_back_unregistered_imports_and_keeps_committed_ones() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);

        // 已成功导入并登记的库存文件：恢复时绝不能被删除。
        let committed_source = create_file(&workspace, r"来源\committed.jpg", b"committed", None);
        let result = import(
            &library,
            store.as_ref(),
            &ImportRequest {
                source_paths: vec![path_text(&committed_source)],
                mode: ImportMode::Copy,
                target_folder: None,
                recursive: true,
            },
            None,
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(result.imported_count, 1);
        let committed = single_record(store.as_ref());
        let committed_target = committed.resolve_path(library.root_path()).unwrap();
        assert!(committed_target.is_file());

        // 未登记且留在库内的副本。
        let copy_source = create_file(&workspace, r"来源\copy.jpg", b"copy-source", None);
        let copy_target = Path::new(library.root_path())
            .join("rollback")
            .join("copy.jpg");
        fs::create_dir_all(copy_target.parent().unwrap()).unwrap();
        fs::write(&copy_target, b"unregistered-copy").unwrap();

        // 已被移走、但尚未写入记录的源文件。
        let moved_source = workspace_path(&workspace, r"来源\moved.jpg");
        let moved_target = Path::new(library.root_path())
            .join("rollback")
            .join("moved.jpg");
        fs::write(&moved_target, b"moved-bytes").unwrap();

        let journal_path = library.data_directory().join("import-test-recovery.jsonl");
        let entry_for = |mode: ImportMode, source: &str, stored: &str, target: &Path| {
            let metadata = fs::metadata(target).unwrap();
            let modified = metadata
                .modified()
                .unwrap()
                .duration_since(UNIX_EPOCH)
                .unwrap();
            ImportJournalEntry {
                mode,
                source: source.to_string(),
                stored_path: stored.to_string(),
                size: metadata.len(),
                modified_secs: modified.as_secs(),
                modified_nanos: modified.subsec_nanos(),
            }
        };
        let entries = [
            entry_for(
                ImportMode::Copy,
                &path_text(&committed_source),
                &committed.stored_path,
                &committed_target,
            ),
            entry_for(
                ImportMode::Copy,
                &path_text(&copy_source),
                &Path::new("rollback").join("copy.jpg").to_string_lossy(),
                &copy_target,
            ),
            entry_for(
                ImportMode::Move,
                &path_text(&moved_source),
                &Path::new("rollback").join("moved.jpg").to_string_lossy(),
                &moved_target,
            ),
        ];
        let text = entries
            .iter()
            .map(|entry| serde_json::to_string(entry).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&journal_path, format!("{text}\n")).unwrap();

        let errors = recover_pending_imports(&library, store.as_ref());
        assert!(errors.is_empty(), "{errors:?}");
        assert!(committed_target.is_file(), "已登记文件必须保留");
        assert!(!copy_target.exists(), "未登记的复制副本必须删除");
        assert!(!moved_target.exists(), "未登记的移动目标必须移走");
        assert_eq!(fs::read(&moved_source).unwrap(), b"moved-bytes");
        assert_eq!(query_all(store.as_ref()).len(), 1);
        assert!(!journal_path.exists(), "恢复成功后应删除日志");
    }

    #[test]
    fn recovery_journal_never_deletes_external_file_with_mismatched_metadata() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_test_store(&library);
        let source = create_file(&workspace, r"来源\race.jpg", b"ours", None);

        let target = Path::new(library.root_path())
            .join("rollback")
            .join("race.jpg");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, b"external-content").unwrap();

        let journal_path = library.data_directory().join("import-test-race.jsonl");
        let entry = ImportJournalEntry {
            mode: ImportMode::Copy,
            source: path_text(&source),
            stored_path: Path::new("rollback")
                .join("race.jpg")
                .to_string_lossy()
                .into_owned(),
            size: 999,
            modified_secs: 1,
            modified_nanos: 0,
        };
        fs::write(
            &journal_path,
            format!("{}\n", serde_json::to_string(&entry).unwrap()),
        )
        .unwrap();

        let errors = recover_pending_imports(&library, store.as_ref());
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(fs::read(&target).unwrap(), b"external-content");
        assert!(!journal_path.exists());
    }
}
