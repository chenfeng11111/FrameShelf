//! 缩略图生成与缓存服务。
//!
//! 本模块对应旧版 `Services/ThumbnailService.cs`（以及 `IThumbnailService.cs`）与
//! `Services/ThumbnailCache.cs`：
//!
//! - [`ThumbnailService`] 负责缓存命中判断、按优先级调用注入的 [`ThumbnailGenerator`]、
//!   生成临时文件后原子改名、限制同时生成的数量、播放占用延后与同记录并发请求合并；
//! - [`ThumbnailCache`] 负责访问时间（写入缩略图文件自身的最后访问时间）、目录大小内存跟踪、
//!   保护刚交给调用方的缩略图以及按最久未使用顺序把缓存清理到上限的 90%。
//!
//! 某条记录的缩略图保存为
//! `<资源库根>/.frameshelf/thumbnails/<id>.jpg`，当媒体文件在缩略图生成之后被修改
//! （超过 1 秒容差）时会重新生成。处理流程遵循旧版：先请求 Windows Shell，视频回退到
//! libmpv 截帧，图片回退到 Skia，第一个成功的生成器胜出。缓存通过优先删除最久未使用
//! 的缩略图，保持在配置的大小上限之内。
//!
//! 与旧版的差异仅在并发模型：旧版是异步 API，这里全部是同步阻塞 API；缓存命中后的访问
//! 时间更新与上限检查仍放到后台线程执行，不阻塞调用方。

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs::{self, FileTimes, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{Library, MediaKind, MediaRecord};
use crate::services::covers;
use crate::services::playback::MediaPlaybackCoordinator;
use crate::traits::{ThumbnailGenerator, ThumbnailProvider, ThumbnailRequest};

/// 缩略图在媒体文件写入后的一秒之内仍然有效；这点容差用于吸收文件系统粗糙的时间戳精度。
const STALE_TOLERANCE: Duration = Duration::from_secs(1);

/// 清理后留空的空间占上限的比例。若恰好清理到上限，之后每写入一张缩略图都要重新
/// 列出整个目录。
const TRIM_TARGET_NUMERATOR: i128 = 9;
const TRIM_TARGET_DENOMINATOR: i128 = 10;

/// 已记录的访问时间可复用多久，之后才重新写入文件。
const ACCESS_WRITE_INTERVAL: Duration = Duration::from_secs(60);

/// 等待串行锁或并发请求时的轮询间隔，用于及时响应取消。
const WAIT_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// 等待同一条记录的共享生成任务的最长时间；超过后等待者放弃（leader 仍可继续）。
const IN_FLIGHT_WAIT_TIMEOUT: Duration = Duration::from_secs(120);

/// 同时生成的缩略图数量上限。旧版是全局串行（1），一个卡住的文件会让网格里所有其它
/// 缩略图一起排队；放宽到 2 之后，卡住的文件最多占住一半的生成能力。
const GENERATION_CONCURRENCY: usize = 2;

/// 刚交给调用方的缩略图在这段时间内不会被缓存清理删除：调用方可能还没来得及读取它。
const PIN_DURATION: Duration = Duration::from_secs(60);

/// 保护中的缩略图数量达到该值时，先清掉已过期的条目。
const MAX_PINNED_ENTRIES: usize = 4096;

/// 缩略图改名覆盖旧文件时的尝试次数；目标被短暂占用（资源管理器、杀毒软件）时重试。
const RENAME_ATTEMPTS: usize = 3;

/// 两次改名尝试之间的等待。
const RENAME_RETRY_DELAY: Duration = Duration::from_millis(50);

/// 生成临时文件唯一标识的进程内计数器。
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 可取消的计数信号量（对应旧版 `SemaphoreSlim` 的 `WaitAsync(cancellationToken)`）。
///
/// 同步 API 中等待许可时按短间隔轮询取消令牌，避免调用方取消后仍一直阻塞。
#[derive(Debug)]
struct Gate {
    available: Mutex<usize>,
    changed: Condvar,
}

impl Gate {
    /// 只有一个许可的互斥锁。
    fn new() -> Self {
        Self::with_permits(1)
    }

    fn with_permits(permits: usize) -> Self {
        Self {
            available: Mutex::new(permits.max(1)),
            changed: Condvar::new(),
        }
    }

    fn acquire(&self, cancel: &CancelToken) -> Result<GateGuard<'_>> {
        cancel.check()?;
        let mut available = lock(&self.available);

        loop {
            if *available > 0 {
                *available -= 1;
                return Ok(GateGuard { gate: self });
            }

            cancel.check()?;
            let (next, _) = self
                .changed
                .wait_timeout(available, WAIT_POLL_INTERVAL)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            available = next;
        }
    }

    fn release(&self) {
        let mut available = lock(&self.available);
        *available += 1;
        self.changed.notify_all();
    }
}

impl Default for Gate {
    fn default() -> Self {
        Self::new()
    }
}

/// 持有 [`Gate`] 期间保持互斥；丢弃时释放。
struct GateGuard<'a> {
    gate: &'a Gate,
}

impl Drop for GateGuard<'_> {
    fn drop(&mut self) {
        self.gate.release();
    }
}

/// 限制资源库内缓存的缩略图所占用的磁盘空间。当缓存超出上限时，优先删除最久未使用的缩略图。
/// 最后访问时间记录在缩略图文件本身上，因此这一顺序在重启、以及其它进程触及缓存之后依然有效。
///
/// 每个缓存目录的大小在两次调用之间以内存方式跟踪，因此检查上限的开销很小；只有当确实需要
/// 清理、或大小仍然未知时，才会列出目录内容。
#[derive(Debug)]
pub struct ThumbnailCache {
    /// 规范化（小写）后的缓存目录 -> 已记录的大小。
    usages: Mutex<HashMap<String, CacheUsage>>,
    /// 规范化（小写）后的缩略图路径 -> 保护截止时刻。
    pinned: Mutex<HashMap<String, Instant>>,
    /// 清理操作串行化（对应旧版 `SemaphoreSlim _trimGate`）。
    trim_gate: Gate,
}

impl Default for ThumbnailCache {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct CacheUsage {
    bytes: Option<i64>,
}

#[derive(Debug, Clone)]
struct CacheEntry {
    path: PathBuf,
    length: i64,
    last_access: SystemTime,
}

impl ThumbnailCache {
    /// 创建空缓存状态。
    pub fn new() -> Self {
        Self {
            usages: Mutex::new(HashMap::new()),
            pinned: Mutex::new(HashMap::new()),
            trim_gate: Gate::new(),
        }
    }

    /// 保护一张刚交给调用方的缩略图：[`Self::trim`] 在 [`PIN_DURATION`] 内不会删除它。
    ///
    /// 命中缓存的路径会立即返回给界面，界面随后才去读取并解码；清理若在这之间删掉文件，
    /// 界面会把该记录记为“本次会话不再重试”。新生成的缩略图同样受保护。
    pub fn pin(&self, thumbnail_path: &Path) {
        let mut pinned = lock(&self.pinned);
        let now = Instant::now();

        if pinned.len() >= MAX_PINNED_ENTRIES {
            pinned.retain(|_, until| *until > now);
        }

        pinned.insert(pin_key(thumbnail_path), now + PIN_DURATION);
    }

    fn is_pinned(&self, thumbnail_path: &Path) -> bool {
        let key = pin_key(thumbnail_path);
        let mut pinned = lock(&self.pinned);

        match pinned.get(&key) {
            Some(until) if *until > Instant::now() => true,
            Some(_) => {
                pinned.remove(&key);
                false
            }
            None => false,
        }
    }

    /// 记录某个缩略图被使用过，使它比无人查看的缩略图保留得更久。
    ///
    /// 访问时间写在缩略图文件自身；距上次访问未超过 1 分钟时不再写回，避免频繁写盘。
    /// 任何 IO/权限错误都忽略（访问时间写不进去，只会让该条目看起来更旧）。
    pub fn touch(&self, thumbnail_path: &Path) {
        if thumbnail_path.as_os_str().is_empty() {
            return;
        }

        let Ok(metadata) = fs::metadata(thumbnail_path) else {
            return;
        };

        if !metadata.is_file() {
            return;
        }

        let now = SystemTime::now();

        if let Ok(last_access) = metadata.accessed() {
            match now.duration_since(last_access) {
                Ok(elapsed) if elapsed < ACCESS_WRITE_INTERVAL => return,
                Ok(_) => {}
                // 访问时间在未来：旧版 `now - lastAccess < interval` 为真，直接返回。
                Err(_) => return,
            }
        }

        let Ok(file) = OpenOptions::new().write(true).open(thumbnail_path) else {
            return;
        };

        // 只更新最后访问时间，保留最后写入时间（旧版只调用 File.SetLastAccessTimeUtc）。
        let times = match metadata.modified() {
            Ok(modified) => FileTimes::new().set_accessed(now).set_modified(modified),
            Err(_) => FileTimes::new().set_accessed(now),
        };

        let _ = file.set_times(times);
    }

    /// 记录新增或替换缩略图之后缓存字节数的变化。
    ///
    /// 只有该目录的大小已被记录过时才会更新（与旧版 `Track` 一致），负数结果截断到 0。
    pub fn track(&self, directory: &Path, delta_bytes: i64) {
        let key = usage_key(directory);
        let mut usages = lock(&self.usages);

        if let Some(usage) = usages.get_mut(&key)
            && let Some(total) = usage.bytes
        {
            usage.bytes = Some(total.saturating_add(delta_bytes).max(0));
        }
    }

