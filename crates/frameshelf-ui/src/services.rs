//! Runtime services injected into the UI state.
//!
//! `frameshelf-ui` only knows core traits; concrete platform/media
//! implementations are supplied by `frameshelf-app`.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::Library;
use frameshelf_core::rules::natural_sort::{NameComparer, PortableNaturalComparer};
use frameshelf_core::services::library::format_utc_now;
use frameshelf_core::services::playback::MediaPlaybackCoordinator;
use frameshelf_core::services::settings::AppSettingsService;
use frameshelf_core::traits::{
    LibraryBackend, MetadataReader, RecycleBin, ThumbnailFingerprinter, ThumbnailProvider,
};

use crate::thumbs::RgbaBitmap;

/// Decodes a cached JPEG thumbnail to RGBA for display.
pub trait ThumbnailBitmapLoader: Send + Sync {
    fn load_thumbnail(&self, thumbnail_path: &Path, cancel: &CancelToken) -> Option<RgbaBitmap>;
}

/// A decoded animation delivered to the UI layer.
pub struct AnimatedBitmap {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<RgbaBitmap>,
    pub durations_ms: Vec<u32>,
    pub play_count: Option<u32>,
    pub cycle_ms: u64,
}

/// Decodes an original image file to RGBA (downscaled, EXIF-oriented).
pub trait ImageBitmapLoader: Send + Sync {
    fn load_image(
        &self,
        path: &Path,
        max_long_side: u32,
        cancel: &CancelToken,
    ) -> Option<RgbaBitmap>;

    /// Decode an animated image (GIF, APNG, ...). Returning `None` falls back
    /// to the static image path; single-frame results should return `None`.
    fn load_animation(
        &self,
        _path: &Path,
        _max_long_side: u32,
        _cancel: &CancelToken,
    ) -> Option<AnimatedBitmap> {
        None
    }
}

/// Snapshot of libmpv observed properties consumed by the UI poll loop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerSnapshot {
    pub time_pos: Option<f64>,
    pub duration: Option<f64>,
    pub paused: Option<bool>,
    pub eof_reached: Option<bool>,
    pub core_idle: Option<bool>,
    pub paused_for_cache: Option<bool>,
    pub loaded: bool,
    pub error: Option<String>,
}

/// Asynchronous player events drained by the UI poll loop.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerEvent {
    FileLoaded,
    EndFile {
        reason: i32,
        eof: bool,
        error: Option<String>,
    },
    Shutdown,
}

/// A single player instance (main preview or duplicate window preview).
pub trait PlaybackController: Send + Sync {
    fn load(&self, path: &Path) -> Result<(), String>;
    fn stop(&self) -> Result<(), String>;
    fn set_paused(&self, paused: bool) -> Result<(), String>;
    fn seek_exact(&self, seconds: f64) -> Result<(), String>;
    fn set_speed(&self, speed: f64) -> Result<(), String>;
    fn set_volume(&self, volume: i32) -> Result<(), String>;
    fn set_mute(&self, muted: bool) -> Result<(), String>;
    /// Capture the currently displayed video frame to `destination` (JPEG).
    /// Default implementations report unsupported so test fakes keep compiling.
    fn capture_frame(&self, _destination: &Path) -> Result<(), String> {
        Err("当前播放器不支持截取当前画面".to_string())
    }
    fn snapshot(&self) -> PlayerSnapshot;
    fn take_events(&self) -> Vec<PlayerEvent>;
    fn destroy(&self);
    /// Destroy the player without blocking the caller: `after` runs once the
    /// (potentially blocking) teardown has finished, on a background thread.
    ///
    /// Callers that own window handles must keep them alive until `after` runs
    /// and release them there. Implementations that cannot defer teardown fall
    /// back to [`Self::destroy`] followed by `after`.
    fn destroy_in_background(&self, after: Box<dyn FnOnce() + Send + 'static>) {
        self.destroy();
        after();
    }
}

/// Creates players bound to a Rune `NativeView` slot (implemented on Windows
/// by `frameshelf-app` using `frameshelf-media` + `frameshelf-platform-win`).
pub trait PlaybackBackend: Send + Sync {
    fn create_player(
        &self,
        native_view: &rune::NativeView,
    ) -> Result<Arc<dyn PlaybackController>, String>;
}

/// Brings the main application window to the foreground after drag/drop.
pub trait WindowActivator: Send + Sync {
    fn bring_to_front(&self);
}

