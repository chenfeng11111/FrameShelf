use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::{
    ManualGroups, image_similarity_percent, is_visually_different,
    is_visually_different_with_tolerance, scan, shows_visually_different_badge,
    shows_visually_different_badge_with_tolerance,
};
use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{
    DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind, DuplicateScanOptions,
    DuplicateScanProgress, DuplicateScanStage, Library, MediaKind, MediaLocationKind,
    MediaMetadata, MediaQuery, MediaRecord,
};
use crate::rules::duplicate_grouping::{group, group_with_picture_tolerance};
use crate::rules::thumbnail_fingerprint;
use crate::services::library::{create, open_store};
use crate::store::SqliteLibraryStore;
use crate::traits::{LibraryBackend, MetadataReader, ThumbnailFingerprinter, ThumbnailProvider};
use tempfile::TempDir;

mod durations;
mod fingerprints;
mod manual_groups;
mod scope;
mod visual;

const DEFAULT_TIME: &str = "2024-01-01T00:00:00.0000000+00:00";

fn combine(parts: &[&str]) -> String {
    parts.join("\\")
}

fn folder_of(stored_path: &str) -> String {
    stored_path
        .rsplit_once('\\')
        .map(|(folder, _)| folder.to_string())
        .unwrap_or_default()
}

fn library_video(stored_path: &str, file_name: &str) -> MediaRecord {
    MediaRecord {
        id: 0,
        location_kind: MediaLocationKind::Library,
        stored_path: stored_path.to_string(),
        folder: folder_of(stored_path),
        file_name: file_name.to_string(),
        kind: MediaKind::Video,
        size_bytes: 100,
        last_write_time: DEFAULT_TIME.to_string(),
        imported_at: DEFAULT_TIME.to_string(),
        rating: 0,
    }
}

fn root_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn create_test_library(workspace: &TempDir) -> Library {
    let root = workspace.path().join("Library");
    create(&root_text(&root), "测试资源库").unwrap()
}

fn write_library_file(library: &Library, relative: &str, contents: &str) {
    let path = Path::new(library.root_path()).join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

fn save_duration(store: &dyn LibraryBackend, media_id: i64, duration_ms: i64) {
    store
        .save_metadata(
            media_id,
            &MediaMetadata {
                duration_ms: Some(duration_ms),
                ..Default::default()
            },
        )
        .unwrap();
}

fn folder_scope(folder: &str, include_subfolders: bool) -> MediaQuery {
    MediaQuery {
        location_kind: Some(MediaLocationKind::Library),
        folder: Some(folder.to_string()),
        include_subfolders,
        ..Default::default()
    }
}

/// 记录请求并按回调返回结果的假元数据读取器。
struct FakeReader<F> {
    handler: F,
    requested: Mutex<Vec<String>>,
}

impl<F> FakeReader<F>
where
    F: Fn(&Path) -> Result<Option<MediaMetadata>> + Send + Sync,
{
    fn new(handler: F) -> Self {
        Self {
            handler,
            requested: Mutex::new(Vec::new()),
        }
    }

    fn requested(&self) -> Vec<String> {
        self.requested.lock().unwrap().clone()
    }

    fn call_count(&self) -> usize {
        self.requested.lock().unwrap().len()
    }
}

impl<F> MetadataReader for FakeReader<F>
where
    F: Fn(&Path) -> Result<Option<MediaMetadata>> + Send + Sync,
{
    fn extract(
        &self,
        file_path: &Path,
        _kind: MediaKind,
        cancel: &CancelToken,
    ) -> Result<Option<MediaMetadata>> {
        cancel.check()?;

        let name = file_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.requested.lock().unwrap().push(name);

        (self.handler)(file_path)
    }
}

/// 持有第二次分析，以便测试在扫描运行期间将其取消。
#[derive(Default)]
struct BlockingReaderState {
    started: bool,
    release: bool,
}

struct BlockingReader {
    calls: AtomicUsize,
    state: Mutex<BlockingReaderState>,
    cond: Condvar,
}

impl BlockingReader {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
            state: Mutex::new(BlockingReaderState::default()),
            cond: Condvar::new(),
        }
    }

    fn wait_started(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut state = self.state.lock().unwrap();

        while !state.started {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                panic!("元数据读取器没有在超时前被调用");
            }

            let (next, timeout) = self.cond.wait_timeout(state, remaining).unwrap();
            state = next;

            if timeout.timed_out() && !state.started {
                panic!("元数据读取器没有在超时前被调用");
            }
        }
    }

    fn release(&self) {
        self.state.lock().unwrap().release = true;
        self.cond.notify_all();
    }
}

