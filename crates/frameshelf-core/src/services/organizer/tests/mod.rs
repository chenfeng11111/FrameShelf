use super::delete_journal::PendingDeleteEntry;
use super::folder_rename::{
    FolderRenamePhase, PendingFolderRename, move_directory, pending_rename_path,
    write_pending_rename,
};
use super::names::{MAX_FOLDER_NAME_LENGTH, validate_file_name, validate_folder_name};
use super::*;

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{
    FolderOrderState, FolderSortMode, Library, MediaKind, MediaLocationKind,
    MediaOperationProgress, MediaQuery, MediaRecord,
};
use crate::rules::folder_tree::{pin_first, remove_from_order, rename_in_order};
use crate::services::library;
use crate::store::SqliteLibraryStore;
use crate::traits::{DeleteOutcome, LibraryBackend, RecycleBin};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

mod delete_folder_ops;
mod delete_media_ops;
mod find_missing;
mod folder_ops;
mod folder_order;
mod move_ops;
mod pending_delete;
mod rename_batch;
mod rename_folder_ops;
mod rename_single;

const TIMESTAMP: &str = "2024-01-01T00:00:00.0000000+00:00";

fn create_test_library(workspace: &TempDir) -> Library {
    let root = workspace.path().join("Library");
    let root_text = root.to_string_lossy().into_owned();
    library::create(&root_text, "测试资源库").unwrap()
}

fn open_test_store(library_model: &Library) -> Arc<SqliteLibraryStore> {
    library::open_store(library_model).unwrap()
}

fn create_file(workspace: &TempDir, relative: &str, content: &str) -> PathBuf {
    let full_path = workspace.path().join(relative);

    if let Some(parent) = full_path.parent() {
        fs::create_dir_all(parent).unwrap();
    }

    fs::write(&full_path, content).unwrap();
    full_path
}

fn join_path(parts: &[&str]) -> String {
    let mut path = PathBuf::new();

    for part in parts {
        path.push(part);
    }

    path.to_string_lossy().into_owned()
}

fn library_record(stored_path: &str, file_name: &str) -> MediaRecord {
    let folder = Path::new(stored_path)
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default();

    MediaRecord {
        id: 0,
        location_kind: MediaLocationKind::Library,
        stored_path: stored_path.to_string(),
        folder,
        file_name: file_name.to_string(),
        kind: MediaKind::Image,
        size_bytes: 100,
        last_write_time: TIMESTAMP.to_string(),
        imported_at: TIMESTAMP.to_string(),
        rating: 0,
    }
}

fn referenced_record(full_path: &Path) -> MediaRecord {
    MediaRecord {
        id: 0,
        location_kind: MediaLocationKind::Referenced,
        stored_path: full_path.to_string_lossy().into_owned(),
        folder: full_path
            .parent()
            .map(|parent| parent.to_string_lossy().into_owned())
            .unwrap_or_default(),
        file_name: full_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        kind: MediaKind::Image,
        size_bytes: 100,
        last_write_time: TIMESTAMP.to_string(),
        imported_at: TIMESTAMP.to_string(),
        rating: 0,
    }
}

fn run_with_progress<T>(
    run: impl FnOnce(&dyn Fn(MediaOperationProgress)) -> T,
) -> (T, Vec<MediaOperationProgress>) {
    let values = RefCell::new(Vec::new());
    let sink = |progress: MediaOperationProgress| values.borrow_mut().push(progress);
    let result = run(&sink);
    let collected = values.into_inner();
    (result, collected)
}

fn assert_invalid_message<T: std::fmt::Debug>(result: Result<T>, expected: &str) {
    match result {
        Err(Error::Invalid(message)) => assert_eq!(message, expected),
        other => panic!("expected Invalid({expected:?}), got {other:?}"),
    }
}

fn assert_invalid_contains<T: std::fmt::Debug>(result: Result<T>, needle: &str) {
    match result {
        Err(Error::Invalid(message)) => {
            assert!(
                message.contains(needle),
                "expected invalid message to contain {needle:?}, got {message:?}"
            );
        }
        other => panic!("expected Invalid containing {needle:?}, got {other:?}"),
    }
}

fn assert_invalid<T: std::fmt::Debug>(result: Result<T>) {
    assert!(
        matches!(result, Err(Error::Invalid(_))),
        "expected Invalid, got {result:?}"
    );
}

fn assert_other_contains<T: std::fmt::Debug>(result: Result<T>, needle: &str) {
    match result {
        Err(Error::Other(message)) => {
            assert!(
                message.contains(needle),
                "expected Other message to contain {needle:?}, got {message:?}"
            );
        }
        other => panic!("expected Other containing {needle:?}, got {other:?}"),
    }
}

fn assert_not_found_contains<T: std::fmt::Debug>(result: Result<T>, needle: &str) {
    match result {
        Err(Error::NotFound(message)) => {
            assert!(
                message.contains(needle),
                "expected not found message to contain {needle:?}, got {message:?}"
            );
        }
        other => panic!("expected NotFound containing {needle:?}, got {other:?}"),
    }
}

#[derive(Clone, Copy)]
enum RecycleFailure {
    None,
    Other(&'static str),
    NotFound,
    NotFoundIo,
    Cancelled,
}

/// 记录所请求删除路径的回收站假实现；正常模式下真正删除临时文件/目录。
#[derive(Clone)]
struct RecordingRecycleBin {
    files: Arc<Mutex<Vec<PathBuf>>>,
    folders: Arc<Mutex<Vec<PathBuf>>>,
    failure: RecycleFailure,
}

impl RecordingRecycleBin {
    fn new() -> Self {
        Self {
            files: Arc::default(),
            folders: Arc::default(),
            failure: RecycleFailure::None,
        }
    }

    fn failing(message: &'static str) -> Self {
        Self {
            failure: RecycleFailure::Other(message),
            ..Self::new()
        }
    }

    fn missing() -> Self {
        Self {
            failure: RecycleFailure::NotFound,
            ..Self::new()
        }
    }

    fn missing_io() -> Self {
        Self {
            failure: RecycleFailure::NotFoundIo,
            ..Self::new()
        }
    }

    fn cancelled() -> Self {
        Self {
            failure: RecycleFailure::Cancelled,
            ..Self::new()
        }
    }

    fn files(&self) -> Vec<PathBuf> {
        self.files.lock().unwrap().clone()
    }

    fn folders(&self) -> Vec<PathBuf> {
        self.folders.lock().unwrap().clone()
    }
}

impl RecycleBin for RecordingRecycleBin {
    fn send_to_recycle_bin(&self, path: &Path, cancel: &CancelToken) -> Result<DeleteOutcome> {
        cancel.check()?;

        match self.failure {
            RecycleFailure::None => {}
            RecycleFailure::Other(message) => return Err(Error::Other(message.to_string())),
            RecycleFailure::NotFound => {
                return Err(Error::NotFound("找不到文件。".to_string()));
            }
            RecycleFailure::NotFoundIo => {
                return Err(Error::Io(io::Error::new(
                    io::ErrorKind::NotFound,
                    "找不到文件。",
                )));
            }
            RecycleFailure::Cancelled => return Err(Error::Cancelled),
        }

        if path.is_dir() {
            self.folders.lock().unwrap().push(path.to_path_buf());
            fs::remove_dir_all(path)?;
        } else {
            self.files.lock().unwrap().push(path.to_path_buf());
            fs::remove_file(path)?;
        }

        Ok(DeleteOutcome::Recycled)
    }
}
