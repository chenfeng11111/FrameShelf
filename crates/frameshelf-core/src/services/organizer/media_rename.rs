use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{
    BatchRenameResult, Library, MediaLocationKind, MediaOperationProgress, MediaRecord,
};
use crate::rules::batch_rename::{self, Source};
use crate::services::{file_ops, path_guard};
use crate::traits::LibraryBackend;

use super::names::{list_entry_names, validate_file_name, windows_extension, windows_stem};
use super::shared::{
    eq_ignore_case, error_text, normalize_path, path_text, report_progress, try_move_back,
};

/// 重命名磁盘上的资源库文件并更新其记录。
///
/// `new_name` 是不含扩展名的文件名，扩展名保持不变；返回新的资源库相对路径。
/// 外部引用文件位于资源库之外，会被拒绝；磁盘上缺失的文件返回 [`Error::NotFound`]；
/// 目标已存在时拒绝；仅改变大小写时允许。若写库失败，文件会被改回原名再返回错误。
pub fn rename_media(
    library: &Library,
    store: &dyn LibraryBackend,
    record: &MediaRecord,
    new_name: &str,
    cancel: &CancelToken,
) -> Result<String> {
    cancel.check()?;

    if record.location_kind != MediaLocationKind::Library {
        return Err(Error::Invalid(
            "外部引用的文件保留在原位置，不能重命名。".to_string(),
        ));
    }

    let base_name = new_name.trim();
    let extension = windows_extension(&record.file_name);
    validate_file_name(base_name, extension)?;

    let new_file_name = format!("{base_name}{extension}");
    let Some(source_path) = path_guard::resolve_library_record_path(library, &record.stored_path)
    else {
        return Err(Error::Invalid("源文件不在资源库内。".to_string()));
    };
    let source_text = path_text(&source_path);

    if !source_path.is_file() {
        return Err(Error::NotFound(format!(
            "文件“{}”不存在。",
            record.file_name
        )));
    }

    if new_file_name == record.file_name {
        return Ok(record.stored_path.clone());
    }

    let directory = source_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(library.root_path()));
    let target_path = normalize_path(&directory.join(&new_file_name));
    let target_text = path_text(&target_path);

    if !path_guard::is_within_library(library, &target_path) {
        return Err(Error::Invalid("目标文件不在资源库内。".to_string()));
    }

    // 在 Windows 上，仅改变大小写的重命名会把目标报告为已存在，因为两个路径指向同一个
    // 文件；这种情况仍然必须放行。
    let case_only_change = eq_ignore_case(&source_text, &target_text);

    if !case_only_change && target_path.is_dir() {
        return Err(Error::Invalid(format!("文件夹“{new_file_name}”已存在。")));
    }

    if !case_only_change && target_path.is_file() {
        return Err(Error::Invalid(format!("文件“{new_file_name}”已存在。")));
    }

    rename_file_core(
        library,
        store,
        record,
        &source_path,
        &target_path,
        &source_path,
        cancel,
    )
}

