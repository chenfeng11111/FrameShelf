//! Runtime services injected into the UI state.
//!
//! `frameshelf-ui` only knows core traits; concrete platform/media
//! implementations are supplied by `frameshelf-app`.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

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
    fn load_thumbnail(&self, thumbnail_path: &Path) -> Option<RgbaBitmap>;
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
    fn load_image(&self, path: &Path, max_long_side: u32) -> Option<RgbaBitmap>;

    /// Decode an animated image (GIF, APNG, ...). Returning `None` falls back
    /// to the static image path; single-frame results should return `None`.
    fn load_animation(&self, _path: &Path, _max_long_side: u32) -> Option<AnimatedBitmap> {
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
/// 打开旧版数据时仅做最简单的尝试读取；读取失败则丢弃旧数据并按新版格式重建，
/// 此时 `notice` 携带提示文本（由 UI 弹窗告知用户）。
pub struct OpenLibraryOutcome {
    pub services: Arc<LibraryServices>,
    pub notice: Option<String>,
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
}

/// Pure-core factory without media/platform generators (used by tests and as
/// a safe fallback when media libraries are unavailable).
pub struct CoreLibraryFactory;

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
                let opened = frameshelf_core::services::library::open_or_recreate(root_path)
                    .map_err(|error| error.to_string())?;
                let notice = opened.read_failure.map(|reason| {
                    format!("读取旧版数据失败：{reason}\n已丢弃旧数据，并基于新版重新创建资源库。")
                });
                (opened.library, opened.store, notice)
            }
        };
        Ok(OpenLibraryOutcome {
            services: Arc::new(LibraryServices::minimal(library, store)),
            notice,
        })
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

/// Application self-update backend injected by the composition root.
pub trait UpdateBackend: Send + Sync {
    fn current_version(&self) -> String;
    fn check(&self) -> Result<UpdateCheck, String>;
    fn download_and_stage(
        &self,
        version: &str,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
        cancel: &AtomicBool,
    ) -> Result<(), String>;

    /// Detailed-progress variant. Backends that only implement
    /// [`UpdateBackend::download_and_stage`] fall back to byte progress.
    fn download_and_stage_detailed(
        &self,
        version: &str,
        progress: &(dyn Fn(UpdateProgress) + Send + Sync),
        cancel: &AtomicBool,
    ) -> Result<(), String> {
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

    fn launch_apply(&self, version: &str) -> Result<(), String>;
}

/// Application-level services that outlive a single library.
#[derive(Clone)]
pub struct AppServices {
    pub settings_store: Option<Arc<AppSettingsService>>,
    pub name_comparer: Arc<dyn NameComparer>,
    pub factory: Option<Arc<dyn LibraryFactory>>,
    pub playback_backend: Option<Arc<dyn PlaybackBackend>>,
    pub window_activator: Option<Arc<dyn WindowActivator>>,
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
            update_backend: None,
        }
    }
}

impl AppServices {
    pub fn now_utc() -> String {
        format_utc_now()
    }
}
