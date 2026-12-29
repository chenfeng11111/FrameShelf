use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::models::Library;
use crate::services::path_guard;
use crate::traits::LibraryBackend;

use super::shared::delete_thumbnails;

/// 删除操作的事前日志前缀/后缀：回收站删除成功但记录移除前崩溃时据此补齐。
const PENDING_DELETE_PREFIX: &str = "pending-delete-";
const PENDING_DELETE_SUFFIX: &str = ".jsonl";
static DELETE_JOURNAL_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(super) enum PendingDeleteEntry {
    Folder { folder: String },
    Media { id: i64, stored_path: String },
}

/// 删除操作的事前日志：先落盘“将删除哪些路径”，回收站成功后再删记录并移除日志。
/// 崩溃/记录删除失败时日志保留，下次打开资源库据磁盘是否已消失补齐记录。
pub(super) struct PendingDeleteJournal {
    path: PathBuf,
    file: Option<fs::File>,
    pub(super) preserve: bool,
}

impl PendingDeleteJournal {
    pub(super) fn create(library: &Library) -> Result<Self> {
        let directory = library.data_directory();
        fs::create_dir_all(&directory)?;
        for _ in 0..16 {
            let sequence = DELETE_JOURNAL_COUNTER.fetch_add(1, Ordering::Relaxed);
            let millis = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_millis())
                .unwrap_or(0);
            let path = directory.join(format!(
                "{PENDING_DELETE_PREFIX}{}-{millis}-{sequence}{PENDING_DELETE_SUFFIX}",
                std::process::id()
            ));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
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
        Err(Error::Other("无法创建删除恢复日志".to_string()))
    }

    fn record(&mut self, entry: PendingDeleteEntry) -> Result<()> {
        let mut line = serde_json::to_string(&entry)
            .map_err(|error| Error::Other(format!("无法序列化删除恢复日志：{error}")))?;
        line.push('\n');
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| Error::Other("删除恢复日志文件不可用".to_string()))?;
        file.write_all(line.as_bytes())?;
        file.flush()?;
        file.sync_data()?;
        Ok(())
    }

    pub(super) fn record_folder(&mut self, folder: &str) -> Result<()> {
        self.record(PendingDeleteEntry::Folder {
            folder: folder.to_string(),
        })
    }

    pub(super) fn record_media(&mut self, id: i64, stored_path: &str) -> Result<()> {
        self.record(PendingDeleteEntry::Media {
            id,
            stored_path: stored_path.to_string(),
        })
    }
}

impl Drop for PendingDeleteJournal {
    fn drop(&mut self) {
        self.file.take();
        if !self.preserve
            && let Err(error) = fs::remove_file(&self.path)
            && error.kind() != io::ErrorKind::NotFound
        {
            eprintln!(
                "FrameShelf: failed to remove delete journal {}: {error}",
                self.path.display()
            );
        }
    }
}

/// 补齐上次删除操作在“文件已进回收站、记录尚未移除”之间中断留下的记录。
///
/// 只处理磁盘上已不存在对应路径的条目；仍在磁盘上的条目保留记录。返回遇到的错误说明。
pub fn recover_pending_deletes(library: &Library, store: &dyn LibraryBackend) -> Vec<String> {
    let directory = library.data_directory();
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            return vec![format!(
                "无法读取删除恢复日志目录 {}：{error}",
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
                        name.starts_with(PENDING_DELETE_PREFIX)
                            && name.ends_with(PENDING_DELETE_SUFFIX)
                    })
                    .unwrap_or(false)
        })
        .collect();
    journals.sort();
    let mut errors = Vec::new();
    for journal in journals {
        let had_errors = recover_pending_delete_journal(library, store, &journal, &mut errors);
        if !had_errors && let Err(error) = fs::remove_file(&journal) {
            errors.push(format!(
                "无法删除已处理的删除恢复日志 {}：{error}",
                journal.display()
            ));
        }
    }
    errors
}

fn recover_pending_delete_journal(
    library: &Library,
    store: &dyn LibraryBackend,
    journal: &Path,
    errors: &mut Vec<String>,
) -> bool {
    let text = match fs::read_to_string(journal) {
        Ok(text) => text,
        Err(error) => {
            errors.push(format!(
                "无法读取删除恢复日志 {}：{error}",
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
        let entry: PendingDeleteEntry = match serde_json::from_str(line) {
            Ok(entry) => entry,
            Err(error) => {
                errors.push(format!("删除恢复日志包含无法解析的记录：{error}"));
                had_errors = true;
                continue;
            }
        };
        let result: Result<()> = (|| match &entry {
            PendingDeleteEntry::Folder { folder } => {
                if !path_guard::is_safe_stored_path(folder) {
                    Err(Error::Other(format!(
                        "删除恢复日志包含不安全文件夹：{folder}"
                    )))
                } else {
                    let path = Path::new(library.root_path()).join(folder);
                    if path.exists() {
                        Ok(())
                    } else {
                        let removed = store.remove_media_in_folder(folder)?;
                        delete_thumbnails(library, &removed);
                        Ok(())
                    }
                }
            }
            PendingDeleteEntry::Media { id, stored_path } => {
                match path_guard::resolve_library_record_path(library, stored_path) {
                    Some(path) if path.exists() => Ok(()),
                    Some(_) => {
                        store.remove_media(&[*id])?;
                        delete_thumbnails(library, &[*id]);
                        Ok(())
                    }
                    None => Err(Error::Other(format!(
                        "删除恢复日志包含不安全路径：{stored_path}"
                    ))),
                }
            }
        })();
        if let Err(error) = result {
            errors.push(format!("补齐删除记录失败：{error}"));
            had_errors = true;
        }
    }
    had_errors
}
