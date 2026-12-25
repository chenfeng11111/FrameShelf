//! 后台时长索引（对应旧版 `Services/MetadataIndexer.cs`）。
//!
//! 在后台读取一个文件夹中视频的技术元数据，让用户正在浏览的视频也有已知的时长，
//! 而不只是曾经被选中过的那些视频。
//!
//! 详情面板只分析选中的文件，因此从未逐个文件浏览过的资源库根本没有时长，
//! 按时长排序时每个视频都会退回按文件名排序。这个索引器会逐个文件地遍历
//! 用户所选文件夹中的视频，并把结果存入资源库数据库。它绝不会读取该文件夹之外的
//! 内容：像「全部媒体」这样的汇总视图没有自己的文件夹，因此不会为它
//! 读取任何内容。何时运行由调用方决定：只有列表按时长排序时，
//! 浏览区才会请求某个文件夹（范围判断见
//! [`crate::rules::metadata_index::resolve_scope`]）。
//!
//! 一次只处理一个文件，并在文件之间短暂停顿，可以让磁盘仍能被其他操作正常使用。
//! 这在机械硬盘上很重要：视频的文件头与上一个读取者的位置相隔若干次寻道，
//! 同时运行多个分析只会让队列中多出更多寻道。
//!
//! 文件缺失的视频会一直处于待处理状态，因此文件恢复后它会被重新处理。
//! 已分析但没有得到可用时长的视频会以一条空的元数据记录保存下来：这条记录
//! 就是本次尝试的凭据，可以避免同一个损坏的文件在每次启动时都被重新读取。
//!
//! 核心层没有异步运行时，因此每次运行都在独立的 `std::thread` 后台线程上执行；
//! 进度与结束回调在该后台线程上直接调用，调用方负责把结果转交到自己的线程。

use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::cancel::CancelToken;
use crate::error::Result;
use crate::models::{Library, MediaQuery};
use crate::services::metadata::ensure_video_metadata;
use crate::services::playback::MediaPlaybackCoordinator;
use crate::traits::{LibraryBackend, MetadataReader};

/// 每次往返数据库取出的视频数量。
const BATCH_SIZE: i64 = 24;

/// 两个文件之间的停顿，好让其他读取者仍能分到应有的磁盘份额。
const PAUSE_BETWEEN_FILES: Duration = Duration::from_millis(10);

/// 一次索引运行的进度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataIndexProgress {
    /// 运行开始时该文件夹中没有元数据的视频数量。
    pub total: usize,
    /// 目前已分析的视频数量；包含没有取得任何结果的视频。
    pub completed: usize,
    /// 其中得到了可用时长的视频数量。
    pub indexed: usize,
}

impl MetadataIndexProgress {
    /// 创建进度快照。
    pub const fn new(total: usize, completed: usize, indexed: usize) -> Self {
        Self {
            total,
            completed,
            indexed,
        }
    }
}

/// 进度与结束回调的共享函数类型。
pub type MetadataIndexCallback = Arc<dyn Fn(MetadataIndexProgress) + Send + Sync>;

/// 在后台读取一个文件夹中视频的技术元数据并写入资源库。
pub struct MetadataIndexer {
    shared: Arc<Shared>,
}

/// 索引器与后台线程共享的只读依赖及运行状态。
struct Shared {
    library: Library,
    store: Arc<dyn LibraryBackend>,
    reader: Arc<dyn MetadataReader>,
    playback: Option<Arc<MediaPlaybackCoordinator>>,
    on_progress: Option<MetadataIndexCallback>,
    on_finished: Option<MetadataIndexCallback>,
    state: Mutex<State>,
    idle: Condvar,
}

/// 索引器的可变运行状态。
#[derive(Default)]
struct State {
    disposed: bool,
    pending_scope: Option<MediaQuery>,
    active: Option<ActiveRun>,
    next_run_id: u64,
    running: usize,
    handles: Vec<JoinHandle<()>>,
    worker_threads: HashSet<ThreadId>,
}

/// 当前仍然可以接收停止或改派请求的运行。
struct ActiveRun {
    id: u64,
    scope: MediaQuery,
    cancel: CancelToken,
}

/// 运行线程退出前清理状态并唤醒等待者。
struct CompletionGuard {
    shared: Arc<Shared>,
    run_id: u64,
    /// 正常退出时由运行循环自己完成清理（与“是否接手下一个范围”的决定在同一临界区内）。
    finished: bool,
}

impl Drop for CompletionGuard {
    fn drop(&mut self) {
        if self.finished {
            return;
        }

        let mut state = lock_or_recover(&self.shared.state);
        state.worker_threads.remove(&thread::current().id());
        if state
            .active
            .as_ref()
            .is_some_and(|active| active.id == self.run_id)
        {
            state.active = None;
        }
        state.running = state.running.saturating_sub(1);
        drop(state);
        self.shared.idle.notify_all();
    }
}

