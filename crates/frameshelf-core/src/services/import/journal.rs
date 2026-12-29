use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{ImportMode, Library, MediaLocationKind, MediaQuery};
use crate::services::file_ops;
use crate::services::path_guard;
use crate::traits::LibraryBackend;

use super::paths::path_key;

/// 导入日志文件名前缀/后缀；每条已开始但尚未确认落库传输都会在传输前追加并落盘。
const IMPORT_JOURNAL_PREFIX: &str = "import-";
const IMPORT_JOURNAL_SUFFIX: &str = ".jsonl";

static IMPORT_JOURNAL_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 导入日志中的一条记录：记录传输的源路径、资源库内相对路径与模式，供崩溃后回滚。
///
/// 同时记录源文件大小与修改时间，恢复时只处理元数据吻合的文件，避免把外部竞态创建的同名
/// 合法文件误当成未登记副本删除或移走。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct ImportJournalEntry {
    pub(super) mode: ImportMode,
    pub(super) source: String,
    pub(super) stored_path: String,
    pub(super) size: u64,
    pub(super) modified_secs: u64,
    pub(super) modified_nanos: u32,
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
pub(super) struct ImportJournal {
    path: PathBuf,
    file: Option<File>,
    preserve: bool,
}

impl ImportJournal {
    pub(super) fn create(library: &Library) -> Result<Self> {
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

    pub(super) fn record(
        &mut self,
        mode: ImportMode,
        source: &Path,
        stored_path: &str,
    ) -> io::Result<()> {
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

    pub(super) fn preserve_for_recovery(&mut self) {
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