impl MetadataReader for BlockingReader {
    fn extract(
        &self,
        _file_path: &Path,
        _kind: MediaKind,
        _cancel: &CancelToken,
    ) -> Result<Option<MediaMetadata>> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);

        if call == 0 {
            return Ok(Some(MediaMetadata {
                duration_ms: Some(1_000),
                ..Default::default()
            }));
        }

        if call == 1 {
            let mut state = self.state.lock().unwrap();
            state.started = true;
            self.cond.notify_all();

            while !state.release {
                state = self.cond.wait(state).unwrap();
            }

            // 与旧版 BlockingMetadataService 一样，不观察取消令牌而直接返回结果。
            return Ok(Some(MediaMetadata {
                duration_ms: Some(2_000),
                ..Default::default()
            }));
        }

        Ok(None)
    }
}

struct NullThumbnails;

impl ThumbnailProvider for NullThumbnails {
    fn thumbnail_path(
        &self,
        _library: &Library,
        _record: &MediaRecord,
        _cancel: &CancelToken,
    ) -> Option<PathBuf> {
        None
    }
}

struct FakeThumbnails<F> {
    handler: F,
}

impl<F> FakeThumbnails<F>
where
    F: Fn(&Library, &MediaRecord, &CancelToken) -> Option<PathBuf> + Send + Sync,
{
    fn new(handler: F) -> Self {
        Self { handler }
    }
}

impl<F> ThumbnailProvider for FakeThumbnails<F>
where
    F: Fn(&Library, &MediaRecord, &CancelToken) -> Option<PathBuf> + Send + Sync,
{
    fn thumbnail_path(
        &self,
        library: &Library,
        record: &MediaRecord,
        cancel: &CancelToken,
    ) -> Option<PathBuf> {
        cancel.check().ok()?;
        (self.handler)(library, record, cancel)
    }
}

struct NullFingerprinter;

impl ThumbnailFingerprinter for NullFingerprinter {
    fn fingerprint(&self, _thumbnail_path: &Path) -> Option<u64> {
        None
    }
}

struct FakeFingerprinter<F> {
    handler: F,
}

impl<F> FakeFingerprinter<F>
where
    F: Fn(&Path) -> Option<u64> + Send + Sync,
{
    fn new(handler: F) -> Self {
        Self { handler }
    }
}

impl<F> ThumbnailFingerprinter for FakeFingerprinter<F>
where
    F: Fn(&Path) -> Option<u64> + Send + Sync,
{
    fn fingerprint(&self, thumbnail_path: &Path) -> Option<u64> {
        (self.handler)(thumbnail_path)
    }
}

fn file_names(group: &DuplicateGroup) -> Vec<&str> {
    group
        .items
        .iter()
        .map(|item| item.record.file_name.as_str())
        .collect()
}

fn candidate(
    id: i64,
    file_name: &str,
    duration_ms: i64,
    size_bytes: i64,
    hash: Option<u64>,
) -> DuplicateCandidate {
    let mut record = library_video(&combine(&["旅行", file_name]), file_name);
    record.id = id;
    record.size_bytes = size_bytes;

    DuplicateCandidate {
        record,
        duration_ms,
        width: None,
        height: None,
        visual_hash: hash,
        is_suggested_keep: false,
    }
}

fn item_by_name<'a>(group: &'a DuplicateGroup, name: &str) -> &'a DuplicateCandidate {
    group
        .items
        .iter()
        .find(|item| item.record.file_name == name)
        .expect("分组中应包含指定文件")
}