impl MetadataIndexer {
    /// 为一个已打开的资源库创建索引器。
    ///
    /// `playback` 为 `None` 时不等待播放占用。
    pub fn new(
        library: Library,
        store: Arc<dyn LibraryBackend>,
        reader: Arc<dyn MetadataReader>,
        playback: Option<Arc<MediaPlaybackCoordinator>>,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                library,
                store,
                reader,
                playback,
                on_progress: None,
                on_finished: None,
                state: Mutex::new(State::default()),
                idle: Condvar::new(),
            }),
        }
    }

    /// 设置每分析一个视频时调用的回调。
    ///
    /// 回调在后台线程上执行，不得在回调中阻塞等待索引器自身空闲。
    /// 需在第一次 [`Self::request`] 之前调用。
    pub fn with_progress_callback(mut self, callback: MetadataIndexCallback) -> Self {
        Arc::get_mut(&mut self.shared)
            .expect("索引器启动前才能设置回调")
            .on_progress = Some(callback);
        self
    }

    /// 设置一次运行结束时调用的回调。
    ///
    /// 无论运行正常完成、被停止还是失败都会调用一次，参数包含该次运行的总计，
    /// 因此监听者可以判断是否真的测到了任何内容。回调在后台线程上执行。
    /// 需在第一次 [`Self::request`] 之前调用。
    pub fn with_finished_callback(mut self, callback: MetadataIndexCallback) -> Self {
        Arc::get_mut(&mut self.shared)
            .expect("索引器启动前才能设置回调")
            .on_finished = Some(callback);
        self
    }

    /// 开始（或重新指定）针对 `scope` 中视频的后台遍历，该范围就是用户选中的文件夹。
    ///
    /// 该文件夹之外的内容绝不会被读取。没有自己文件夹的汇总范围（`location_kind` 或
    /// `folder` 为 `None`，例如「全部媒体」「外部引用」）不会读取任何内容；请求这样的范围
    /// 等同于停止当前运行。正在运行时会记下新范围，循环在下一轮迭代时切换过去。
    pub fn request(&self, scope: MediaQuery) {
        if !is_indexable_scope(&scope) {
            self.stop();
            return;
        }

        let mut spawn_failed = false;

        {
            let mut state = lock_or_recover(&self.shared.state);

            if state.disposed {
                return;
            }

            if let Some(active) = state.active.as_ref() {
                if is_same_scope(&active.scope, &scope) && state.pending_scope.is_none() {
                    return;
                }
                let cancel = active.cancel.clone();
                state.pending_scope = Some(scope);
                drop(state);
                cancel.cancel();
                return;
            }
            if state.running > 0 {
                // 正在运行的循环会在下一轮迭代时切换到新文件夹；上一个循环即使已被 stop()
                // 取消、仍在收尾，也由它接手这个范围——绝不同时启动第二个线程。
                state.pending_scope = Some(scope);
                return;
            }

            // 没有正在运行的循环：本次请求在这里直接启动。
            state.pending_scope = None;
            state.next_run_id = state.next_run_id.wrapping_add(1);
            let run_id = state.next_run_id;
            let cancel = CancelToken::new();
            state.active = Some(ActiveRun {
                id: run_id,
                scope: scope.clone(),
                cancel: cancel.clone(),
            });
            state.running += 1;
            // 已结束的线程句柄不再需要保留。
            state.handles.retain(|handle| !handle.is_finished());

            let shared = Arc::clone(&self.shared);
            match thread::Builder::new()
                .name("frameshelf-metadata-indexer".to_string())
                .spawn(move || run(shared, scope, cancel, run_id))
            {
                Ok(handle) => state.handles.push(handle),
                Err(_) => {
                    // 后台线程无法启动时按一次空的失败运行收尾，避免索引器停在运行状态。
                    if state
                        .active
                        .as_ref()
                        .is_some_and(|active| active.id == run_id)
                    {
                        state.active = None;
                    }
                    state.running = state.running.saturating_sub(1);
                    spawn_failed = true;
                }
            }
        }

        if spawn_failed && let Some(callback) = &self.shared.on_finished {
            callback(MetadataIndexProgress::new(0, 0, 0));
        }
    }

    /// 停止当前运行；尚未读取的内容会保持待处理状态，留待下一次请求。
    ///
    /// 之后调用 [`Self::request`] 会启动新的运行。
    pub fn stop(&self) {
        let cancel = {
            let mut state = lock_or_recover(&self.shared.state);
            state.pending_scope = None;
            state.active.take().map(|active| active.cancel)
        };

        if let Some(cancel) = cancel {
            cancel.cancel();
        }
    }

    /// 等待当前运行结束，包括它仍在排队中的各个批次与结束回调。
    pub fn wait_for_idle(&self) {
        let _ = self.join_idle(None);
    }

    /// 等待当前运行结束；超过 `timeout` 时返回 `false`。
    pub fn wait_for_idle_timeout(&self, timeout: Duration) -> bool {
        self.join_idle(Some(timeout))
    }

    /// 彻底停止运行；之后 [`Self::request`] 会被忽略。调用方随后可以关闭资源库。
    pub fn dispose(&self) {
        let cancel = {
            let mut state = lock_or_recover(&self.shared.state);
            state.disposed = true;
            state.pending_scope = None;
            state.active.take().map(|active| active.cancel)
        };

        if let Some(cancel) = cancel {
            cancel.cancel();
        }
    }

    fn join_idle(&self, timeout: Option<Duration>) -> bool {
        let current = thread::current().id();
        let handles;

        {
            let mut state = lock_or_recover(&self.shared.state);

            if state.worker_threads.contains(&current) {
                return true;
            }

            match timeout {
                None => {
                    while state.running > 0 {
                        state = self
                            .shared
                            .idle
                            .wait(state)
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                    }
                }
                Some(timeout) => {
                    let deadline = Instant::now() + timeout;
                    while state.running > 0 {
                        let Some(remaining) = deadline.checked_duration_since(Instant::now())
                        else {
                            return false;
                        };
                        let (next, status) = self
                            .shared
                            .idle
                            .wait_timeout(state, remaining)
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        state = next;
                        if status.timed_out() && state.running > 0 {
                            return false;
                        }
                    }
                }
            }

            handles = std::mem::take(&mut state.handles);
        }

        for handle in handles {
            let _ = handle.join();
        }

        true
    }
}

impl Drop for MetadataIndexer {
    fn drop(&mut self) {
        self.dispose();
        self.wait_for_idle();
    }
}

impl Shared {
    fn take_scope(&self, run_id: u64) -> Option<MediaQuery> {
        let mut state = lock_or_recover(&self.state);
        let requested = state.pending_scope.take()?;
        if let Some(active) = state.active.as_mut()
            && active.id == run_id
        {
            active.scope = requested.clone();
        }
        Some(requested)
    }

    /// 当存在等待处理的另一个文件夹请求时为 `true`。
    fn is_scope_stale(&self, scope: &MediaQuery) -> bool {
        let state = lock_or_recover(&self.state);
        state
            .pending_scope
            .as_ref()
            .is_some_and(|pending| !is_same_scope(pending, scope))
    }

    fn raise_progress(&self, progress: MetadataIndexProgress) {
        if let Some(callback) = &self.on_progress {
            callback(progress);
        }
    }
}