/// Platform shell actions (open with default app / reveal in Explorer).
///
/// `frameshelf-ui` cannot depend on `frameshelf-platform-win` directly, so the
/// concrete `ShellExecuteW` implementation is injected by `frameshelf-app`.
pub trait ShellActions: Send + Sync {
    fn open_path(&self, path: &Path) -> Result<(), String>;
    fn reveal_path(&self, path: &Path) -> Result<(), String>;
}

/// Per-library shared services and the current library handle.
pub struct LibraryServices {
    pub library: Library,
    pub backend: Arc<dyn LibraryBackend>,
    pub thumbnails: Option<Arc<dyn ThumbnailProvider>>,
    pub metadata_reader: Option<Arc<dyn MetadataReader>>,
    /// 创建元数据读取器失败时的原因（用于详情面板给出明确提示）。
    pub metadata_reader_error: Option<String>,
    pub fingerprinter: Option<Arc<dyn ThumbnailFingerprinter>>,
    pub recycle_bin: Option<Arc<dyn RecycleBin>>,
    pub thumbnail_loader: Option<Arc<dyn ThumbnailBitmapLoader>>,
    pub image_loader: Option<Arc<dyn ImageBitmapLoader>>,
    pub playback: Arc<MediaPlaybackCoordinator>,
    pub name_comparer: Arc<dyn NameComparer>,
}

impl LibraryServices {
    pub fn minimal(library: Library, backend: Arc<dyn LibraryBackend>) -> Self {
        Self {
            library,
            backend,
            thumbnails: None,
            metadata_reader: None,
            metadata_reader_error: None,
            fingerprinter: None,
            recycle_bin: None,
            thumbnail_loader: None,
            image_loader: None,
            playback: Arc::new(MediaPlaybackCoordinator::new()),
            name_comparer: Arc::new(PortableNaturalComparer),
        }
    }
}

/// Opens or creates a library and wires up all services for it.
///
/// 打开时只有**确认损坏**（清单无法解析、数据库不是 SQLite 或已损坏）才会返回
/// [`OpenLibraryOutcome::Corrupt`]；此时磁盘上的数据没有被改动，UI 必须先提示用户并在其
/// 显式确认后调用 [`LibraryFactory::recreate_corrupt`]（旧数据改名为带时间戳的备份后重建）。
pub enum OpenLibraryOutcome {
    /// 资源库已打开，可以加载快照。
    Ready {
        services: Arc<LibraryServices>,
        notice: Option<String>,
    },
    /// 数据确认损坏，等待用户确认。
    Corrupt { root_path: String, reason: String },
}

/// The concrete implementation lives in `frameshelf-app` (real platform and
/// media backends); `CoreLibraryFactory` is the pure-core fallback used by
/// headless tests.
pub trait LibraryFactory: Send + Sync {
    fn open_or_create(
        &self,
        root_path: &str,
        name: Option<&str>,
        settings: &frameshelf_core::models::AppSettings,
    ) -> Result<OpenLibraryOutcome, String>;

    /// 用户确认后：把损坏的数据目录改名为带时间戳的备份并按当前格式重建。
    fn recreate_corrupt(
        &self,
        root_path: &str,
        settings: &frameshelf_core::models::AppSettings,
    ) -> Result<OpenLibraryOutcome, String>;
}

/// Pure-core factory without media/platform generators (used by tests and as
/// a safe fallback when media libraries are unavailable).
pub struct CoreLibraryFactory;

impl CoreLibraryFactory {
    fn ready(
        library: Library,
        store: Arc<dyn LibraryBackend>,
        notice: Option<String>,
    ) -> OpenLibraryOutcome {
        OpenLibraryOutcome::Ready {
            services: Arc::new(LibraryServices::minimal(library, store)),
            notice,
        }
    }
}

