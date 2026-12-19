//! Runtime services injected into the UI state.
//!
//! `frameshelf-ui` only knows core traits; concrete platform/media
//! implementations are supplied by `frameshelf-app`.

use std::path::Path;
use std::sync::Arc;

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

/// Decodes an original image file to RGBA (downscaled, EXIF-oriented).
pub trait ImageBitmapLoader: Send + Sync {
    fn load_image(&self, path: &Path, max_long_side: u32) -> Option<RgbaBitmap>;
}

/// Per-library shared services and the current library handle.
pub struct LibraryServices {
    pub library: Library,
    pub backend: Arc<dyn LibraryBackend>,
    pub thumbnails: Option<Arc<dyn ThumbnailProvider>>,
    pub metadata_reader: Option<Arc<dyn MetadataReader>>,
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
/// The concrete implementation lives in `frameshelf-app` (real platform and
/// media backends); `CoreLibraryFactory` is the pure-core fallback used by
/// headless tests.
pub trait LibraryFactory: Send + Sync {
    fn open_or_create(
        &self,
        root_path: &str,
        name: Option<&str>,
        settings: &frameshelf_core::models::AppSettings,
    ) -> Result<Arc<LibraryServices>, String>;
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
    ) -> Result<Arc<LibraryServices>, String> {
        let library = match name {
            Some(name) => frameshelf_core::services::library::create(root_path, name),
            None => frameshelf_core::services::library::open(root_path),
        }
        .map_err(|error| error.to_string())?;
        let store = frameshelf_core::services::library::open_store(&library)
            .map_err(|error| error.to_string())?;
        Ok(Arc::new(LibraryServices::minimal(library, store)))
    }
}

/// Application-level services that outlive a single library.
#[derive(Clone)]
pub struct AppServices {
    pub settings_store: Option<Arc<AppSettingsService>>,
    pub name_comparer: Arc<dyn NameComparer>,
    pub factory: Option<Arc<dyn LibraryFactory>>,
}

impl Default for AppServices {
    fn default() -> Self {
        Self {
            settings_store: None,
            name_comparer: Arc::new(PortableNaturalComparer),
            factory: Some(Arc::new(CoreLibraryFactory)),
        }
    }
}

impl AppServices {
    pub fn now_utc() -> String {
        format_utc_now()
    }
}