/// 后台运行入口：执行一次遍历并报告结束；收尾期间若有新范围，则由同一个线程接着执行。
///
/// 任何时刻最多只有一个运行线程：`stop()` 之后立刻 `request()` 时，上一个线程可能还在
/// 收尾（读取器不响应取消），这时新范围交给它接手，而不是再启动一个线程同时遍历和写库。
fn run(shared: Arc<Shared>, initial_scope: MediaQuery, cancel: CancelToken, run_id: u64) {
    {
        let mut state = lock_or_recover(&shared.state);
        state.worker_threads.insert(thread::current().id());
    }

    let mut completion = CompletionGuard {
        shared: Arc::clone(&shared),
        run_id,
        finished: false,
    };

    let mut scope = initial_scope;
    let mut cancel = cancel;
    let mut run_id = run_id;

    loop {
        let mut total = 0usize;
        let mut completed = 0usize;
        let mut indexed = 0usize;

        // 失败与取消都在这里吞掉：读取资源库只是尽力而为；剩下的内容会由下一次请求接手处理。
        let _ = run_walk(
            &shared,
            &mut scope,
            &cancel,
            run_id,
            &mut total,
            &mut completed,
            &mut indexed,
        );

        let progress = MetadataIndexProgress::new(total.max(completed), completed, indexed);
        let superseded = lock_or_recover(&shared.state)
            .pending_scope
            .as_ref()
            .is_some_and(|pending| !is_same_scope(pending, &scope));

        if !superseded && let Some(callback) = &shared.on_finished {
            callback(progress);
        }

        // 结束本次运行，并在同一临界区内决定“接手下一个范围”还是“退出并让 running 归零”。
        let next = {
            let mut state = lock_or_recover(&shared.state);
            if state
                .active
                .as_ref()
                .is_some_and(|active| active.id == run_id)
            {
                state.active = None;
            }

            let next_scope = if state.disposed {
                None
            } else {
                state.pending_scope.take()
            };

            match next_scope {
                Some(next_scope) => {
                    state.next_run_id = state.next_run_id.wrapping_add(1);
                    let next_id = state.next_run_id;
                    let next_cancel = CancelToken::new();
                    state.active = Some(ActiveRun {
                        id: next_id,
                        scope: next_scope.clone(),
                        cancel: next_cancel.clone(),
                    });
                    Some((next_scope, next_cancel, next_id))
                }
                None => {
                    state.worker_threads.remove(&thread::current().id());
                    state.running = state.running.saturating_sub(1);
                    None
                }
            }
        };

        match next {
            Some((next_scope, next_cancel, next_id)) => {
                scope = next_scope;
                cancel = next_cancel;
                run_id = next_id;
                completion.run_id = next_id;
            }
            None => {
                completion.finished = true;
                drop(completion);
                shared.idle.notify_all();
                return;
            }
        }
    }
}

/// 逐个批次遍历范围中的视频，直到没有剩余记录、被取消或失败。
fn run_walk(
    shared: &Shared,
    scope: &mut MediaQuery,
    cancel: &CancelToken,
    run_id: u64,
    total: &mut usize,
    completed: &mut usize,
    indexed: &mut usize,
) -> Result<()> {
    cancel.check()?;
    *total = shared.store.count_videos_without_metadata(scope)?;

    // 游标按媒体 id 前进，因此需要留到以后再处理的文件不会在同一次运行中被再次读取，
    // 也绝不会挡住它后面的记录。
    let mut cursor = 0_i64;

    loop {
        cancel.check()?;

        if let Some(requested) = shared.take_scope(run_id)
            && !is_same_scope(&requested, scope)
        {
            // 打开了另一个文件夹：这个文件夹剩下的部分不再需要处理。
            *scope = requested;
            cursor = 0;
            *completed = 0;
            *indexed = 0;
            cancel.check()?;
            *total = shared.store.count_videos_without_metadata(scope)?;
        }

        cancel.check()?;
        let batch = shared
            .store
            .query_videos_without_metadata(scope, cursor, BATCH_SIZE)?;
        cancel.check()?;

        let Some(last) = batch.last() else {
            break;
        };

        cursor = last.id;

        for record in batch {
            cancel.check()?;

            if shared.is_scope_stale(scope) {
                // 打开了另一个文件夹；外层循环会立即切换过去，
                // 而不是把本批次剩余的部分做完。
                break;
            }

            if ensure_video_metadata(
                &record,
                &shared.library,
                shared.store.as_ref(),
                shared.reader.as_ref(),
                cancel,
                shared.playback.as_deref(),
            )? {
                *indexed += 1;
            }

            *completed += 1;
            shared.raise_progress(MetadataIndexProgress::new(
                (*total).max(*completed),
                *completed,
                *indexed,
            ));

            cancel.check()?;
            thread::sleep(PAUSE_BETWEEN_FILES);
        }
    }

    Ok(())
}

/// 两个范围选中相同的媒体文件时，它们就是同一个文件夹。
fn is_same_scope(left: &MediaQuery, right: &MediaQuery) -> bool {
    left.location_kind == right.location_kind
        && left.include_subfolders == right.include_subfolders
        && folder_names_equal(left.folder.as_deref(), right.folder.as_deref())
}

/// 文件夹名比较不区分大小写，与旧版 `StringComparison.OrdinalIgnoreCase` 意图一致。
fn folder_names_equal(left: Option<&str>, right: Option<&str>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => left.to_lowercase() == right.to_lowercase(),
        (None, None) => true,
        _ => false,
    }
}

/// 只有带位置类型与文件夹的范围才能读取；汇总视图没有文件夹。
fn is_indexable_scope(scope: &MediaQuery) -> bool {
    scope.location_kind.is_some() && scope.folder.is_some()
}