impl LibraryFactory for CoreLibraryFactory {
    fn open_or_create(
        &self,
        root_path: &str,
        name: Option<&str>,
        _settings: &frameshelf_core::models::AppSettings,
    ) -> Result<OpenLibraryOutcome, String> {
        let (library, store, notice) = match name {
            Some(name) => {
                let library = frameshelf_core::services::library::create(root_path, name)
                    .map_err(|error| error.to_string())?;
                let store = frameshelf_core::services::library::open_store(&library)
                    .map_err(|error| error.to_string())?;
                (library, store, None)
            }
            None => {
                return match frameshelf_core::services::library::open_checked(root_path)
                    .map_err(|error| error.to_string())?
                {
                    frameshelf_core::services::library::OpenOutcome::Opened(opened) => Ok(
                        Self::ready(opened.library, opened.store, opened.read_failure),
                    ),
                    frameshelf_core::services::library::OpenOutcome::Corrupt {
                        reason,
                        root_path,
                    } => Ok(OpenLibraryOutcome::Corrupt { root_path, reason }),
                };
            }
        };
        Ok(Self::ready(library, store, notice))
    }

    fn recreate_corrupt(
        &self,
        root_path: &str,
        _settings: &frameshelf_core::models::AppSettings,
    ) -> Result<OpenLibraryOutcome, String> {
        let opened = frameshelf_core::services::library::recreate_after_corruption(root_path)
            .map_err(|error| error.to_string())?;
        Ok(Self::ready(
            opened.library,
            opened.store,
            opened.read_failure,
        ))
    }
}

/// Result of checking for application updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheck {
    UpToDate {
        latest: String,
    },
    Available {
        version: String,
        notes: String,
        pub_date: String,
        size: u64,
    },
}

/// High-level stage reported while downloading and preparing an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdatePhase {
    #[default]
    Preparing,
    Downloading,
    Verifying,
    Staging,
}

/// Detailed progress update forwarded from the update backend.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UpdateProgress {
    pub phase: UpdatePhase,
    pub downloaded: u64,
    pub total: u64,
    pub incremental: bool,
    pub files_done: usize,
    pub files_total: usize,
    pub current_file: Option<String>,
    pub reused_files: usize,
    pub changed_files: usize,
}

/// Error returned by [`UpdateBackend`] operations.
///
/// Cancellation is a first-class variant instead of a string comparison, so wrapped
/// errors cannot accidentally be treated as a normal failure (or vice versa).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateBackendError {
    Cancelled,
    Failed(String),
}

impl UpdateBackendError {
    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled)
    }
}

impl std::fmt::Display for UpdateBackendError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => formatter.write_str("已取消"),
            Self::Failed(message) => formatter.write_str(message),
        }
    }
}

impl From<String> for UpdateBackendError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

/// Application self-update backend injected by the composition root.
pub trait UpdateBackend: Send + Sync {
    fn current_version(&self) -> String;
    fn check(&self) -> Result<UpdateCheck, UpdateBackendError>;
    fn download_and_stage(
        &self,
        version: &str,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
        cancel: &AtomicBool,
    ) -> Result<(), UpdateBackendError>;

    /// Detailed-progress variant. Backends that only implement
    /// [`UpdateBackend::download_and_stage`] fall back to byte progress.
    fn download_and_stage_detailed(
        &self,
        version: &str,
        progress: &(dyn Fn(UpdateProgress) + Send + Sync),
        cancel: &AtomicBool,
    ) -> Result<(), UpdateBackendError> {
        let forward = |downloaded: u64, total: u64| {
            progress(UpdateProgress {
                phase: UpdatePhase::Downloading,
                downloaded,
                total,
                ..UpdateProgress::default()
            });
        };
        self.download_and_stage(version, &forward, cancel)
    }

    fn launch_apply(&self, version: &str) -> Result<(), UpdateBackendError>;
}

/// Application-level services that outlive a single library.
#[derive(Clone)]
pub struct AppServices {
    pub settings_store: Option<Arc<AppSettingsService>>,
    pub name_comparer: Arc<dyn NameComparer>,
    pub factory: Option<Arc<dyn LibraryFactory>>,
    pub playback_backend: Option<Arc<dyn PlaybackBackend>>,
    pub window_activator: Option<Arc<dyn WindowActivator>>,
    pub shell_actions: Option<Arc<dyn ShellActions>>,
    pub update_backend: Option<Arc<dyn UpdateBackend>>,
}

impl Default for AppServices {
    fn default() -> Self {
        Self {
            settings_store: None,
            name_comparer: Arc::new(PortableNaturalComparer),
            factory: Some(Arc::new(CoreLibraryFactory)),
            playback_backend: None,
            window_activator: None,
            shell_actions: None,
            update_backend: None,
        }
    }
}

impl AppServices {
    pub fn now_utc() -> String {
        format_utc_now()
    }
}
