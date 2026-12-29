use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{Library, MediaKind, MediaRecord};
use crate::services::covers;
use crate::services::playback::MediaPlaybackCoordinator;
use crate::traits::{ThumbnailGenerator, ThumbnailProvider, ThumbnailRequest};

use super::cache::ThumbnailCache;
use super::gate::{Gate, lock};
use super::in_flight::{InFlight, InFlightState, LeaderGuard, wait_for_in_flight};
use super::lookup::{CacheStatus, check_cache, thumbnail_path};

/// 同时生成的缩略图数量上限。旧版是全局串行（1），一个卡住的文件会让网格里所有其它
/// 缩略图一起排队；放宽到 2 之后，卡住的文件最多占住一半的生成能力。
pub(super) const GENERATION_CONCURRENCY: usize = 2;

/// 缩略图改名覆盖旧文件时的尝试次数；目标被短暂占用（资源管理器、杀毒软件）时重试。
const RENAME_ATTEMPTS: usize = 3;

/// 两次改名尝试之间的等待。
const RENAME_RETRY_DELAY: Duration = Duration::from_millis(50);

/// 生成临时文件唯一标识的进程内计数器。
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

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

/// 生成并缓存资源库的缩略图。
///
/// 某条记录的缩略图保存为 `<library>/.frameshelf/thumbnails/<id>.jpg`，当媒体文件在缩略图
/// 生成之后被修改时会重新生成。生成器由构造时按顺序注入，第一个成功的生成器胜出。
pub struct ThumbnailService {
    pipeline: GeneratorPipeline,
    cache: Arc<ThumbnailCache>,
    playback: Arc<MediaPlaybackCoordinator>,
    cache_limit_bytes: i64,
    pub(super) generation_gate: Gate,
    pub(super) in_flight: Mutex<HashMap<String, Arc<InFlight>>>,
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
