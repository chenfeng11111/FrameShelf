use std::fs::{self, FileTimes, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use tempfile::{TempDir, tempdir};

use super::cache::{ThumbnailCache, has_jpg_extension};
use super::gate::lock;
use super::lookup::thumbnail_path;
use super::service::{GENERATION_CONCURRENCY, ThumbnailService};
use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{Library, MediaKind, MediaLocationKind, MediaRecord};
use crate::services::covers;
use crate::services::null::NullThumbnailGenerator;
use crate::services::playback::MediaPlaybackCoordinator;
use crate::traits::{ThumbnailGenerator, ThumbnailProvider, ThumbnailRequest};

mod cache;
mod cancellation;
mod concurrency;
mod generation;
mod lookup;

const FAKE_JPEG: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00, 0x01,
    0x00, 0x01, 0x00, 0x00, 0xFF, 0xD9,
];

type Probe = Arc<dyn Fn(&ThumbnailRequest) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FakeBehavior {
    /// 写出缩略图并返回成功。
    Write,
    /// 返回 `Ok(false)`（无法生成）。
    Skip,
    /// 返回非取消错误。
    Error,
    /// 写出目标文件后返回取消错误，用于验证临时文件清理。
    CancelAfterWrite,
    /// 写出目标文件后返回非取消错误。
    ErrorAfterWrite,
    /// 第一次调用时 panic（模拟平台代码崩溃），之后的调用返回“无法生成”。
    PanicOnce,
}

struct FakeGenerator {
    name: &'static str,
    calls: AtomicUsize,
    active: AtomicUsize,
    max_concurrency: AtomicUsize,
    behavior: FakeBehavior,
    delay: Duration,
    payload_size: Option<usize>,
    payload: Option<Vec<u8>>,
    log: Option<Arc<Mutex<Vec<String>>>>,
    requests: Mutex<Vec<ThumbnailRequest>>,
    capture_positions: Mutex<Vec<i64>>,
    probe: Option<Probe>,
}

impl FakeGenerator {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            calls: AtomicUsize::new(0),
            active: AtomicUsize::new(0),
            max_concurrency: AtomicUsize::new(0),
            behavior: FakeBehavior::Write,
            delay: Duration::ZERO,
            payload_size: None,
            payload: None,
            log: None,
            requests: Mutex::new(Vec::new()),
            capture_positions: Mutex::new(Vec::new()),
            probe: None,
        }
    }

    fn failing(name: &'static str) -> Self {
        Self {
            behavior: FakeBehavior::Skip,
            ..Self::new(name)
        }
    }

    fn with_behavior(mut self, behavior: FakeBehavior) -> Self {
        self.behavior = behavior;
        self
    }

    fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    fn with_payload_size(mut self, payload_size: usize) -> Self {
        self.payload_size = Some(payload_size);
        self
    }

    fn with_payload(mut self, payload: Vec<u8>) -> Self {
        self.payload = Some(payload);
        self
    }

    fn with_log(mut self, log: Arc<Mutex<Vec<String>>>) -> Self {
        self.log = Some(log);
        self
    }

    fn with_probe(mut self, probe: Probe) -> Self {
        self.probe = Some(probe);
        self
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn max_concurrency(&self) -> usize {
        self.max_concurrency.load(Ordering::SeqCst)
    }

    fn requests(&self) -> Vec<ThumbnailRequest> {
        self.requests.lock().unwrap().clone()
    }

    fn capture_positions(&self) -> Vec<i64> {
        self.capture_positions.lock().unwrap().clone()
    }

    fn run(&self, request: &ThumbnailRequest, cancel: &CancelToken) -> Result<bool> {
        match self.behavior {
            FakeBehavior::Skip => return Ok(false),
            FakeBehavior::Error => {
                return Err(Error::Other(format!("{} 生成失败", self.name)));
            }
            FakeBehavior::PanicOnce => {
                if self.calls.load(Ordering::SeqCst) == 1 {
                    panic!("{} 生成器崩溃", self.name);
                }
                return Ok(false);
            }
            _ => {}
        }

        wait_with_cancel(self.delay, cancel)?;

        if let Some(probe) = &self.probe {
            probe(request);
        }

        let bytes = if let Some(payload) = &self.payload {
            payload.clone()
        } else if let Some(size) = self.payload_size {
            vec![0u8; size]
        } else {
            FAKE_JPEG.to_vec()
        };

        cancel.check()?;
        fs::write(&request.destination_path, &bytes)?;

        match self.behavior {
            FakeBehavior::CancelAfterWrite => Err(Error::Cancelled),
            FakeBehavior::ErrorAfterWrite => Err(Error::Other(format!("{} 写完后失败", self.name))),
            _ => Ok(true),
        }
    }
}

impl ThumbnailGenerator for FakeGenerator {
    fn name(&self) -> &'static str {
        self.name
    }

    fn try_generate(&self, request: &ThumbnailRequest, cancel: &CancelToken) -> Result<bool> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_concurrency.fetch_max(active, Ordering::SeqCst);

        if let Some(log) = &self.log {
            log.lock().unwrap().push(self.name.to_string());
        }
        self.requests.lock().unwrap().push(request.clone());

        let result = self.run(request, cancel);
        self.active.fetch_sub(1, Ordering::SeqCst);
        result
    }

    fn try_generate_at(
        &self,
        request: &ThumbnailRequest,
        position_ms: i64,
        cancel: &CancelToken,
    ) -> Result<bool> {
        self.capture_positions.lock().unwrap().push(position_ms);
        cancel.check()?;
        if self.behavior == FakeBehavior::Skip {
            return Ok(false);
        }
        fs::write(&request.destination_path, FAKE_JPEG)?;
        Ok(true)
    }
}