/// 用一个输入的名称重命名多个资源库文件，规则与 Windows 资源管理器的多选重命名一致。
///
/// 每个文件按给定顺序编号为「name (1)」「name (2)」…，各自保留原有扩展名；若名称本身已以
/// 括号数字结尾，则从该数字继续编号；文件夹中仍被占用的名称会被跳过。外部引用计为已跳过，
/// 磁盘上缺失的文件记为失败且不占用编号。动任何文件之前会先校验整批目标名称，非法或过长时
/// 拒绝整批操作；单个文件失败会改回原名并继续处理其余文件。进度回调接收已处理的记录数，
/// 包括跳过和失败的记录。
pub fn rename_media_batch(
    library: &Library,
    store: &dyn LibraryBackend,
    records: &[MediaRecord],
    new_name: &str,
    progress: Option<&dyn Fn(MediaOperationProgress)>,
    cancel: &CancelToken,
) -> Result<BatchRenameResult> {
    // 旧版经 Task.Run(..., cancellationToken) 启动整批处理；令牌已取消时不进入处理。
    cancel.check()?;

    let total = records.len();
    let mut skipped = 0_usize;
    let mut failed = 0_usize;
    let mut renamed = 0_usize;
    let mut completed = 0_usize;
    let mut errors = Vec::new();
    let mut entries: Vec<BatchRenameEntry<'_>> = Vec::with_capacity(records.len());

    report_progress(progress, total, 0);

    // 先挑出可以重命名的记录。外部引用的文件不归我们改动，
    // 已经消失的文件也无法被赋予新名字，因此这两类都不纳入本次计划。
    for record in records {
        cancel.check()?;

        if record.location_kind != MediaLocationKind::Library {
            skipped += 1;
            completed += 1;
            report_progress(progress, total, completed);
            continue;
        }

        let Some(source_path) =
            path_guard::resolve_library_record_path(library, &record.stored_path)
        else {
            failed += 1;
            errors.push(format!("{}：源文件不在资源库内。", record.file_name));
            completed += 1;
            report_progress(progress, total, completed);
            continue;
        };

        if !source_path.is_file() {
            failed += 1;
            errors.push(format!("{}：文件不存在。", record.file_name));
            completed += 1;
            report_progress(progress, total, completed);
            continue;
        }

        let folder = source_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(library.root_path()));

        entries.push(BatchRenameEntry {
            record,
            source_path,
            folder,
        });
    }

    if entries.is_empty() {
        return Ok(BatchRenameResult {
            renamed_count: 0,
            skipped_count: skipped,
            failed_count: failed,
            errors,
        });
    }

    let base_name = new_name.trim();

    // 用户输入的名称按扩展名各校验一次；追加的编号只会多出几个字符，
    // 而且下面在真正改动任何文件之前，还会把计划中的每个名称再校验一遍。
    for entry in &entries {
        validate_file_name(base_name, windows_extension(&entry.record.file_name))?;
    }

    let mut folder_entries: HashMap<String, Vec<String>> = HashMap::new();

    for entry in &entries {
        let key = path_text(&entry.folder);

        if let std::collections::hash_map::Entry::Vacant(slot) = folder_entries.entry(key) {
            let names = list_entry_names(&entry.folder)?;
            slot.insert(names);
        }
    }

    let sources: Vec<Source> = entries
        .iter()
        .map(|entry| Source::new(path_text(&entry.folder), entry.record.file_name.clone()))
        .collect();

    let targets = batch_rename::build_targets(&sources, base_name, &folder_entries)
        .map_err(|error| Error::Other(error.to_string()))?;

    // 在改动任何文件之前，会先把计划中的每个名称校验一遍，这样某个名称对它的扩展名来说
    // 过长时，会直接拒绝整批处理，而不是执行到一半才失败。
    let mut target_paths = Vec::with_capacity(entries.len());

    for (entry, target) in entries.iter().zip(&targets) {
        validate_file_name(
            windows_stem(&target.file_name),
            windows_extension(&target.file_name),
        )?;

        let target_path = normalize_path(&entry.folder.join(&target.file_name));

        if !path_guard::is_within_library(library, &target_path) {
            return Err(Error::Invalid("目标文件不在资源库内。".to_string()));
        }

        target_paths.push(target_path);
    }

    for (entry, target_path) in entries.iter().zip(&target_paths) {
        cancel.check()?;

        // 该计划绝不会占用批次中后续文件仍持有的名称，
        // 已经使用目标名称的文件则保持不动；因此按这个顺序重命名
        // 既不会覆盖文件，也不会让两条记录共用同一路径。
        if path_text(&entry.source_path) == path_text(target_path) {
            renamed += 1;
            completed += 1;
            report_progress(progress, total, completed);
            continue;
        }

        match rename_file_core(
            library,
            store,
            entry.record,
            &entry.source_path,
            target_path,
            &entry.source_path,
            cancel,
        ) {
            Ok(_) => renamed += 1,
            Err(Error::Cancelled) => {
                report_progress(progress, total, completed + 1);
                return Err(Error::Cancelled);
            }
            Err(error) => {
                failed += 1;
                errors.push(error_text(&error));
            }
        }

        completed += 1;
        report_progress(progress, total, completed);
    }

    Ok(BatchRenameResult {
        renamed_count: renamed,
        skipped_count: skipped,
        failed_count: failed,
        errors,
    })
}