    /// 返回该目录的缓存当前占用的字节数（重新列出目录并更新内存记录）。
    pub fn get_size(&self, directory: &Path) -> i64 {
        let entries = list_entries(directory);
        let size = entries.iter().map(|entry| entry.length).sum();
        self.set_usage(directory, size);
        size
    }

    /// 当缓存超过 `limit_bytes` 时删除最久未使用的缩略图。返回删除的缩略图数量。
    ///
    /// 上限为零或更小表示不限制缓存大小。若内存中记录的目录大小仍在上限之内，直接返回 0，
    /// 不列出目录；否则列出目录并按最久未使用顺序删除到不超过上限的 90%。
    pub fn enforce_limit(
        &self,
        directory: &Path,
        limit_bytes: i64,
        cancel: &CancelToken,
    ) -> Result<usize> {
        if limit_bytes <= 0 || !self.needs_trim(directory, limit_bytes) {
            return Ok(0);
        }

        // 对应旧版 Task.Run(..., cancellationToken)：排队前已取消时返回取消。
        cancel.check()?;

        // 在本次调用等待期间，另一次调用发起的清理可能已经完成。
        if !self.needs_trim(directory, limit_bytes) {
            return Ok(0);
        }

        self.trim(directory, limit_bytes, cancel)
    }

    /// 列出缓存内容并删除最久未使用的缩略图，直到总大小不超过上限的 90%。
    /// 返回删除的缩略图数量。
    ///
    /// 只统计 `directory` 顶层的 `.jpg` 文件（扩展名比较不区分大小写，不递归）。删除时按
    /// 最后访问时间升序、同一时间按完整路径 Ordinal 升序逐个删除；刚交给调用方、仍在保护期
    /// 内的缩略图（[`Self::pin`]）以及删除失败的条目保留，留待下次清理重试。取消时返回
    /// [`Error::Cancelled`]。
    pub fn trim(&self, directory: &Path, limit_bytes: i64, cancel: &CancelToken) -> Result<usize> {
        if limit_bytes <= 0 {
            return Ok(0);
        }

        let _guard = self.trim_gate.acquire(cancel)?;

        let mut entries = list_entries(directory);
        let mut total: i64 = entries.iter().map(|entry| entry.length).sum();
        self.set_usage(directory, total);

        if total <= limit_bytes {
            return Ok(0);
        }

        let target = trim_target(limit_bytes);
        let mut deleted = 0usize;

        // 访问时间最旧的排在前面：最久无人查看的缩略图最先被删除。
        entries.sort_by(|left, right| {
            left.last_access
                .cmp(&right.last_access)
                .then_with(|| compare_path_ordinal(&left.path, &right.path))
        });

        for entry in entries {
            if total <= target {
                break;
            }

            cancel.check()?;

            // 刚交给调用方的缩略图可能还没被读取：跳过，留到保护期结束后再清理。
            if self.is_pinned(&entry.path) {
                continue;
            }

            match fs::remove_file(&entry.path) {
                Ok(()) => {
                    total -= entry.length;
                    deleted += 1;
                }
                Err(_) => {
                    // 正在被使用的缩略图会留在缓存中；下次清理时再重试。
                }
            }
        }

        self.set_usage(directory, total);
        Ok(deleted)
    }

    fn needs_trim(&self, directory: &Path, limit_bytes: i64) -> bool {
        let usages = lock(&self.usages);
        match usages.get(&usage_key(directory)) {
            Some(CacheUsage { bytes: Some(size) }) => *size > limit_bytes,
            _ => true,
        }
    }

    fn set_usage(&self, directory: &Path, bytes: i64) {
        let mut usages = lock(&self.usages);
        let usage = usages.entry(usage_key(directory)).or_default();
        usage.bytes = Some(bytes);
    }
}

fn usage_key(directory: &Path) -> String {
    directory.to_string_lossy().to_lowercase()
}

fn pin_key(thumbnail_path: &Path) -> String {
    thumbnail_path.to_string_lossy().to_lowercase()
}

/// 对应旧版 `(long)(limitBytes * TrimTargetRatio)`（向上限的 90% 取整）。
fn trim_target(limit_bytes: i64) -> i64 {
    ((i128::from(limit_bytes) * TRIM_TARGET_NUMERATOR) / TRIM_TARGET_DENOMINATOR) as i64
}

/// 对应旧版 `StringComparer.Ordinal`：按 UTF-16 码元比较路径字符串。
fn compare_path_ordinal(left: &Path, right: &Path) -> Ordering {
    let left = left.to_string_lossy();
    let right = right.to_string_lossy();
    left.encode_utf16().cmp(right.encode_utf16())
}

/// 只接受 `.jpg` 扩展名（不区分大小写）的普通文件；无法列出的目录按空缓存处理。
fn list_entries(directory: &Path) -> Vec<CacheEntry> {
    let mut entries = Vec::new();
    let Ok(read_dir) = fs::read_dir(directory) else {
        return entries;
    };

    for entry in read_dir.flatten() {
        let path = entry.path();

        if !has_jpg_extension(&path) {
            continue;
        }

        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };

        if !metadata.is_file() {
            continue;
        }

        let last_access = metadata.accessed().unwrap_or(UNIX_EPOCH);
        entries.push(CacheEntry {
            path,
            length: metadata.len() as i64,
            last_access,
        });
    }

    entries
}

fn has_jpg_extension(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };

    let bytes = name.as_bytes();
    bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".jpg")
}

/// 注入到 [`ThumbnailService`] 的生成器管线。
enum GeneratorPipeline {
    /// 按注入顺序依次尝试全部生成器（不区分媒体类型）。
    Ordered(Vec<Arc<dyn ThumbnailGenerator>>),
    /// 与旧版一致：先 Shell（适用所有类型），失败后视频用 libmpv 截帧、图片用 Skia。
    Typed {
        shell: Arc<dyn ThumbnailGenerator>,
        video: Arc<dyn ThumbnailGenerator>,
        image: Arc<dyn ThumbnailGenerator>,
    },
}

#[derive(Debug, Clone)]
enum InFlightState {
    Pending,
    Done(Option<PathBuf>),
    Cancelled,
}

/// 同一条记录的并发请求共享的生成任务。
#[derive(Debug)]
struct InFlight {
    state: Mutex<InFlightState>,
    changed: Condvar,
}

impl InFlight {
    fn new() -> Self {
        Self {
            state: Mutex::new(InFlightState::Pending),
            changed: Condvar::new(),
        }
    }
}

/// 单飞 leader 的 RAII 守卫。
///
/// leader 在 `generate_core` 中 panic 或提前返回时，丢弃守卫会移除共享条目并把状态
/// 置为“已完成（无缩略图）”，等待者随即被唤醒；否则条目会永远停在 `Pending`，
/// 该记录此后再也无法生成缩略图。
struct LeaderGuard<'a> {
    service: &'a ThumbnailService,
    key: String,
    entry: Arc<InFlight>,
    finished: bool,
}

impl Drop for LeaderGuard<'_> {
    fn drop(&mut self) {
        if self.finished {
            return;
        }

        {
            let mut in_flight = lock(&self.service.in_flight);
            if in_flight
                .get(&self.key)
                .is_some_and(|current| Arc::ptr_eq(current, &self.entry))
            {
                in_flight.remove(&self.key);
            }
        }

        let mut state = lock(&self.entry.state);
        if matches!(*state, InFlightState::Pending) {
            *state = InFlightState::Done(None);
            self.entry.changed.notify_all();
        }
    }
}

/// 生成并缓存资源库的缩略图。
///
/// 某条记录的缩略图保存为 `<library>/.frameshelf/thumbnails/<id>.jpg`，当媒体文件在缩略图
/// 生成之后被修改时会重新生成。生成器由构造时按顺序注入，第一个成功的生成器胜出。
pub struct ThumbnailService {
    pipeline: GeneratorPipeline,
    cache: Arc<ThumbnailCache>,
    playback: Arc<MediaPlaybackCoordinator>,
    cache_limit_bytes: i64,
    generation_gate: Gate,
    in_flight: Mutex<HashMap<String, Arc<InFlight>>>,
}

impl ThumbnailService {
    /// 创建使用给定生成器的服务，生成器按注入顺序依次尝试。
    ///
    /// 每个生成器都会收到包含媒体类型（[`ThumbnailRequest::kind`]）的请求；不适用于该类型的
    /// 生成器应返回 `Ok(false)` 以便回退到下一个。需要严格复刻旧版「Shell → libmpv（视频）/
    /// Skia（图片）」按类型选择生成器的行为时，请使用
    /// [`new_with_kind_generators`](Self::new_with_kind_generators)。
    ///
    /// `cache_limit_bytes` 为单个资源库缩略图缓存的字节上限，`<= 0` 表示不限制。
    /// 媒体文件正在预览播放时，服务会等待播放暂停或结束后再生成。
    pub fn new(
        generators: Vec<Arc<dyn ThumbnailGenerator>>,
        playback: Arc<MediaPlaybackCoordinator>,
        cache_limit_bytes: i64,
    ) -> Self {
        Self::from_pipeline(
            GeneratorPipeline::Ordered(generators),
            playback,
            cache_limit_bytes,
        )
    }

    /// 按旧版 `ThumbnailService` 的三个生成器槽位创建服务：
    /// 先尝试 `shell`，失败后视频使用 `video`（libmpv 截帧）、图片使用 `image`（Skia）。
    ///
    /// 这是旧版构造函数的等价形态：`ProduceAsync` 绝不会把视频交给图片生成器，也不会把图片
    /// 交给视频生成器。
    pub fn new_with_kind_generators(
        shell: Arc<dyn ThumbnailGenerator>,
        video: Arc<dyn ThumbnailGenerator>,
        image: Arc<dyn ThumbnailGenerator>,
        playback: Arc<MediaPlaybackCoordinator>,
        cache_limit_bytes: i64,
    ) -> Self {
        Self::from_pipeline(
            GeneratorPipeline::Typed {
                shell,
                video,
                image,
            },
            playback,
            cache_limit_bytes,
        )
    }

