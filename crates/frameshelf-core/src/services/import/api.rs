use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{ImportMode, ImportProgress, ImportRequest, ImportResult, Library, MediaItem};
use crate::traits::LibraryBackend;

use super::journal::ImportJournal;
use super::plan::{build_plans, enumerate_candidates_core};
use super::source_cleanup::remove_empty_source_directories;
use super::transfer::{BATCH_SIZE, PendingRecord, flush_batch, process_plan};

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
