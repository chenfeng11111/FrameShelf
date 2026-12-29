use super::journal::ImportJournalEntry;
use super::timestamp::{days_from_civil, epoch_second_floor, parse_timestamp};
use super::transfer::BATCH_SIZE;
use super::*;

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{
    FolderEntry, FolderOrderState, ImportMode, ImportProgress, ImportRequest, Library, MediaKind,
    MediaLocationKind, MediaMarker, MediaMetadata, MediaQuery, MediaRecord, Tag, TagGroup,
    VideoDurationEntry,
};
use crate::services::library::{create, format_utc_time, open_store};
use crate::store::SqliteLibraryStore;
use crate::traits::LibraryBackend;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tempfile::TempDir;

mod batch_failure;
mod conflicts;
mod enumerate;
mod journal_recovery;
mod modes;
mod move_mode;
mod progress;
mod target_folder;
mod timestamps;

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

fn utc_time(year: i64, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> SystemTime {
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