    fn from_pipeline(
        pipeline: GeneratorPipeline,
        playback: Arc<MediaPlaybackCoordinator>,
        cache_limit_bytes: i64,
    ) -> Self {
        Self {
            pipeline,
            cache: Arc::new(ThumbnailCache::new()),
            playback,
            cache_limit_bytes,
            generation_gate: Gate::with_permits(GENERATION_CONCURRENCY),
            in_flight: Mutex::new(HashMap::new()),
        }
    }

    /// 本服务使用的缩略图缓存状态。
    pub fn cache(&self) -> &ThumbnailCache {
        &self.cache
    }

    /// 返回该记录的缩略图路径，需要时在资源库中生成并缓存缩略图。
    /// 媒体文件不存在或所有生成器都失败时返回 `Ok(None)`；取消时返回 [`Error::Cancelled`]。
    ///
    /// 流水线顺序：缓存命中检查（媒体文件必须存在；缩略图存在且
    /// `媒体最后写入时间 - 缩略图最后写入时间 <= 1 秒` 视为新鲜）→ 按注入的生成器顺序生成 →
    /// 都没有成功则返回 `None`。命中缓存时在后台更新访问时间并检查缓存上限。
    pub fn get_thumbnail(
        &self,
        library: &Library,
        record: &MediaRecord,
        cancel: &CancelToken,
    ) -> Result<Option<PathBuf>> {
        cancel.check()?;

        // 自定义封面单独保存在 covers 目录，优先级高于自动缩略图缓存；
        // 命中后不做缓存上限清理，也不会被缩略图 LRU 回收。
        let custom_cover = covers::cover_path(library, record.id);
        if custom_cover.is_file() {
            return Ok(Some(custom_cover));
        }

        let Some(media_path) = crate::services::path_guard::resolve_record_path(library, record)
        else {
            return Ok(None);
        };
        let thumbnail_path = thumbnail_path(library, record);

        // 三次文件系统查询决定能否复用已缓存的缩略图；它们构成一次缓存命中的全部开销。
        let status = check_cache(&thumbnail_path, &media_path);

        match status {
            CacheStatus::MediaMissing => return Ok(None),
            CacheStatus::Fresh => {
                // 缩略图正在使用中，因此不会是缓存上限下次删除的对象：先保护它，再在后台
                // 更新访问时间并检查上限；显示卡片从不等待目录扫描。
                self.cache.pin(&thumbnail_path);
                self.schedule_cache_maintenance(library, &thumbnail_path);
                return Ok(Some(thumbnail_path));
            }
            CacheStatus::Stale => {}
        }

        let key = build_key(library, record);

        // 同一条记录可能被同时请求多次；实际工作只执行一次。
        loop {
            let (entry, is_leader) = {
                let mut in_flight = lock(&self.in_flight);
                match in_flight.get(&key) {
                    Some(existing) => (Arc::clone(existing), false),
                    None => {
                        let entry = Arc::new(InFlight::new());
                        in_flight.insert(key.clone(), Arc::clone(&entry));
                        (entry, true)
                    }
                }
            };

            if !is_leader {
                match wait_for_in_flight(&entry, cancel) {
                    Ok(path) => return Ok(path),
                    Err(Error::Cancelled) => {
                        // The shared leader was cancelled (for example because its
                        // card scrolled away) while this caller is still active.
                        // Propagate only our own cancellation; otherwise retry and
                        // become the new leader instead of surfacing a bogus
                        // "thumbnail unavailable" result.
                        cancel.check()?;
                        continue;
                    }
                    Err(error) => return Err(error),
                }
            }

            // leader：守卫保证 panic 或提前返回时条目也会被移除、等待者也会被唤醒，
            // 否则该记录会永远停在 Pending，此后再也无法生成缩略图。
            let mut leader = LeaderGuard {
                service: self,
                key: key.clone(),
                entry: Arc::clone(&entry),
                finished: false,
            };

            let result = self.generate_core(library, record, &media_path, cancel);
            let outcome = match &result {
                Ok(path) => InFlightState::Done(path.clone()),
                Err(Error::Cancelled) => InFlightState::Cancelled,
                Err(_) => InFlightState::Done(None),
            };

            // 共享任务一完成就会移除该条目，因此提前放弃的调用方不会让下一个调用方再跑一遍。
            {
                let mut in_flight = lock(&self.in_flight);
                if in_flight
                    .get(&key)
                    .is_some_and(|current| Arc::ptr_eq(current, &entry))
                {
                    in_flight.remove(&key);
                }
            }

            {
                let mut state = lock(&entry.state);
                *state = outcome;
                entry.changed.notify_all();
            }

            leader.finished = true;
            drop(leader);

            return match result {
                Ok(path) => Ok(path),
                Err(Error::Cancelled) => Err(Error::Cancelled),
                Err(_) => Ok(None),
            };
        }
    }

    /// 当资源库的缓存超过配置的上限时，删除最近最少使用的缓存缩略图。
    ///
    /// 打开资源库时也会调用它，这样之前会话遗留的缓存同样会被限制在上限之内。
    /// 上限 `<= 0` 时不清理；IO/权限错误保持缓存原样，下一次请求再重试；取消时返回
    /// [`Error::Cancelled`]。
    pub fn ensure_cache_within_limit(&self, library: &Library, cancel: &CancelToken) -> Result<()> {
        let limit = self.cache_limit_bytes;

        if limit <= 0 {
            return Ok(());
        }

        match self
            .cache
            .enforce_limit(&library.thumbnail_directory(), limit, cancel)
        {
            Ok(_) => Ok(()),
            Err(Error::Cancelled) => Err(Error::Cancelled),
            Err(_) => {
                // 缓存保持原样；下一次请求再重试。
                Ok(())
            }
        }
    }

    /// 命中缓存后在后台更新访问时间并检查缓存上限（对应旧版两个 `Task.Run`）。
    fn schedule_cache_maintenance(&self, library: &Library, thumbnail_path: &Path) {
        let cache = Arc::clone(&self.cache);
        let thumbnail_path = thumbnail_path.to_path_buf();
        let directory = library.thumbnail_directory();
        let limit = self.cache_limit_bytes;

        let _ = thread::Builder::new()
            .name("frameshelf-thumbnail-cache".to_string())
            .spawn(move || {
                cache.touch(&thumbnail_path);

                if limit > 0 {
                    let cancel = CancelToken::new();
                    let _ = cache.enforce_limit(&directory, limit, &cancel);
                }
            });
    }