/// 批量重命名计划中的一个文件：它的记录、当前所在位置以及它所属的文件夹。
struct BatchRenameEntry<'a> {
    record: &'a MediaRecord,
    source_path: PathBuf,
    folder: PathBuf,
}

/// 移动资源库中的文件并重写它的记录。当记录无法写入时，文件会被移回
/// `restore_path`，也就是操作前使用的名称，从而绝不会停留在数据库不知晓的位置。
fn rename_file_core(
    library: &Library,
    store: &dyn LibraryBackend,
    record: &MediaRecord,
    source_path: &Path,
    target_path: &Path,
    restore_path: &Path,
    cancel: &CancelToken,
) -> Result<String> {
    let new_file_name = target_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let source_text = path_text(source_path);
    let target_text = path_text(target_path);

    // 源与目标都必须确认位于资源库内（含目录联接/符号链接解析后的真实路径）。
    if !path_guard::is_within_library(library, source_path)
        || !path_guard::is_within_library(library, target_path)
    {
        return Err(Error::Other(format!(
            "无法重命名“{}”：源文件或目标文件不在资源库内。",
            record.file_name
        )));
    }

    // std::fs::rename 在 Windows 上会替换已存在的目标；旧版 File.Move 则拒绝覆盖。
    // 调用方通常已在前面检查过，这里再保护一次，避免在计划与执行之间出现同名文件时被覆盖。
    let case_only_change = source_text != target_text && eq_ignore_case(&source_text, &target_text);

    if source_text != target_text && !case_only_change && target_path.exists() {
        return Err(Error::Other(format!(
            "无法重命名“{}”：目标文件已存在。",
            record.file_name
        )));
    }

    let move_result = if case_only_change {
        // 两个路径指向同一个文件：重命名只改变大小写，不会覆盖别的内容。
        cancel.check()?;
        fs::rename(source_path, target_path).map_err(Error::Io)
    } else if source_text == target_text {
        Ok(())
    } else {
        // 原子地拒绝已存在的目标；取消时返回 Cancelled 而不是“无法重命名”。
        file_ops::move_file_no_replace(source_path, target_path, cancel)
    };

    if let Err(Error::Cancelled) = move_result {
        return Err(Error::Cancelled);
    }

    if let Err(error) = move_result {
        return Err(Error::Other(format!(
            "无法重命名“{}”：{}",
            record.file_name,
            error_text(&error)
        )));
    }

    let result: Result<String> = (|| {
        let Some(stored_path) = library.try_get_relative_path(&target_text) else {
            return Err(Error::Other("无法计算重命名后的文件路径。".to_string()));
        };

        cancel.check()?;
        store.rename_media(record.id, &stored_path, &new_file_name)?;
        Ok(stored_path)
    })();

    match result {
        Ok(stored_path) => Ok(stored_path),
        Err(Error::Cancelled) => {
            // 未能更新的记录不能指向已不存在的文件。
            try_move_back(target_path, restore_path);
            Err(Error::Cancelled)
        }
        Err(error) => {
            // 未能更新的记录不能指向已不存在的文件。
            let restored = try_move_back(target_path, restore_path);
            let reason = error_text(&error);

            Err(Error::Other(if restored {
                format!("文件“{new_file_name}”的记录更新失败，已恢复原名：{reason}")
            } else {
                format!("文件已改名为“{new_file_name}”，但记录更新失败，且无法恢复原名：{reason}")
            }))
        }
    }
}