fn lock_or_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cancel::CancelToken;
    use crate::models::{
        FolderEntry, FolderOrderState, Library, MediaKind, MediaLocationKind, MediaMarker,
        MediaMetadata, MediaQuery, MediaRecord, MediaSortField, Tag, TagGroup, VideoDurationEntry,
    };
    use crate::rules::metadata_index::resolve_scope;
    use crate::services::library::{create, open_store};
    use crate::store::SqliteLibraryStore;
    use std::collections::HashMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::sync::{Arc, Condvar, Mutex};
    use std::thread;
    use std::time::Duration;

    const TEST_TIMEOUT: Duration = Duration::from_secs(15);

    fn relative(parts: &[&str]) -> String {
        let mut path = PathBuf::new();
        for part in parts {
            path.push(part);
        }
        path.to_string_lossy().into_owned()
    }

    fn create_workspace() -> (tempfile::TempDir, Library, Arc<SqliteLibraryStore>) {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("Library");
        let root_text = root.to_string_lossy().into_owned();
        let library = create(&root_text, "测试资源库").unwrap();
        let store = open_store(&library).unwrap();
        (workspace, library, store)
    }

    fn write_file(workspace: &tempfile::TempDir, relative_path: &str, bytes: &[u8]) -> PathBuf {
        let path = workspace.path().join(relative_path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, bytes).unwrap();
        path
    }

    fn library_record(stored_path: &str, file_name: &str, kind: MediaKind) -> MediaRecord {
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
            kind,
            size_bytes: 100,
            last_write_time: "2024-01-01T00:00:00.0000000+00:00".to_string(),
            imported_at: "2024-01-01T00:00:00.0000000+00:00".to_string(),
            rating: 0,
        }
    }

    fn folder_scope(folder: &str) -> MediaQuery {
        MediaQuery {
            location_kind: Some(MediaLocationKind::Library),
            folder: Some(folder.to_string()),
            include_subfolders: false,
            ..MediaQuery::default()
        }
    }

    fn duration_metadata(duration_ms: i64) -> MediaMetadata {
        MediaMetadata {
            duration_ms: Some(duration_ms),
            ..MediaMetadata::default()
        }
    }

    fn ids_by_name(records: &[MediaRecord]) -> HashMap<String, i64> {
        records
            .iter()
            .map(|record| (record.file_name.clone(), record.id))
            .collect()
    }

    fn wait_idle(indexer: &MetadataIndexer) {
        assert!(
            indexer.wait_for_idle_timeout(TEST_TIMEOUT),
            "索引器在超时前未结束"
        );
    }

    type ReaderFactory = Box<dyn Fn(&Path) -> Result<Option<MediaMetadata>> + Send + Sync>;

    struct FakeReader {
        factory: ReaderFactory,
        requested: Mutex<Vec<String>>,
    }

    impl FakeReader {
        fn new(
            factory: impl Fn(&Path) -> Result<Option<MediaMetadata>> + Send + Sync + 'static,
        ) -> Self {
            Self {
                factory: Box::new(factory),
                requested: Mutex::new(Vec::new()),
            }
        }

        fn requested(&self) -> Vec<String> {
            lock_or_recover(&self.requested).clone()
        }

        fn call_count(&self) -> usize {
            lock_or_recover(&self.requested).len()
        }
    }

    impl MetadataReader for FakeReader {
        fn extract(
            &self,
            file_path: &Path,
            _kind: MediaKind,
            cancel: &CancelToken,
        ) -> Result<Option<MediaMetadata>> {
            {
                let mut requested = lock_or_recover(&self.requested);
                requested.push(
                    file_path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                );
            }
            cancel.check()?;
            (self.factory)(file_path)
        }
    }

    /// 阻塞第一次分析，以便测试在索引器运行期间停止它或改变目标。
    struct BlockingReader {
        state: Mutex<BlockingState>,
        changed: Condvar,
        started_sender: Mutex<Option<mpsc::Sender<()>>>,
        started_receiver: Mutex<mpsc::Receiver<()>>,
    }

    struct BlockingState {
        calls: usize,
        released: bool,
    }

    impl BlockingReader {
        fn new() -> Self {
            let (sender, receiver) = mpsc::channel();
            Self {
                state: Mutex::new(BlockingState {
                    calls: 0,
                    released: false,
                }),
                changed: Condvar::new(),
                started_sender: Mutex::new(Some(sender)),
                started_receiver: Mutex::new(receiver),
            }
        }

        fn wait_started(&self, timeout: Duration) -> bool {
            let receiver = lock_or_recover(&self.started_receiver);
            receiver.recv_timeout(timeout).is_ok()
        }

        fn release(&self) {
            let mut state = lock_or_recover(&self.state);
            state.released = true;
            drop(state);
            self.changed.notify_all();
        }

        fn call_count(&self) -> usize {
            lock_or_recover(&self.state).calls
        }
    }

    impl MetadataReader for BlockingReader {
        fn extract(
            &self,
            _file_path: &Path,
            _kind: MediaKind,
            cancel: &CancelToken,
        ) -> Result<Option<MediaMetadata>> {
            {
                let mut state = lock_or_recover(&self.state);
                state.calls += 1;
                if state.calls == 1
                    && let Some(sender) = lock_or_recover(&self.started_sender).take()
                {
                    let _ = sender.send(());
                }
            }

            let mut state = lock_or_recover(&self.state);
            loop {
                cancel.check()?;
                if state.released {
                    break;
                }
                let (next, _) = self
                    .changed
                    .wait_timeout(state, Duration::from_millis(5))
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state = next;
            }

            Ok(Some(duration_metadata(1_000)))
        }
    }

    #[derive(Clone)]
    struct Recorder {
        progress: Arc<Mutex<Vec<MetadataIndexProgress>>>,
        finished: Arc<Mutex<Vec<MetadataIndexProgress>>>,
    }

    impl Recorder {
        fn new() -> Self {
            Self {
                progress: Arc::new(Mutex::new(Vec::new())),
                finished: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn attach(&self, indexer: MetadataIndexer) -> MetadataIndexer {
            let progress = Arc::clone(&self.progress);
            let finished = Arc::clone(&self.finished);
            let on_progress: MetadataIndexCallback = Arc::new(move |value| {
                lock_or_recover(&progress).push(value);
            });
            let on_finished: MetadataIndexCallback = Arc::new(move |value| {
                lock_or_recover(&finished).push(value);
            });
            indexer
                .with_progress_callback(on_progress)
                .with_finished_callback(on_finished)
        }

        fn progress(&self) -> Vec<MetadataIndexProgress> {
            lock_or_recover(&self.progress).clone()
        }

        fn finished(&self) -> Vec<MetadataIndexProgress> {
            lock_or_recover(&self.finished).clone()
        }
    }

    #[test]
    fn indexes_every_video_of_the_folder_and_stores_its_duration() {
        let (workspace, library, store) = create_workspace();

        let trip = relative(&["Library", "旅行"]);
        let other = relative(&["Library", "其他"]);

        write_file(&workspace, &relative(&[&trip, "a.mp4"]), b"video-a");
        write_file(&workspace, &relative(&[&trip, "b.jpg"]), b"image-b");
        write_file(&workspace, &relative(&[&trip, "c.mp4"]), b"video-c");
        write_file(&workspace, &relative(&[&other, "d.mp4"]), b"video-d");

        let inserted = store
            .add_media(&[
                library_record(&relative(&["旅行", "a.mp4"]), "a.mp4", MediaKind::Video),
                library_record(&relative(&["旅行", "b.jpg"]), "b.jpg", MediaKind::Image),
                library_record(&relative(&["旅行", "c.mp4"]), "c.mp4", MediaKind::Video),
                library_record(&relative(&["其他", "d.mp4"]), "d.mp4", MediaKind::Video),
            ])
            .unwrap();
        let ids = ids_by_name(&inserted);

        let metadata = Arc::new(FakeReader::new(|path| {
            let duration_ms = if path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("a.mp4"))
            {
                5_000
            } else {
                90_000
            };
            Ok(Some(duration_metadata(duration_ms)))
        }));

        let recorder = Recorder::new();
        let indexer = recorder.attach(MetadataIndexer::new(
            library.clone(),
            store.clone(),
            metadata.clone(),
            None,
        ));

        indexer.request(folder_scope("旅行"));
        wait_idle(&indexer);

        // 只分析选中文件夹里的视频；图片和另一个文件夹都不会被处理。
        assert_eq!(metadata.requested(), ["a.mp4", "c.mp4"]);
        assert_eq!(
            store
                .get_metadata(ids["a.mp4"])
                .unwrap()
                .unwrap()
                .duration_ms,
            Some(5_000)
        );
        assert_eq!(
            store
                .get_metadata(ids["c.mp4"])
                .unwrap()
                .unwrap()
                .duration_ms,
            Some(90_000)
        );
        assert!(store.get_metadata(ids["b.jpg"]).unwrap().is_none());
        assert!(store.get_metadata(ids["d.mp4"]).unwrap().is_none());

        assert_eq!(
            store
                .count_videos_without_metadata(&folder_scope("旅行"))
                .unwrap(),
            0
        );
        assert_eq!(
            store
                .count_videos_without_metadata(&folder_scope("其他"))
                .unwrap(),
            1
        );

        let progress = recorder.progress();
        assert_eq!(progress.len(), 2);
        assert_eq!(progress[0], MetadataIndexProgress::new(2, 1, 1));
        assert_eq!(
            progress.last().copied(),
            Some(MetadataIndexProgress::new(2, 2, 2))
        );
        assert_eq!(
            recorder.finished(),
            vec![MetadataIndexProgress::new(2, 2, 2)]
        );
    }

    #[test]
    fn videos_of_another_folder_are_never_read() {
        let (workspace, library, store) = create_workspace();

        write_file(&workspace, &relative(&["Library", "b", "b1.mp4"]), b"b1");
        write_file(&workspace, &relative(&["Library", "a", "a1.mp4"]), b"a1");

        // 文件夹「a」中的视频最后登记，因此它的 id 比「b」中的更大。
        store
            .add_media(&[
                library_record(&relative(&["b", "b1.mp4"]), "b1.mp4", MediaKind::Video),
                library_record(&relative(&["a", "a1.mp4"]), "a1.mp4", MediaKind::Video),
            ])
            .unwrap();

        let metadata = Arc::new(FakeReader::new(|_| Ok(Some(duration_metadata(2_000)))));
        let indexer = MetadataIndexer::new(library, store.clone(), metadata.clone(), None);

        indexer.request(folder_scope("a"));
        wait_idle(&indexer);

        assert_eq!(metadata.requested(), ["a1.mp4"]);
        assert_eq!(
            store
                .count_videos_without_metadata(&folder_scope("b"))
                .unwrap(),
            1
        );
    }

    #[test]
    fn requesting_another_folder_switches_the_walk() {
        let (workspace, library, store) = create_workspace();

        let mut first = Vec::new();
        for index in 0..3 {
            let name = format!("a{index}.mp4");
            write_file(
                &workspace,
                &relative(&["Library", "a", &name]),
                name.as_bytes(),
            );
            first.push(library_record(
                &relative(&["a", &name]),
                &name,
                MediaKind::Video,
            ));
        }

        for index in 0..2 {
            let name = format!("b{index}.mp4");
            write_file(
                &workspace,
                &relative(&["Library", "b", &name]),
                name.as_bytes(),
            );
        }

        store.add_media(&first).unwrap();
        store
            .add_media(&[
                library_record(&relative(&["b", "b0.mp4"]), "b0.mp4", MediaKind::Video),
                library_record(&relative(&["b", "b1.mp4"]), "b1.mp4", MediaKind::Video),
            ])
            .unwrap();

        let metadata = Arc::new(BlockingReader::new());
        let recorder = Recorder::new();
        let indexer = recorder.attach(MetadataIndexer::new(
            library,
            store.clone(),
            metadata.clone(),
            None,
        ));

        indexer.request(folder_scope("a"));
        assert!(metadata.wait_started(TEST_TIMEOUT));

        indexer.request(folder_scope("b"));
        metadata.release();

        wait_idle(&indexer);

        // 在运行期间打开的文件夹会先完成处理，进度报告的就是它的计数。
        assert_eq!(
            store
                .count_videos_without_metadata(&folder_scope("b"))
                .unwrap(),
            0
        );
        assert_eq!(
            recorder.finished(),
            vec![MetadataIndexProgress::new(2, 2, 2)]
        );
    }

    #[test]
    fn same_scope_with_different_folder_case_does_not_reset_the_walk() {
        let (workspace, library, store) = create_workspace();

        let mut records = Vec::new();
        for index in 0..2 {
            let name = format!("v{index}.mp4");
            write_file(
                &workspace,
                &relative(&["Library", "Clips", &name]),
                name.as_bytes(),
            );
            records.push(library_record(
                &relative(&["Clips", &name]),
                &name,
                MediaKind::Video,
            ));
        }
        store.add_media(&records).unwrap();

        let metadata = Arc::new(BlockingReader::new());
        let recorder = Recorder::new();
        let indexer = recorder.attach(MetadataIndexer::new(
            library,
            store.clone(),
            metadata.clone(),
            None,
        ));

        indexer.request(folder_scope("Clips"));
        assert!(metadata.wait_started(TEST_TIMEOUT));

        // 大小写不同的同名文件夹是同一个范围，不应重置计数与游标。
        indexer.request(folder_scope("clips"));
        metadata.release();
        wait_idle(&indexer);

        assert_eq!(
            recorder.finished(),
            vec![MetadataIndexProgress::new(2, 2, 2)]
        );
        assert_eq!(
            store
                .count_videos_without_metadata(&folder_scope("Clips"))
                .unwrap(),
            0
        );
    }

    #[test]
    fn stopping_keeps_the_videos_pending_until_the_folder_is_opened_again() {
        let (workspace, library, store) = create_workspace();

        let mut records = Vec::new();
        for index in 0..3 {
            let name = format!("v{index}.mp4");
            write_file(&workspace, &relative(&["Library", &name]), name.as_bytes());
            records.push(library_record(&name, &name, MediaKind::Video));
        }
        store.add_media(&records).unwrap();

        let metadata = Arc::new(BlockingReader::new());
        let recorder = Recorder::new();
        let indexer = recorder.attach(MetadataIndexer::new(
            library,
            store.clone(),
            metadata.clone(),
            None,
        ));

        indexer.request(folder_scope(""));
        assert!(metadata.wait_started(TEST_TIMEOUT));

        indexer.stop();
        metadata.release();

        wait_idle(&indexer);

        // 被停止的运行也会报告一次结束，且未完成的视频保持待处理状态。
        assert_eq!(
            recorder.finished(),
            vec![MetadataIndexProgress::new(3, 0, 0)]
        );
        assert_eq!(
            store
                .count_videos_without_metadata(&folder_scope(""))
                .unwrap(),
            3
        );

        // 之后对同一文件夹的请求会读取它们；停止不会丢失任何东西。
        indexer.request(folder_scope(""));
        wait_idle(&indexer);

        assert_eq!(
            recorder.finished(),
            vec![
                MetadataIndexProgress::new(3, 0, 0),
                MetadataIndexProgress::new(3, 3, 3),
            ]
        );

        assert_eq!(
            store
                .count_videos_without_metadata(&folder_scope(""))
                .unwrap(),
            0
        );
    }

    #[test]
    fn a_request_during_shutdown_is_served_by_the_same_worker() {
        let (workspace, library, store) = create_workspace();

        write_file(&workspace, &relative(&["Library", "a", "one.mp4"]), b"one");
        write_file(&workspace, &relative(&["Library", "b", "two.mp4"]), b"two");
        let inserted = store
            .add_media(&[
                library_record(&relative(&["a", "one.mp4"]), "one.mp4", MediaKind::Video),
                library_record(&relative(&["b", "two.mp4"]), "two.mp4", MediaKind::Video),
            ])
            .unwrap();
        let ids = ids_by_name(&inserted);

        let metadata = Arc::new(BlockingReader::new());
        let indexer = MetadataIndexer::new(library, store.clone(), metadata.clone(), None);

        indexer.request(folder_scope("a"));
        assert!(metadata.wait_started(TEST_TIMEOUT), "第一次分析应已开始");

        // 第一次分析仍阻塞在读取器里：stop() 之后立刻请求另一个文件夹。
        indexer.stop();
        indexer.request(folder_scope("b"));

        // 旧线程还在收尾时绝不启动第二个线程：新范围由它接手。
        assert_eq!(metadata.call_count(), 1);

        metadata.release();
        wait_idle(&indexer);

        assert_eq!(metadata.call_count(), 2);
        // 被取消的运行没有写入任何内容；新范围由同一个线程处理完毕。
        assert!(store.get_metadata(ids["one.mp4"]).unwrap().is_none());
        assert_eq!(
            store
                .get_metadata(ids["two.mp4"])
                .unwrap()
                .unwrap()
                .duration_ms,
            Some(1_000)
        );
    }

    #[test]
    fn video_that_yields_nothing_is_recorded_and_not_read_again() {
        let (workspace, library, store) = create_workspace();

        write_file(
            &workspace,
            &relative(&["Library", "broken.mp4"]),
            b"not really a video",
        );

        let inserted = store
            .add_media(&[library_record("broken.mp4", "broken.mp4", MediaKind::Video)])
            .unwrap();

        let metadata = Arc::new(FakeReader::new(|_| Ok(None)));
        let indexer = MetadataIndexer::new(library, store.clone(), metadata.clone(), None);

        indexer.request(folder_scope(""));
        wait_idle(&indexer);

        assert_eq!(metadata.call_count(), 1);

        // 空记录记下了这次尝试，因此每次启动时都不会再读取该文件。
        assert!(store.get_metadata(inserted[0].id).unwrap().is_some());
        assert_eq!(
            store
                .count_videos_without_metadata(&folder_scope(""))
                .unwrap(),
            0
        );

        indexer.request(folder_scope(""));
        wait_idle(&indexer);

        assert_eq!(metadata.call_count(), 1);
    }

    #[test]
    fn video_with_missing_file_stays_pending_without_being_opened() {
        let (_workspace, library, store) = create_workspace();

        store
            .add_media(&[library_record("gone.mp4", "gone.mp4", MediaKind::Video)])
            .unwrap();

        let metadata = Arc::new(FakeReader::new(|_| Ok(Some(duration_metadata(1_000)))));
        let indexer = MetadataIndexer::new(library, store.clone(), metadata.clone(), None);

        indexer.request(folder_scope(""));

        // 即使该视频仍处于待处理状态，本次运行也必须结束；缺失的文件绝不能让索引器
        // 反复遍历同一条记录。
        wait_idle(&indexer);

        assert_eq!(metadata.call_count(), 0);
        assert_eq!(
            store
                .count_videos_without_metadata(&folder_scope(""))
                .unwrap(),
            1
        );
    }

    #[test]
    fn videos_that_already_have_metadata_are_not_analysed() {
        let (workspace, library, store) = create_workspace();

        write_file(&workspace, &relative(&["Library", "known.mp4"]), b"known");

        let inserted = store
            .add_media(&[library_record("known.mp4", "known.mp4", MediaKind::Video)])
            .unwrap();

        store
            .save_metadata(inserted[0].id, &duration_metadata(180_000))
            .unwrap();

        let metadata = Arc::new(FakeReader::new(|_| Ok(Some(duration_metadata(1_000)))));
        let indexer = MetadataIndexer::new(library, store.clone(), metadata.clone(), None);

        indexer.request(folder_scope(""));
        wait_idle(&indexer);

        assert_eq!(metadata.call_count(), 0);
        assert_eq!(
            store
                .get_metadata(inserted[0].id)
                .unwrap()
                .unwrap()
                .duration_ms,
            Some(180_000)
        );
    }

    #[test]
    fn media_info_is_stored_and_sorts_the_videos_by_duration() {
        let (workspace, library, store) = create_workspace();

        write_file(&workspace, &relative(&["Library", "clip.mp4"]), b"clip");
        write_file(&workspace, &relative(&["Library", "photo.png"]), &[1, 2, 3]);

        let inserted = store
            .add_media(&[
                library_record("clip.mp4", "clip.mp4", MediaKind::Video),
                library_record("photo.png", "photo.png", MediaKind::Image),
            ])
            .unwrap();

        // 旧版这里使用真实 MediaInfo；核心层只依赖 MetadataReader 抽象，因此用假读取器
        // 返回相同的元数据形状（宽度 64、时长 1 秒）。
        let metadata = Arc::new(FakeReader::new(|_| {
            Ok(Some(MediaMetadata {
                width: Some(64),
                duration_ms: Some(1_000),
                ..MediaMetadata::default()
            }))
        }));
        let indexer = MetadataIndexer::new(library, store.clone(), metadata, None);

        indexer.request(folder_scope(""));
        wait_idle(&indexer);

        let stored = store.get_metadata(inserted[0].id).unwrap().unwrap();
        assert_eq!(stored.width, Some(64));
        assert_eq!(stored.duration_ms, Some(1_000));
        assert_eq!(
            store
                .count_videos_without_metadata(&folder_scope(""))
                .unwrap(),
            0
        );

        // 图片按零参与排序，因此测出时长的视频排在它之后。
        let sorted = store
            .query_media(&MediaQuery {
                sort_field: MediaSortField::Duration,
                ..MediaQuery::default()
            })
            .unwrap();
        let names: Vec<&str> = sorted
            .iter()
            .map(|record| record.file_name.as_str())
            .collect();
        assert_eq!(names, ["photo.png", "clip.mp4"]);
    }

    #[test]
    fn indexing_of_the_playing_file_waits_until_playback_ends() {
        let (workspace, library, store) = create_workspace();

        let media_path = write_file(&workspace, &relative(&["Library", "a.mp4"]), b"video-a");
        let inserted = store
            .add_media(&[library_record("a.mp4", "a.mp4", MediaKind::Video)])
            .unwrap();

        let metadata = Arc::new(FakeReader::new(|_| Ok(Some(duration_metadata(7_000)))));
        let coordinator = Arc::new(MediaPlaybackCoordinator::new());
        let indexer = MetadataIndexer::new(
            library,
            store.clone(),
            metadata.clone(),
            Some(Arc::clone(&coordinator)),
        );

        let lease = coordinator
            .begin_playback(&media_path.to_string_lossy())
            .unwrap();
        indexer.request(folder_scope(""));

        thread::sleep(Duration::from_millis(200));

        assert_eq!(metadata.call_count(), 0);

        drop(lease);

        wait_idle(&indexer);

        assert_eq!(metadata.call_count(), 1);
        assert_eq!(
            store
                .get_metadata(inserted[0].id)
                .unwrap()
                .unwrap()
                .duration_ms,
            Some(7_000)
        );
    }

    #[test]
    fn disposing_stops_the_run() {
        let (workspace, library, store) = create_workspace();

        let mut records = Vec::new();
        for index in 0..4 {
            let name = format!("v{index}.mp4");
            write_file(&workspace, &relative(&["Library", &name]), name.as_bytes());
            records.push(library_record(&name, &name, MediaKind::Video));
        }
        store.add_media(&records).unwrap();

        let metadata = Arc::new(BlockingReader::new());
        let recorder = Recorder::new();
        let indexer = recorder.attach(MetadataIndexer::new(
            library,
            store.clone(),
            metadata.clone(),
            None,
        ));

        indexer.request(folder_scope(""));
        assert!(metadata.wait_started(TEST_TIMEOUT));

        indexer.dispose();
        metadata.release();

        wait_idle(&indexer);

        assert_eq!(recorder.finished().len(), 1);
        assert!((1..=4).contains(&metadata.call_count()));

        // 释放后再次请求也不会启动新的运行。
        indexer.request(folder_scope(""));
        wait_idle(&indexer);
        assert_eq!(recorder.finished().len(), 1);
    }

    #[test]
    fn batch_size_and_cursor_advance_across_missing_files() {
        let (_workspace, library, store) = create_workspace();

        let mut records = Vec::new();
        for index in 0..30 {
            let name = format!("v{index:02}.mp4");
            if index > 0 {
                write_file(&_workspace, &relative(&["Library", &name]), name.as_bytes());
            }
            records.push(library_record(&name, &name, MediaKind::Video));
        }
        let inserted = store.add_media(&records).unwrap();
        assert_eq!(inserted.len(), 30);

        let recording = Arc::new(RecordingStore {
            inner: Arc::clone(&store),
            queries: Mutex::new(Vec::new()),
        });
        let metadata = Arc::new(FakeReader::new(|_| Ok(Some(duration_metadata(2_000)))));
        let recorder = Recorder::new();
        let indexer = recorder.attach(MetadataIndexer::new(
            library,
            recording.clone(),
            metadata.clone(),
            None,
        ));

        indexer.request(folder_scope(""));
        wait_idle(&indexer);

        // 缺失的第一个视频保持待处理，但游标继续前进，后面的 29 个视频都会被读取。
        assert_eq!(metadata.call_count(), 29);
        let requested = metadata.requested();
        assert_eq!(requested.first().map(String::as_str), Some("v01.mp4"));
        assert_eq!(requested.last().map(String::as_str), Some("v29.mp4"));
        assert!(store.get_metadata(inserted[0].id).unwrap().is_none());
        assert_eq!(
            store
                .count_videos_without_metadata(&folder_scope(""))
                .unwrap(),
            1
        );
        assert_eq!(
            recorder.finished(),
            vec![MetadataIndexProgress::new(30, 30, 29)]
        );

        // 每次往返取 24 条，游标是上一批最后一条的 id。
        let queries = lock_or_recover(&recording.queries).clone();
        assert_eq!(
            queries,
            vec![(0, 24), (inserted[23].id, 24), (inserted[29].id, 24),]
        );
    }

    #[test]
    fn aggregate_views_read_nothing() {
        let (workspace, library, store) = create_workspace();
        write_file(&workspace, &relative(&["Library", "a.mp4"]), b"video-a");
        store
            .add_media(&[library_record("a.mp4", "a.mp4", MediaKind::Video)])
            .unwrap();

        assert_eq!(resolve_scope(MediaSortField::Duration, None, None), None);

        let metadata = Arc::new(FakeReader::new(|_| Ok(Some(duration_metadata(1_000)))));
        let recorder = Recorder::new();
        let indexer = recorder.attach(MetadataIndexer::new(
            library,
            store.clone(),
            metadata.clone(),
            None,
        ));

        indexer.request(MediaQuery::default());
        wait_idle(&indexer);

        assert_eq!(metadata.call_count(), 0);
        assert_eq!(
            store
                .count_videos_without_metadata(&MediaQuery::default())
                .unwrap(),
            1
        );
        assert!(recorder.progress().is_empty());
        assert!(recorder.finished().is_empty());

        // 「外部引用」这类没有文件夹的汇总范围同样不读取任何内容。
        indexer.request(MediaQuery {
            location_kind: Some(MediaLocationKind::Referenced),
            ..MediaQuery::default()
        });
        wait_idle(&indexer);
        assert_eq!(metadata.call_count(), 0);
    }

    #[test]
    fn requesting_aggregate_scope_stops_the_current_walk() {
        let (workspace, library, store) = create_workspace();

        let mut records = Vec::new();
        for index in 0..2 {
            let name = format!("v{index}.mp4");
            write_file(&workspace, &relative(&["Library", &name]), name.as_bytes());
            records.push(library_record(&name, &name, MediaKind::Video));
        }
        store.add_media(&records).unwrap();

        let metadata = Arc::new(BlockingReader::new());
        let recorder = Recorder::new();
        let indexer = recorder.attach(MetadataIndexer::new(
            library,
            store.clone(),
            metadata.clone(),
            None,
        ));

        indexer.request(folder_scope(""));
        assert!(metadata.wait_started(TEST_TIMEOUT));

        indexer.request(MediaQuery::default());
        wait_idle(&indexer);

        assert_eq!(metadata.call_count(), 1);
        assert_eq!(recorder.progress().len(), 0);
        assert_eq!(recorder.finished().len(), 1);
        assert_eq!(
            store
                .count_videos_without_metadata(&MediaQuery::default())
                .unwrap(),
            2
        );
    }

    #[test]
    fn reader_failure_leaves_the_file_pending_and_does_not_terminate() {
        let (workspace, library, store) = create_workspace();

        write_file(&workspace, &relative(&["Library", "bad.mp4"]), b"bad");
        write_file(&workspace, &relative(&["Library", "good.mp4"]), b"good");
        let inserted = store
            .add_media(&[
                library_record("bad.mp4", "bad.mp4", MediaKind::Video),
                library_record("good.mp4", "good.mp4", MediaKind::Video),
            ])
            .unwrap();
        let ids = ids_by_name(&inserted);

        let metadata = Arc::new(FakeReader::new(|path| {
            if path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("bad.mp4"))
            {
                Err(crate::error::Error::Other("读取失败".to_string()))
            } else {
                Ok(Some(duration_metadata(2_000)))
            }
        }));
        let recorder = Recorder::new();
        let indexer = recorder.attach(MetadataIndexer::new(
            library,
            store.clone(),
            metadata.clone(),
            None,
        ));

        indexer.request(folder_scope(""));
        wait_idle(&indexer);

        assert_eq!(metadata.call_count(), 2);
        // 读取器失败是基础设施故障：不写空行，文件保持待处理，下次运行会重试。
        assert!(store.get_metadata(ids["bad.mp4"]).unwrap().is_none());
        assert_eq!(
            store
                .count_videos_without_metadata(&MediaQuery::default())
                .unwrap(),
            1
        );
        assert_eq!(
            store
                .get_metadata(ids["good.mp4"])
                .unwrap()
                .unwrap()
                .duration_ms,
            Some(2_000)
        );
        assert_eq!(
            recorder.finished(),
            vec![MetadataIndexProgress::new(2, 2, 1)]
        );
    }

    #[test]
    fn scope_equality_matches_legacy_rules() {
        let base = folder_scope("Clips");
        let same = folder_scope("clips");
        assert!(is_same_scope(&base, &same));

        let mut different_subfolders = folder_scope("Clips");
        different_subfolders.include_subfolders = true;
        assert!(!is_same_scope(&base, &different_subfolders));

        let mut different_kind = folder_scope("Clips");
        different_kind.location_kind = Some(MediaLocationKind::Referenced);
        assert!(!is_same_scope(&base, &different_kind));

        assert!(is_same_scope(
            &MediaQuery::default(),
            &MediaQuery::default()
        ));

        // 排序字段、筛选与搜索不属于旧版 IsSameScope 的比较范围。
        let mut filtered_same = folder_scope("CLIPS");
        filtered_same.sort_field = MediaSortField::Duration;
        filtered_same.search_text = Some("x".to_string());
        assert!(is_same_scope(&base, &filtered_same));
    }

    #[test]
    fn constants_match_legacy() {
        assert_eq!(BATCH_SIZE, 24);
        assert_eq!(PAUSE_BETWEEN_FILES, Duration::from_millis(10));
    }

    /// 把调用转发给真实 SQLite 存储，并记录未元数据视频查询的游标与上限。
    struct RecordingStore {
        inner: Arc<SqliteLibraryStore>,
        queries: Mutex<Vec<(i64, i64)>>,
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

    impl LibraryBackend for RecordingStore {
        fn library(&self) -> &Library {
            self.inner.library()
        }

        fn query_videos_without_metadata(
            &self,
            scope: &MediaQuery,
            after_id: i64,
            limit: i64,
        ) -> Result<Vec<MediaRecord>> {
            lock_or_recover(&self.queries).push((after_id, limit));
            self.inner
                .query_videos_without_metadata(scope, after_id, limit)
        }

        fn count_videos_without_metadata(&self, scope: &MediaQuery) -> Result<usize> {
            self.inner.count_videos_without_metadata(scope)
        }

        delegate_backend! {
            query_media(query: &MediaQuery) -> Result<Vec<MediaRecord>>;
            count_media(query: &MediaQuery) -> Result<usize>;
            query_video_durations(scope: &MediaQuery) -> Result<Vec<VideoDurationEntry>>;
            add_media(records: &[MediaRecord]) -> Result<Vec<MediaRecord>>;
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
}