    /// 播放占用延后与生成许可循环。
    ///
    /// 正向该文件播放时先等待，播放暂停或结束后再生成；随后取得生成许可（同一时刻最多
    /// [`GENERATION_CONCURRENCY`] 张）。等待许可期间可能又开始了播放，此时释放许可后
    /// 重新等待。
    fn generate_core(
        &self,
        library: &Library,
        record: &MediaRecord,
        media_path: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<PathBuf>> {
        let media_path_text = media_path.to_string_lossy().into_owned();

        loop {
            self.playback.wait_while_playing(&media_path_text, cancel)?;
            let guard = self.generation_gate.acquire(cancel)?;

            if self.playback.is_playing(&media_path_text) {
                drop(guard);
                continue;
            }

            let result = self.generate_core_serialized(library, record, media_path, cancel);
            drop(guard);
            return result;
        }
    }

    fn generate_core_serialized(
        &self,
        library: &Library,
        record: &MediaRecord,
        media_path: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<PathBuf>> {
        let directory = library.thumbnail_directory();
        let thumbnail_path = thumbnail_path(library, record);

        if fs::create_dir_all(&directory).is_err() {
            return Ok(None);
        }

        let temp_path = directory.join(format!("{}.{}.tmp", record.id, new_file_token()));

        let result = self.write_thumbnail(
            library,
            &directory,
            &thumbnail_path,
            &temp_path,
            media_path,
            record.kind,
            cancel,
        );

        // 对应旧版 finally：无论成功、失败还是取消都尽量清理临时文件。
        try_delete(&temp_path);

        match result {
            Ok(value) => Ok(value),
            Err(Error::Cancelled) => Err(Error::Cancelled),
            Err(_) => Ok(None),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn write_thumbnail(
        &self,
        library: &Library,
        directory: &Path,
        thumbnail_path: &Path,
        temp_path: &Path,
        media_path: &Path,
        kind: MediaKind,
        cancel: &CancelToken,
    ) -> Result<Option<PathBuf>> {
        let produced = self.produce(media_path, temp_path, kind, cancel)?;

        if !produced {
            return Ok(None);
        }

        let previous_bytes = get_file_length(thumbnail_path);

        // 缩略图会立即出现；写了一半的文件永远不会暴露出来。目标被短暂占用时重试几次；
        // 仍然失败则本次生成视为失败——绝不返回已经过期的旧缩略图（它下次会被重新生成）。
        let mut renamed = false;
        for attempt in 1..=RENAME_ATTEMPTS {
            match fs::rename(temp_path, thumbnail_path) {
                Ok(()) => {
                    renamed = true;
                    break;
                }
                Err(_) if attempt < RENAME_ATTEMPTS => {
                    cancel.check()?;
                    thread::sleep(RENAME_RETRY_DELAY);
                }
                Err(_) => break,
            }
        }

        if !renamed {
            return Ok(None);
        }

        let current_bytes = get_file_length(thumbnail_path);
        self.cache.track(directory, current_bytes - previous_bytes);
        // 新缩略图马上要交给调用方读取：先保护它，再做缓存上限清理。
        self.cache.pin(thumbnail_path);

        // 旧版生成完成后调用 EnsureCacheWithinLimitAsync(library)，不传本次取消令牌。
        let _ = self.ensure_cache_within_limit(library, &CancelToken::new());

        Ok(Some(thumbnail_path.to_path_buf()))
    }

    fn produce(
        &self,
        media_path: &Path,
        temp_path: &Path,
        kind: MediaKind,
        cancel: &CancelToken,
    ) -> Result<bool> {
        let request = ThumbnailRequest {
            source_path: media_path.to_path_buf(),
            destination_path: temp_path.to_path_buf(),
            kind,
        };

        match &self.pipeline {
            GeneratorPipeline::Ordered(generators) => {
                for generator in generators {
                    cancel.check()?;
                    let produced = generator.try_generate(&request, cancel)?;
                    if produced {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            GeneratorPipeline::Typed {
                shell,
                video,
                image,
            } => {
                cancel.check()?;
                if shell.try_generate(&request, cancel)? {
                    return Ok(true);
                }

                cancel.check()?;

                let generator = match kind {
                    MediaKind::Video => video,
                    MediaKind::Image => image,
                };

                generator.try_generate(&request, cancel)
            }
        }
    }

    fn capture_at(
        &self,
        request: &ThumbnailRequest,
        position_ms: i64,
        cancel: &CancelToken,
    ) -> Result<bool> {
        match &self.pipeline {
            GeneratorPipeline::Ordered(generators) => {
                for generator in generators {
                    cancel.check()?;
                    if generator.try_generate_at(request, position_ms, cancel)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            GeneratorPipeline::Typed { video, .. } => {
                cancel.check()?;
                if request.kind == MediaKind::Video {
                    video.try_generate_at(request, position_ms, cancel)
                } else {
                    Ok(false)
                }
            }
        }
    }
}

impl ThumbnailProvider for ThumbnailService {
    fn thumbnail_path(
        &self,
        library: &Library,
        record: &MediaRecord,
        cancel: &CancelToken,
    ) -> Option<PathBuf> {
        match self.get_thumbnail(library, record, cancel) {
            Ok(path) => path,
            Err(error) => {
                if !matches!(error, Error::Cancelled) {
                    eprintln!("FrameShelf: thumbnail lookup failed: {error}");
                }
                None
            }
        }
    }

    fn capture_cover_frame(
        &self,
        library: &Library,
        record: &MediaRecord,
        position_ms: i64,
        destination_path: &Path,
        cancel: &CancelToken,
    ) -> Result<bool> {
        cancel.check()?;
        if record.kind != MediaKind::Video {
            return Ok(false);
        }
        let Some(media_path) = crate::services::path_guard::resolve_record_path(library, record)
        else {
            return Ok(false);
        };
        if !media_path.is_file() {
            return Ok(false);
        }
        let request = ThumbnailRequest {
            source_path: media_path,
            destination_path: destination_path.to_path_buf(),
            kind: record.kind,
        };
        self.capture_at(&request, position_ms, cancel)
    }
}

/// 构造某条记录的缩略图缓存路径：`<资源库根>/.frameshelf/thumbnails/<id>.jpg`。
pub fn thumbnail_path(library: &Library, record: &MediaRecord) -> PathBuf {
    library
        .thumbnail_directory()
        .join(format!("{}.jpg", record.id))
}

/// 报告媒体文件已缓存的缩略图是否可以复用。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CacheStatus {
    /// 媒体文件本身已不存在；无法显示缩略图。
    MediaMissing,
    /// 缓存的缩略图是最新的。
    Fresh,
    /// 媒体文件在缩略图生成之后被修改过。
    Stale,
}

/// 检查媒体文件及其缓存的缩略图。
fn check_cache(thumbnail_path: &Path, media_path: &Path) -> CacheStatus {
    if !media_path.is_file() {
        return CacheStatus::MediaMissing;
    }

    if is_fresh(thumbnail_path, media_path) {
        CacheStatus::Fresh
    } else {
        CacheStatus::Stale
    }
}

/// 当缓存的缩略图比媒体文件更新（允许 1 秒容差）时返回 `true`。
fn is_fresh(thumbnail_path: &Path, media_path: &Path) -> bool {
    if !thumbnail_path.is_file() {
        return false;
    }

    let (Ok(thumbnail_metadata), Ok(media_metadata)) =
        (fs::metadata(thumbnail_path), fs::metadata(media_path))
    else {
        return false;
    };

    let (Ok(thumbnail_write), Ok(media_write)) =
        (thumbnail_metadata.modified(), media_metadata.modified())
    else {
        return false;
    };

    match media_write.duration_since(thumbnail_write) {
        Ok(elapsed) => elapsed <= STALE_TOLERANCE,
        // 缩略图比媒体文件新：差值为负，旧版同样视为新鲜。
        Err(_) => true,
    }
}

fn wait_for_in_flight(entry: &InFlight, cancel: &CancelToken) -> Result<Option<PathBuf>> {
    let mut state = lock(&entry.state);
    let deadline = Instant::now() + IN_FLIGHT_WAIT_TIMEOUT;

    loop {
        match &*state {
            InFlightState::Pending => {
                cancel.check()?;
                if Instant::now() >= deadline {
                    // leader 卡在生成器里（Shell COM / libmpv 阻塞）时不让等待者无限期挂起。
                    return Err(Error::Other("等待缩略图生成超时。".to_string()));
                }
                let (next, _) = entry
                    .changed
                    .wait_timeout(state, WAIT_POLL_INTERVAL)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state = next;
            }
            InFlightState::Done(path) => return Ok(path.clone()),
            InFlightState::Cancelled => return Err(Error::Cancelled),
        }
    }
}

fn build_key(library: &Library, record: &MediaRecord) -> String {
    format!("{}|{}", library.root_path().to_lowercase(), record.id)
}

fn get_file_length(path: &Path) -> i64 {
    fs::metadata(path)
        .ok()
        .filter(|metadata| metadata.is_file())
        .map(|metadata| metadata.len() as i64)
        .unwrap_or(0)
}

fn try_delete(path: &Path) {
    if path.is_file() {
        // 临时文件会在下一次运行时被删除。
        let _ = fs::remove_file(path);
    }
}

/// 生成 32 位小写十六进制唯一标识（对应旧版 `Guid.NewGuid().ToString("N")`）。
fn new_file_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let sequence = u128::from(TEMP_FILE_COUNTER.fetch_add(1, AtomicOrdering::Relaxed));
    let pid = u128::from(std::process::id());
    let mixed = nanos
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(sequence.wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add(pid << 64);

    format!("{mixed:032x}")
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant, SystemTime};

    use tempfile::{TempDir, tempdir};

    use super::*;
    use crate::models::{MediaKind, MediaLocationKind, MediaRecord};
    use crate::services::null::NullThumbnailGenerator;
    use crate::traits::{ThumbnailGenerator, ThumbnailProvider, ThumbnailRequest};

    const FAKE_JPEG: &[u8] = &[
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00,
        0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xD9,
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
                FakeBehavior::ErrorAfterWrite => {
                    Err(Error::Other(format!("{} 写完后失败", self.name)))
                }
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

    // ---- ThumbnailCache 测试（移植自 ThumbnailCacheTests.cs 并补充） ----

    #[test]
    fn cache_trim_deletes_the_least_recently_used_thumbnails_first() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();

        let oldest = create_entry(workspace.path(), "1.jpg", 100, 3.0);
        let middle = create_entry(workspace.path(), "2.jpg", 100, 2.0);
        let newest = create_entry(workspace.path(), "3.jpg", 100, 1.0);

        let deleted = cache
            .trim(workspace.path(), 150, &CancelToken::new())
            .unwrap();

        assert_eq!(2, deleted);
        assert!(!oldest.exists());
        assert!(!middle.exists());
        assert!(newest.exists());
    }

    #[test]
    fn cache_trim_keeps_the_cache_when_it_fits_the_limit() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();

        create_entry(workspace.path(), "1.jpg", 100, 2.0);
        create_entry(workspace.path(), "2.jpg", 100, 1.0);

        let deleted = cache
            .trim(workspace.path(), 200, &CancelToken::new())
            .unwrap();

        assert_eq!(0, deleted);
        assert_eq!(2, count_jpg_entries(workspace.path()));
    }

    #[test]
    fn cache_trim_leaves_room_below_the_limit_for_new_thumbnails() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();

        create_entry(workspace.path(), "1.jpg", 100, 4.0);
        create_entry(workspace.path(), "2.jpg", 100, 3.0);
        create_entry(workspace.path(), "3.jpg", 100, 2.0);
        create_entry(workspace.path(), "4.jpg", 100, 1.0);

        // 尽管缓存的容量本来就刚好符合上限，仍会删掉一个条目。
        let deleted = cache
            .trim(workspace.path(), 350, &CancelToken::new())
            .unwrap();

        assert_eq!(1, deleted);
        assert_eq!(300, cache.get_size(workspace.path()));
        assert!(cache.get_size(workspace.path()) <= 350_i64 * 9 / 10);
    }

    #[test]
    fn cache_touched_thumbnail_is_kept_longer_than_an_unused_one() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();

        let used = create_entry(workspace.path(), "1.jpg", 100, 3.0);
        let unused = create_entry(workspace.path(), "2.jpg", 100, 2.0);

        cache.touch(&used);

        let deleted = cache
            .trim(workspace.path(), 150, &CancelToken::new())
            .unwrap();

        assert_eq!(1, deleted);
        assert!(used.exists());
        assert!(!unused.exists());
    }

    #[test]
    fn cache_touch_refreshes_the_access_time() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();
        let thumbnail = create_entry(workspace.path(), "1.jpg", 100, 5.0);

        cache.touch(&thumbnail);

        assert!(current_access_is_recent(
            &thumbnail,
            Duration::from_secs(60)
        ));
    }

    #[test]
    fn cache_touch_is_throttled_to_once_per_minute() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();
        let thumbnail = create_entry(workspace.path(), "1.jpg", 100, 5.0);

        cache.touch(&thumbnail);
        assert!(current_access_is_recent(&thumbnail, Duration::from_secs(5)));

        // 距上次写入 30 秒（未超过 1 分钟）：再次 touch 不应写盘。
        let thirty_seconds_ago = now_minus(Duration::from_secs(30));
        set_accessed(&thumbnail, thirty_seconds_ago);
        cache.touch(&thumbnail);

        let accessed = fs::metadata(&thumbnail).unwrap().accessed().unwrap();
        let elapsed = SystemTime::now().duration_since(accessed).unwrap();
        assert!(
            elapsed >= Duration::from_secs(20),
            "1 分钟内不应重写访问时间，实际距今 {elapsed:?}"
        );

        // 距上次写入 2 分钟：超过 1 分钟，应当刷新。
        set_accessed(&thumbnail, now_minus(Duration::from_secs(120)));
        cache.touch(&thumbnail);
        assert!(current_access_is_recent(&thumbnail, Duration::from_secs(5)));
    }

    #[test]
    fn cache_touch_preserves_the_modified_time() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();
        let thumbnail = create_entry(workspace.path(), "1.jpg", 100, 5.0);
        let old_modified = now_minus(Duration::from_secs(6 * 3600));
        set_modified(&thumbnail, old_modified);

        cache.touch(&thumbnail);

        let modified = fs::metadata(&thumbnail).unwrap().modified().unwrap();
        let difference = modified
            .duration_since(old_modified)
            .or_else(|_| old_modified.duration_since(modified))
            .unwrap();
        assert!(difference < Duration::from_secs(2));
        assert!(current_access_is_recent(&thumbnail, Duration::from_secs(5)));
    }

    #[test]
    fn cache_ignores_files_that_are_not_thumbnails() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();

        let thumbnail = create_entry(workspace.path(), "1.jpg", 100, 2.0);
        let leftover = create_entry(workspace.path(), "1.abcd.tmp", 1024, 3.0);

        let deleted = cache
            .trim(workspace.path(), 50, &CancelToken::new())
            .unwrap();

        assert_eq!(1, deleted);
        assert!(!thumbnail.exists());
        assert!(leftover.exists());
    }