fn wait_with_cancel(delay: Duration, cancel: &CancelToken) -> Result<()> {
    if delay.is_zero() {
        return cancel.check();
    }

    let deadline = Instant::now() + delay;

    loop {
        cancel.check()?;
        let now = Instant::now();

        if now >= deadline {
            return Ok(());
        }

        thread::sleep((deadline - now).min(Duration::from_millis(10)));
    }
}

fn playback() -> Arc<MediaPlaybackCoordinator> {
    Arc::new(MediaPlaybackCoordinator::new())
}

fn library_in(workspace: &TempDir) -> Library {
    let root = workspace.path().join("library");
    fs::create_dir_all(&root).unwrap();
    Library::new(root.to_string_lossy().into_owned(), "测试库")
}

fn create_record(id: i64, file_name: &str, kind: MediaKind) -> MediaRecord {
    MediaRecord {
        id,
        location_kind: MediaLocationKind::Library,
        stored_path: file_name.to_string(),
        folder: String::new(),
        file_name: file_name.to_string(),
        kind,
        size_bytes: 1,
        last_write_time: "2026-12-19T08:30:00+00:00".to_string(),
        imported_at: "2026-12-19T08:31:00+00:00".to_string(),
        rating: 0,
    }
}

fn create_media_file(library: &Library, record: &MediaRecord) -> PathBuf {
    let path = library.resolve_path(record).unwrap();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, FAKE_JPEG).unwrap();
    path
}

fn now_minus(duration: Duration) -> SystemTime {
    SystemTime::now()
        .checked_sub(duration)
        .expect("时间减法不应溢出")
}

fn set_accessed(path: &Path, time: SystemTime) {
    let metadata = fs::metadata(path).unwrap();
    let modified = metadata.modified().unwrap_or(time);
    let file = OpenOptions::new().write(true).open(path).unwrap();
    file.set_times(FileTimes::new().set_accessed(time).set_modified(modified))
        .unwrap();
}

fn set_modified(path: &Path, time: SystemTime) {
    let metadata = fs::metadata(path).unwrap();
    let accessed = metadata.accessed().unwrap_or(time);
    let file = OpenOptions::new().write(true).open(path).unwrap();
    file.set_times(FileTimes::new().set_accessed(accessed).set_modified(time))
        .unwrap();
}

fn current_access_is_recent(path: &Path, within: Duration) -> bool {
    fs::metadata(path)
        .and_then(|metadata| metadata.accessed())
        .ok()
        .and_then(|accessed| SystemTime::now().duration_since(accessed).ok())
        .is_some_and(|elapsed| elapsed < within)
}

fn create_entry(directory: &Path, name: &str, length: usize, hours_ago: f64) -> PathBuf {
    fs::create_dir_all(directory).unwrap();
    let path = directory.join(name);
    fs::write(&path, vec![0u8; length]).unwrap();
    let age = Duration::from_secs_f64(hours_ago * 3600.0);
    set_accessed(&path, now_minus(age));
    path
}

fn count_jpg_entries(directory: &Path) -> usize {
    fs::read_dir(directory)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| has_jpg_extension(&entry.path()))
                .count()
        })
        .unwrap_or(0)
}

fn count_entries(directory: &Path) -> usize {
    fs::read_dir(directory)
        .map(|entries| entries.count())
        .unwrap_or(0)
}

fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;

    loop {
        if condition() {
            return true;
        }

        if Instant::now() >= deadline {
            return false;
        }

        thread::sleep(Duration::from_millis(10));
    }
}

fn service_with(
    generators: Vec<Arc<FakeGenerator>>,
    playback: &Arc<MediaPlaybackCoordinator>,
    cache_limit_bytes: i64,
) -> ThumbnailService {
    let generators = generators
        .into_iter()
        .map(|generator| generator as Arc<dyn ThumbnailGenerator>)
        .collect();
    ThumbnailService::new(generators, Arc::clone(playback), cache_limit_bytes)
}

fn typed_service(
    shell: &Arc<FakeGenerator>,
    video: &Arc<FakeGenerator>,
    image: &Arc<FakeGenerator>,
    playback: &Arc<MediaPlaybackCoordinator>,
    cache_limit_bytes: i64,
) -> ThumbnailService {
    ThumbnailService::new_with_kind_generators(
        Arc::clone(shell) as Arc<dyn ThumbnailGenerator>,
        Arc::clone(video) as Arc<dyn ThumbnailGenerator>,
        Arc::clone(image) as Arc<dyn ThumbnailGenerator>,
        Arc::clone(playback),
        cache_limit_bytes,
    )
}

#[cfg(windows)]
fn hold_file_open(path: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;

    // share_mode(0) 阻止其它句柄删除该文件，模拟资源管理器/播放器占用。
    OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .unwrap()
}

fn assert_no_temporary_files(directory: &Path) {
    if let Ok(entries) = fs::read_dir(directory) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().unwrap().to_string_lossy();
            assert!(
                !name.ends_with(".tmp"),
                "不应留下临时文件：{}",
                path.display()
            );
        }
    }
}