    #[test]
    fn cache_counts_upper_case_jpg_extensions() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();

        let upper = create_entry(workspace.path(), "1.JPG", 100, 2.0);
        let other = create_entry(workspace.path(), "2.png", 100, 3.0);

        assert_eq!(100, cache.get_size(workspace.path()));

        let deleted = cache
            .trim(workspace.path(), 50, &CancelToken::new())
            .unwrap();

        assert_eq!(1, deleted);
        assert!(!upper.exists());
        assert!(other.exists());
    }

    #[test]
    fn cache_missing_directory_is_treated_as_empty() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();
        let missing = workspace.path().join("thumbnails").join("missing");
        let cancel = CancelToken::new();

        assert_eq!(0, cache.get_size(&missing));
        assert_eq!(0, cache.trim(&missing, 100, &cancel).unwrap());
        assert_eq!(0, cache.enforce_limit(&missing, 100, &cancel).unwrap());
    }

    #[test]
    fn cache_tracked_writes_are_counted_without_listing_again() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();

        // 先记下空缓存的尺寸，因此下面的检查依赖这个被记录的尺寸。
        assert_eq!(0, cache.get_size(workspace.path()));

        let thumbnail = create_entry(workspace.path(), "1.jpg", 100, 1.0);
        cache.track(workspace.path(), 100);

        assert_eq!(
            1,
            cache
                .enforce_limit(workspace.path(), 50, &CancelToken::new())
                .unwrap()
        );
        assert!(!thumbnail.exists());
    }

    #[test]
    fn cache_track_only_applies_to_known_directories_and_clamps_at_zero() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();

        // 尚未记录过大小的目录：Track 不生效，EnforceLimit 仍会列出目录检查。
        cache.track(workspace.path(), 100);
        create_entry(workspace.path(), "1.jpg", 100, 1.0);
        assert_eq!(
            1,
            cache
                .enforce_limit(workspace.path(), 50, &CancelToken::new())
                .unwrap()
        );

        assert_eq!(0, cache.get_size(workspace.path()));
        cache.track(workspace.path(), -500);
        assert_eq!(0, cache.get_size(workspace.path()));
    }

    #[test]
    fn cache_no_limit_means_nothing_is_deleted() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();
        let cancel = CancelToken::new();

        create_entry(workspace.path(), "1.jpg", 100, 2.0);

        assert_eq!(
            0,
            cache.enforce_limit(workspace.path(), 0, &cancel).unwrap()
        );
        assert_eq!(
            0,
            cache.enforce_limit(workspace.path(), -10, &cancel).unwrap()
        );
        assert_eq!(0, cache.trim(workspace.path(), 0, &cancel).unwrap());
        assert_eq!(1, count_jpg_entries(workspace.path()));
    }

    #[test]
    fn cache_ties_break_by_path_ordinal() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();

        let first = create_entry(workspace.path(), "1.jpg", 100, 2.0);
        let second = create_entry(workspace.path(), "2.jpg", 100, 2.0);
        let same_time = now_minus(Duration::from_secs(7200));
        set_accessed(&first, same_time);
        set_accessed(&second, same_time);

        let deleted = cache
            .trim(workspace.path(), 150, &CancelToken::new())
            .unwrap();

        assert_eq!(1, deleted);
        assert!(!first.exists());
        assert!(second.exists());
    }

    #[test]
    fn cache_trim_cancellation_propagates() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();
        create_entry(workspace.path(), "1.jpg", 100, 2.0);

        let cancel = CancelToken::new();
        cancel.cancel();

        assert!(matches!(
            cache.trim(workspace.path(), 50, &cancel),
            Err(Error::Cancelled)
        ));
        assert!(matches!(
            cache.enforce_limit(workspace.path(), 50, &cancel),
            Err(Error::Cancelled)
        ));
        assert!(workspace.path().join("1.jpg").exists());
    }

    #[test]
    fn cache_trim_keeps_recently_returned_thumbnails() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();

        let oldest = create_entry(workspace.path(), "1.jpg", 100, 3.0);
        let middle = create_entry(workspace.path(), "2.jpg", 100, 2.0);
        let newest = create_entry(workspace.path(), "3.jpg", 100, 1.0);
        // 最旧的一张刚交给调用方：即使它排在删除顺序的最前面也必须保留。
        cache.pin(&oldest);

        let deleted = cache
            .trim(workspace.path(), 250, &CancelToken::new())
            .unwrap();

        assert_eq!(1, deleted);
        assert!(oldest.exists());
        assert!(!middle.exists());
        assert!(newest.exists());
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

    // Windows 上被其它进程独占打开的文件无法删除，用来模拟占用导致的删除失败。
    #[cfg(windows)]
    #[test]
    fn cache_trim_keeps_files_that_cannot_be_deleted() {
        let workspace = tempdir().unwrap();
        let cache = ThumbnailCache::new();

        let locked = create_entry(workspace.path(), "1.jpg", 100, 4.0);
        let second = create_entry(workspace.path(), "2.jpg", 100, 3.0);
        let third = create_entry(workspace.path(), "3.jpg", 100, 2.0);
        let newest = create_entry(workspace.path(), "4.jpg", 100, 1.0);
        let handle = hold_file_open(&locked);

        let deleted = cache
            .trim(workspace.path(), 250, &CancelToken::new())
            .unwrap();

        assert_eq!(2, deleted);
        assert!(locked.exists(), "删除失败的缩略图应保留");
        assert!(!second.exists());
        assert!(!third.exists());
        assert!(newest.exists());
        assert_eq!(200, cache.get_size(workspace.path()));

        drop(handle);
    }

    #[test]
    fn cache_only_counts_top_level_jpg_files_in_the_thumbnails_directory() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let thumbnails = library.thumbnail_directory();
        let cache = ThumbnailCache::new();

        let outside_media = workspace
            .path()
            .join("library")
            .join("photos")
            .join("a.jpg");
        fs::create_dir_all(outside_media.parent().unwrap()).unwrap();
        fs::write(&outside_media, vec![0u8; 4096]).unwrap();

        fs::create_dir_all(library.data_directory()).unwrap();
        let data_dir_other = library.data_directory().join("other.jpg");
        fs::write(&data_dir_other, vec![0u8; 4096]).unwrap();

        let nested = thumbnails.join("nested").join("2.jpg");
        fs::create_dir_all(nested.parent().unwrap()).unwrap();
        fs::write(&nested, vec![0u8; 4096]).unwrap();

        let thumbnail = create_entry(&thumbnails, "1.jpg", 100, 2.0);
        assert_eq!(100, cache.get_size(&thumbnails));

        let deleted = cache.trim(&thumbnails, 50, &CancelToken::new()).unwrap();

        assert_eq!(1, deleted);
        assert!(!thumbnail.exists());
        assert!(outside_media.exists());
        assert!(data_dir_other.exists());
        assert!(nested.exists());
    }

    // ---- ThumbnailService 测试（移植自 ThumbnailServiceTests.cs 并补充） ----

    #[test]
    fn fresh_cache_entry_is_returned_without_calling_a_generator() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(11, "a.jpg", MediaKind::Image);
        let media_path = create_media_file(&library, &record);
        set_modified(&media_path, now_minus(Duration::from_secs(5 * 60)));

        let thumbnail = thumbnail_path(&library, &record);
        fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
        fs::write(&thumbnail, FAKE_JPEG).unwrap();

        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert_eq!(Some(thumbnail), result);
        assert_eq!(0, generator.calls());
    }

    #[test]
    fn stale_cache_entry_is_regenerated_after_the_media_file_changed() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(12, "a.jpg", MediaKind::Image);
        let media_path = create_media_file(&library, &record);

        let thumbnail = thumbnail_path(&library, &record);
        fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
        fs::write(&thumbnail, FAKE_JPEG).unwrap();

        set_modified(&thumbnail, now_minus(Duration::from_secs(10 * 60)));

        // 缩略图生成之后，媒体文件又被修改过。
        set_modified(&media_path, now_minus(Duration::from_secs(60)));

        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert_eq!(1, generator.calls());
        assert_eq!(Some(thumbnail.clone()), result);
        assert!(thumbnail.exists());
    }

    #[test]
    fn generated_thumbnail_contains_the_generators_jpeg_bytes() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(13, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let payload = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x11, 0x22, 0xFF, 0xD9];
        let generator = Arc::new(FakeGenerator::new("shell").with_payload(payload.clone()));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        let thumbnail = thumbnail_path(&library, &record);
        assert_eq!(Some(thumbnail.clone()), result);

        let bytes = fs::read(&thumbnail).unwrap();
        assert!(bytes.len() > 4);
        assert_eq!(0xFF, bytes[0]);
        assert_eq!(0xD8, bytes[1]);
        assert_eq!(payload, bytes);
    }

    #[test]
    fn cache_limit_deletes_the_least_recently_used_thumbnails() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let thumbnails = library.thumbnail_directory();
        fs::create_dir_all(&thumbnails).unwrap();

        for (name, hours_ago) in [("1.jpg", 3.0), ("2.jpg", 2.0), ("3.jpg", 1.0)] {
            create_entry(&thumbnails, name, 100, hours_ago);
        }

        let record = create_record(4, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let generator = Arc::new(FakeGenerator::new("shell").with_payload_size(100));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 250);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        // 400 字节的缓存超出了 250 字节的上限：最旧的两个条目被删除，而刚刚生成的
        // 缩略图和最近使用过的那个则保留。
        assert!(result.is_some());
        assert!(result.unwrap().exists());
        assert!(!thumbnails.join("1.jpg").exists());
        assert!(!thumbnails.join("2.jpg").exists());
        assert!(thumbnails.join("3.jpg").exists());
    }

    #[test]
    fn existing_cache_is_trimmed_when_the_library_is_opened() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let thumbnails = library.thumbnail_directory();
        fs::create_dir_all(&thumbnails).unwrap();

        for (name, hours_ago) in [("1.jpg", 3.0), ("2.jpg", 2.0)] {
            create_entry(&thumbnails, name, 100, hours_ago);
        }

        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 150);

        service
            .ensure_cache_within_limit(&library, &CancelToken::new())
            .unwrap();

        assert!(!thumbnails.join("1.jpg").exists());
        assert!(thumbnails.join("2.jpg").exists());
        assert_eq!(0, generator.calls());
    }

    #[test]
    fn cache_limit_of_zero_keeps_every_thumbnail() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let thumbnails = library.thumbnail_directory();
        fs::create_dir_all(&thumbnails).unwrap();

        let cached = create_entry(&thumbnails, "1.jpg", 100, 2.0);

        let record = create_record(2, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let generator = Arc::new(FakeGenerator::new("shell").with_payload_size(100));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert!(result.is_some());
        assert!(result.unwrap().exists());
        assert!(cached.exists());
    }

    #[test]
    fn failing_generator_returns_none_and_leaves_no_temporary_files() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(14, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let shell = Arc::new(FakeGenerator::failing("shell"));
        let fallback = Arc::new(FakeGenerator::failing("fallback"));
        let service = service_with(
            vec![Arc::clone(&shell), Arc::clone(&fallback)],
            &playback(),
            0,
        );

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert_eq!(None, result);

        // 先询问 Shell，之后才运行备用生成器。
        assert_eq!(1, shell.calls());
        assert_eq!(1, fallback.calls());
        assert_eq!(0, count_entries(&library.thumbnail_directory()));
    }

    #[test]
    fn missing_media_file_returns_none() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(15, "missing.jpg", MediaKind::Image);

        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert_eq!(None, result);
        assert_eq!(0, generator.calls());
    }

    #[test]
    fn concurrent_requests_for_the_same_record_generate_only_one_thumbnail() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(16, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let generator =
            Arc::new(FakeGenerator::new("shell").with_delay(Duration::from_millis(300)));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);
        let cancel = CancelToken::new();

        let results: Vec<_> = thread::scope(|scope| {
            let handles: Vec<_> = (0..3)
                .map(|_| scope.spawn(|| service.get_thumbnail(&library, &record, &cancel)))
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect()
        });

        assert_eq!(1, generator.calls());
        let expected = Some(thumbnail_path(&library, &record));
        for result in results {
            assert_eq!(expected, result.unwrap());
        }
        assert_no_temporary_files(&library.thumbnail_directory());
    }

    #[test]
    fn waiting_request_retries_when_the_shared_leader_is_cancelled() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(25, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let release_rx = Mutex::new(release_rx);
        let started_tx = Mutex::new(Some(started_tx));
        let probe_calls = Arc::new(AtomicUsize::new(0));
        let probe_calls_for_probe = Arc::clone(&probe_calls);
        let probe: Probe = Arc::new(move |_request: &ThumbnailRequest| {
            if probe_calls_for_probe.fetch_add(1, Ordering::SeqCst) == 0 {
                started_tx.lock().unwrap().take().unwrap().send(()).unwrap();
                release_rx.lock().unwrap().recv().unwrap();
            }
        });
        let generator = Arc::new(FakeGenerator::new("shell").with_probe(probe));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let leader_cancel = CancelToken::new();
        let waiter_cancel = CancelToken::new();

        thread::scope(|scope| {
            let leader = scope.spawn(|| service.get_thumbnail(&library, &record, &leader_cancel));
            started_rx.recv().unwrap();

            let waiter = scope.spawn(|| service.get_thumbnail(&library, &record, &waiter_cancel));
            // Let the waiter observe the in-flight leader and block on it.
            thread::sleep(Duration::from_millis(100));

            leader_cancel.cancel();
            release_tx.send(()).unwrap();

            assert!(matches!(leader.join().unwrap(), Err(Error::Cancelled)));
            let result = waiter.join().unwrap();
            assert_eq!(Some(thumbnail_path(&library, &record)), result.unwrap());
        });

        assert_eq!(2, generator.calls());
        assert!(thumbnail_path(&library, &record).is_file());
        assert_no_temporary_files(&library.thumbnail_directory());
    }

    #[test]
    fn generation_concurrency_is_bounded() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let first = create_record(21, "a.jpg", MediaKind::Image);
        let second = create_record(22, "b.jpg", MediaKind::Image);
        let third = create_record(25, "c.jpg", MediaKind::Image);
        create_media_file(&library, &first);
        create_media_file(&library, &second);
        create_media_file(&library, &third);

        let generator =
            Arc::new(FakeGenerator::new("shell").with_delay(Duration::from_millis(150)));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);
        let cancel = CancelToken::new();

        let results: Vec<_> = thread::scope(|scope| {
            let handles = [
                scope.spawn(|| service.get_thumbnail(&library, &first, &cancel)),
                scope.spawn(|| service.get_thumbnail(&library, &second, &cancel)),
                scope.spawn(|| service.get_thumbnail(&library, &third, &cancel)),
            ];
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect()
        });

        for result in results {
            assert!(result.unwrap().is_some());
        }
        assert_eq!(3, generator.calls());
        let max = generator.max_concurrency();
        assert!(
            (1..=GENERATION_CONCURRENCY).contains(&max),
            "unexpected generation concurrency: {max}"
        );
    }

    #[test]
    fn generation_of_the_playing_file_waits_until_playback_ends() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(23, "a.jpg", MediaKind::Image);
        let media_path = create_media_file(&library, &record);

        let coordinator = playback();
        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &coordinator, 0);
        let cancel = CancelToken::new();

        let media_path_text = media_path.to_string_lossy().into_owned();
        let lease = coordinator.begin_playback(&media_path_text).unwrap();

        thread::scope(|scope| {
            let pending = scope.spawn(|| service.get_thumbnail(&library, &record, &cancel));

            thread::sleep(Duration::from_millis(150));

            assert_eq!(0, generator.calls());
            assert!(!pending.is_finished());

            drop(lease);

            let result = pending.join().unwrap().unwrap();
            assert!(result.is_some());
            assert_eq!(1, generator.calls());
        });
    }

    #[test]
    fn generation_waits_again_if_playback_starts_while_waiting_for_gate() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(24, "a.jpg", MediaKind::Image);
        let media_path = create_media_file(&library, &record);

        let coordinator = playback();
        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = Arc::new(service_with(vec![Arc::clone(&generator)], &coordinator, 0));
        let cancel = CancelToken::new();

        // 先手动占住全部生成许可，模拟其它缩略图正在生成。
        let gate_guards: Vec<_> = (0..GENERATION_CONCURRENCY)
            .map(|_| service.generation_gate.acquire(&cancel).unwrap())
            .collect();
        let pending = {
            let service = Arc::clone(&service);
            let library = library.clone();
            let record = record.clone();
            let cancel = cancel.clone();
            thread::spawn(move || service.get_thumbnail(&library, &record, &cancel))
        };

        // 给等待方足够时间通过播放检查并阻塞在生成许可上。
        thread::sleep(Duration::from_millis(200));
        assert_eq!(0, generator.calls());

        // 在等待许可期间开始播放：取得许可后应先复查播放状态并重新等待。
        let media_path_text = media_path.to_string_lossy().into_owned();
        let lease = coordinator.begin_playback(&media_path_text).unwrap();
        drop(gate_guards);

        thread::sleep(Duration::from_millis(200));
        assert_eq!(0, generator.calls());
        assert!(!pending.is_finished());

        drop(lease);

        let result = pending.join().unwrap().unwrap();
        assert_eq!(Some(thumbnail_path(&library, &record)), result);
        assert_eq!(1, generator.calls());
    }

    #[test]
    fn a_freshly_returned_thumbnail_survives_an_immediate_trim() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(32, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        // 第一次生成并返回；第二次命中缓存。
        let first = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap()
            .unwrap();
        let second = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap()
            .unwrap();
        assert_eq!(first, second);

        // 命中后立即把缓存清理到极小的上限：刚返回的缩略图必须保留。
        let deleted = service
            .cache()
            .trim(&library.thumbnail_directory(), 1, &CancelToken::new())
            .unwrap();
        assert_eq!(0, deleted);
        assert!(second.is_file());
    }

    // 旧缩略图被独占打开时无法被替换：不能把已经过期的旧图交给调用方。
    #[cfg(windows)]
    #[test]
    fn a_stale_thumbnail_that_cannot_be_replaced_is_not_returned() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(31, "a.jpg", MediaKind::Image);
        let media_path = create_media_file(&library, &record);

        let stale = thumbnail_path(&library, &record);
        fs::create_dir_all(stale.parent().unwrap()).unwrap();
        fs::write(&stale, FAKE_JPEG).unwrap();
        // 媒体文件比缩略图新：缓存已过期，必须重新生成。
        set_modified(&stale, now_minus(Duration::from_secs(3600)));
        set_modified(&media_path, SystemTime::now());
        let handle = hold_file_open(&stale);

        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert_eq!(None, result);
        assert_eq!(1, generator.calls());
        assert_no_temporary_files(&library.thumbnail_directory());

        drop(handle);
    }

    #[test]
    fn cancelled_request_propagates_the_cancellation() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(18, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let generator = Arc::new(FakeGenerator::new("shell").with_delay(Duration::from_secs(30)));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);
        let cancel = CancelToken::new();

        thread::scope(|scope| {
            let pending = scope.spawn(|| service.get_thumbnail(&library, &record, &cancel));

            assert!(wait_until(Duration::from_secs(2), || generator.calls() == 1));
            cancel.cancel();

            let result = pending.join().unwrap();
            assert!(matches!(result, Err(Error::Cancelled)));
        });

        assert_eq!(0, count_entries(&library.thumbnail_directory()));
    }

    #[test]
    fn cancellation_before_request_returns_cancelled_without_generating() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(19, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);
        let cancel = CancelToken::new();
        cancel.cancel();

        let result = service.get_thumbnail(&library, &record, &cancel);

        assert!(matches!(result, Err(Error::Cancelled)));
        assert_eq!(0, generator.calls());
        assert!(!library.thumbnail_directory().exists());
    }

    #[test]
    fn cancellation_while_waiting_for_playback_returns_cancelled() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(20, "a.jpg", MediaKind::Image);
        let media_path = create_media_file(&library, &record);

        let coordinator = playback();
        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &coordinator, 0);
        let media_path_text = media_path.to_string_lossy().into_owned();
        let lease = coordinator.begin_playback(&media_path_text).unwrap();
        let cancel = CancelToken::new();

        thread::scope(|scope| {
            let pending = scope.spawn(|| service.get_thumbnail(&library, &record, &cancel));

            thread::sleep(Duration::from_millis(100));
            cancel.cancel();

            let result = pending.join().unwrap();
            assert!(matches!(result, Err(Error::Cancelled)));
        });

        assert_eq!(0, generator.calls());
        assert!(!library.thumbnail_directory().exists());
        drop(lease);
    }

    #[test]
    fn cancellation_after_generator_wrote_temp_file_cleans_it_up() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(25, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let generator =
            Arc::new(FakeGenerator::new("shell").with_behavior(FakeBehavior::CancelAfterWrite));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let result = service.get_thumbnail(&library, &record, &CancelToken::new());

        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(!thumbnail_path(&library, &record).exists());
        assert_eq!(0, count_entries(&library.thumbnail_directory()));
    }

    #[test]
    fn ordered_generators_are_tried_in_injected_order_and_first_success_wins() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let log = Arc::new(Mutex::new(Vec::new()));

        let first = Arc::new(FakeGenerator::new("shell").with_log(Arc::clone(&log)));
        let second = Arc::new(FakeGenerator::new("libmpv").with_log(Arc::clone(&log)));
        let service = service_with(
            vec![Arc::clone(&first), Arc::clone(&second)],
            &playback(),
            0,
        );

        let record = create_record(30, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert!(result.is_some());
        assert_eq!(1, first.calls());
        assert_eq!(0, second.calls());
        assert_eq!(vec!["shell".to_string()], *log.lock().unwrap());

        // Shell 失败时回退到下一个注入的生成器。
        let shell = Arc::new(FakeGenerator::failing("shell").with_log(Arc::clone(&log)));
        let fallback = Arc::new(FakeGenerator::new("libmpv").with_log(Arc::clone(&log)));
        let service = service_with(
            vec![Arc::clone(&shell), Arc::clone(&fallback)],
            &playback(),
            0,
        );
        let record = create_record(31, "b.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert!(result.is_some());
        assert_eq!(1, shell.calls());
        assert_eq!(1, fallback.calls());
        assert_eq!(
            vec![
                "shell".to_string(),
                "shell".to_string(),
                "libmpv".to_string()
            ],
            *log.lock().unwrap()
        );
    }

    #[test]
    fn kind_generators_match_legacy_pipeline_for_images_and_videos() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let log = Arc::new(Mutex::new(Vec::new()));

        let shell = Arc::new(FakeGenerator::failing("shell").with_log(Arc::clone(&log)));
        let video = Arc::new(FakeGenerator::new("libmpv").with_log(Arc::clone(&log)));
        let image = Arc::new(FakeGenerator::new("skia").with_log(Arc::clone(&log)));
        let coordinator = playback();
        let service = typed_service(&shell, &video, &image, &coordinator, 0);

        let image_record = create_record(32, "a.jpg", MediaKind::Image);
        create_media_file(&library, &image_record);

        let result = service
            .get_thumbnail(&library, &image_record, &CancelToken::new())
            .unwrap();

        assert!(result.is_some());
        assert_eq!(1, shell.calls());
        assert_eq!(0, video.calls());
        assert_eq!(1, image.calls());
        assert_eq!(
            vec!["shell".to_string(), "skia".to_string()],
            *log.lock().unwrap()
        );

        log.lock().unwrap().clear();

        let video_record = create_record(33, "b.mp4", MediaKind::Video);
        create_media_file(&library, &video_record);

        let result = service
            .get_thumbnail(&library, &video_record, &CancelToken::new())
            .unwrap();

        assert!(result.is_some());
        assert_eq!(2, shell.calls());
        assert_eq!(1, video.calls());
        assert_eq!(1, image.calls());
        assert_eq!(
            vec!["shell".to_string(), "libmpv".to_string()],
            *log.lock().unwrap()
        );

        // Shell 成功时不会运行任何备用生成器。
        log.lock().unwrap().clear();
        let shell = Arc::new(FakeGenerator::new("shell").with_log(Arc::clone(&log)));
        let video = Arc::new(FakeGenerator::new("libmpv"));
        let image = Arc::new(FakeGenerator::new("skia"));
        let service = typed_service(&shell, &video, &image, &coordinator, 0);
        let image_record = create_record(34, "c.jpg", MediaKind::Image);
        create_media_file(&library, &image_record);

        let result = service
            .get_thumbnail(&library, &image_record, &CancelToken::new())
            .unwrap();

        assert!(result.is_some());
        assert_eq!(1, shell.calls());
        assert_eq!(0, video.calls());
        assert_eq!(0, image.calls());
        assert_eq!(vec!["shell".to_string()], *log.lock().unwrap());
    }

    #[test]
    fn generator_error_is_treated_as_failure_without_falling_back() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(35, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let shell = Arc::new(FakeGenerator::new("shell").with_behavior(FakeBehavior::Error));
        let video = Arc::new(FakeGenerator::new("libmpv"));
        let image = Arc::new(FakeGenerator::new("skia"));
        let service = typed_service(&shell, &video, &image, &playback(), 0);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert_eq!(None, result);
        assert_eq!(1, shell.calls());
        assert_eq!(0, video.calls());
        assert_eq!(0, image.calls());
        assert_eq!(0, count_entries(&library.thumbnail_directory()));
    }

    #[test]
    fn temporary_file_replaces_existing_thumbnail_atomically() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(36, "a.jpg", MediaKind::Image);
        let media_path = create_media_file(&library, &record);

        let thumbnail = thumbnail_path(&library, &record);
        fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
        fs::write(&thumbnail, b"old thumbnail bytes").unwrap();
        set_modified(&thumbnail, now_minus(Duration::from_secs(10 * 60)));
        set_modified(&media_path, now_minus(Duration::from_secs(60)));

        // 生成器被调用时，最终文件仍应是旧的完整内容（服务只把临时路径交给生成器）。
        let final_for_probe = thumbnail.clone();
        let probe = Arc::new(move |_request: &ThumbnailRequest| {
            assert_eq!(
                b"old thumbnail bytes".as_slice(),
                fs::read(&final_for_probe).unwrap().as_slice(),
                "改名完成前最终缩略图不应被改写"
            );
        });
        let generator = Arc::new(FakeGenerator::new("shell").with_probe(probe));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert_eq!(Some(thumbnail.clone()), result);
        assert_eq!(FAKE_JPEG, fs::read(&thumbnail).unwrap().as_slice());
        assert_no_temporary_files(&library.thumbnail_directory());

        let request = generator.requests().remove(0);
        assert_eq!(media_path, request.source_path);
        assert!(
            request
                .destination_path
                .starts_with(library.thumbnail_directory())
        );

        let temp_name = request
            .destination_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let prefix = format!("{}.", record.id);
        assert!(temp_name.starts_with(&prefix), "临时文件名：{temp_name}");
        assert!(temp_name.ends_with(".tmp"), "临时文件名：{temp_name}");
        let token = &temp_name[prefix.len()..temp_name.len() - 4];
        assert_eq!(32, token.len(), "临时文件名：{temp_name}");
        assert!(
            token
                .chars()
                .all(|character| character.is_ascii_digit() || ('a'..='f').contains(&character)),
            "GUID N 格式应为 32 位小写十六进制：{temp_name}"
        );
    }

    #[test]
    fn generator_failure_after_write_cleans_up_temp_and_keeps_existing_thumbnail() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(37, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let thumbnail = thumbnail_path(&library, &record);
        fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
        fs::write(&thumbnail, b"existing").unwrap();
        set_modified(&thumbnail, now_minus(Duration::from_secs(10 * 60)));

        let generator =
            Arc::new(FakeGenerator::new("shell").with_behavior(FakeBehavior::ErrorAfterWrite));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert_eq!(None, result);
        assert_eq!(
            b"existing".as_slice(),
            fs::read(&thumbnail).unwrap().as_slice()
        );
        assert_no_temporary_files(&library.thumbnail_directory());
    }

    #[test]
    fn thumbnail_request_carries_kind_and_source() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(38, "clip.mp4", MediaKind::Video);
        let media_path = create_media_file(&library, &record);

        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert!(result.is_some());
        let requests = generator.requests();
        assert_eq!(1, requests.len());
        let request = &requests[0];
        assert_eq!(media_path, request.source_path);
        assert_eq!(MediaKind::Video, request.kind);

        let record = create_record(39, "other.mp4", MediaKind::Video);
        let other_media_path = create_media_file(&library, &record);
        service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        let requests = generator.requests();
        assert_eq!(2, requests.len());
        assert_eq!(other_media_path, requests[1].source_path);
        assert_eq!(MediaKind::Video, requests[1].kind);
    }

    #[test]
    fn cache_hit_updates_access_time_in_the_background() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(40, "a.jpg", MediaKind::Image);
        let media_path = create_media_file(&library, &record);
        set_modified(&media_path, now_minus(Duration::from_secs(5 * 60)));

        let thumbnail = thumbnail_path(&library, &record);
        fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
        fs::write(&thumbnail, FAKE_JPEG).unwrap();
        set_accessed(&thumbnail, now_minus(Duration::from_secs(5 * 3600)));

        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert_eq!(Some(thumbnail.clone()), result);
        assert_eq!(0, generator.calls());
        assert!(wait_until(Duration::from_secs(2), || {
            current_access_is_recent(&thumbnail, Duration::from_secs(60))
        }));
    }

    #[test]
    fn cache_hit_checks_the_cache_limit_in_the_background() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let thumbnails = library.thumbnail_directory();
        fs::create_dir_all(&thumbnails).unwrap();

        let oldest = create_entry(&thumbnails, "1.jpg", 100, 3.0);
        let middle = create_entry(&thumbnails, "2.jpg", 100, 2.0);

        let record = create_record(41, "a.jpg", MediaKind::Image);
        let media_path = create_media_file(&library, &record);
        set_modified(&media_path, now_minus(Duration::from_secs(5 * 60)));

        let thumbnail = thumbnail_path(&library, &record);
        fs::write(&thumbnail, vec![0u8; 100]).unwrap();
        set_accessed(&thumbnail, now_minus(Duration::from_secs(5 * 60)));

        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 150);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert_eq!(Some(thumbnail.clone()), result);
        assert_eq!(0, generator.calls());
        assert!(wait_until(Duration::from_secs(2), || {
            !oldest.exists() && !middle.exists()
        }));
        assert!(thumbnail.exists());
    }

    #[test]
    fn thumbnails_provider_returns_path_or_none() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(42, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

        let provided =
            ThumbnailProvider::thumbnail_path(&service, &library, &record, &CancelToken::new());
        assert_eq!(Some(thumbnail_path(&library, &record)), provided);

        let missing = create_record(43, "missing.jpg", MediaKind::Image);
        let provided =
            ThumbnailProvider::thumbnail_path(&service, &library, &missing, &CancelToken::new());
        assert_eq!(None, provided);
    }

    #[test]
    fn null_thumbnail_generator_pipeline_returns_none() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(44, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let service = ThumbnailService::new(vec![Arc::new(NullThumbnailGenerator)], playback(), 0);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert_eq!(None, result);
        assert_eq!(0, count_entries(&library.thumbnail_directory()));
    }

    #[test]
    fn custom_cover_is_preferred_and_never_removed_by_thumbnail_cache_limit() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(45, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let source = workspace.path().join("custom-cover-source.jpg");
        fs::write(&source, b"custom cover bytes").unwrap();
        let cover = covers::save_cover(&library, record.id, &source).unwrap();

        let thumbnails = library.thumbnail_directory();
        fs::create_dir_all(&thumbnails).unwrap();
        let cached = create_entry(&thumbnails, "1.jpg", 200, 5.0);
        set_accessed(&cached, now_minus(Duration::from_secs(5 * 60)));

        let generator = Arc::new(FakeGenerator::new("shell"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 50);

        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();
        assert_eq!(Some(cover.clone()), result);
        assert_eq!(0, generator.calls());
        assert_eq!(fs::read(&cover).unwrap(), b"custom cover bytes");

        service
            .ensure_cache_within_limit(&library, &CancelToken::new())
            .unwrap();
        assert!(!cached.exists(), "缩略图缓存仍按上限回收");
        assert!(cover.is_file(), "自定义封面不应被缓存回收删除");
    }

    #[test]
    fn custom_cover_is_returned_even_when_original_media_is_missing() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(46, "missing.mp4", MediaKind::Video);

        let source = workspace.path().join("cover.jpg");
        fs::write(&source, b"cover").unwrap();
        let cover = covers::save_cover(&library, record.id, &source).unwrap();

        let generator = Arc::new(FakeGenerator::new("libmpv"));
        let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);
        let result = service
            .get_thumbnail(&library, &record, &CancelToken::new())
            .unwrap();

        assert_eq!(Some(cover), result);
        assert_eq!(0, generator.calls());
    }

    #[test]
    fn provider_captures_cover_frame_at_requested_position() {
        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(47, "clip.mp4", MediaKind::Video);
        create_media_file(&library, &record);

        let video = Arc::new(FakeGenerator::new("libmpv"));
        let shell = Arc::new(FakeGenerator::new("shell"));
        let image = Arc::new(FakeGenerator::new("skia"));
        let service = typed_service(&shell, &video, &image, &playback(), 0);
        let destination = workspace.path().join("capture.jpg");

        let captured = service
            .capture_cover_frame(&library, &record, 2345, &destination, &CancelToken::new())
            .unwrap();

        assert!(captured);
        assert_eq!(video.capture_positions(), vec![2345]);
        assert_eq!(fs::read(&destination).unwrap(), FAKE_JPEG);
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

    #[test]
    fn leader_panic_does_not_leave_the_record_pending_forever() {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let workspace = tempdir().unwrap();
        let library = library_in(&workspace);
        let record = create_record(99, "a.jpg", MediaKind::Image);
        create_media_file(&library, &record);

        let panicking =
            Arc::new(FakeGenerator::new("panicking").with_behavior(FakeBehavior::PanicOnce));
        let working = Arc::new(FakeGenerator::new("working"));
        let service = Arc::new(service_with(
            vec![Arc::clone(&panicking), Arc::clone(&working)],
            &playback(),
            0,
        ));
        let cancel = CancelToken::new();

        // 第一次请求：leader 在生成器中 panic。
        let panicked = catch_unwind(AssertUnwindSafe(|| {
            service.get_thumbnail(&library, &record, &cancel)
        }));
        assert!(panicked.is_err(), "第一次请求应以 panic 结束");
        assert!(
            lock(&service.in_flight).is_empty(),
            "panic 后共享条目必须被移除"
        );

        // 第二次请求：条目没有被卡在 Pending，可以正常生成。
        let result = service.get_thumbnail(&library, &record, &cancel).unwrap();
        assert_eq!(Some(thumbnail_path(&library, &record)), result);
        assert_eq!(1, working.calls());
    }
}
