//! FrameShelf application entry point and composition root.
//!
//! Wires real platform/media services into the Rune UI (`frameshelf-ui`),
//! parses the `--library` CLI flag, restores settings and opens the requested
//! or most recent library asynchronously.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use frameshelf_core::models::AppSettings;
use frameshelf_core::rules::window_size;
use frameshelf_core::services::playback::MediaPlaybackCoordinator;
use frameshelf_core::services::settings::AppSettingsService;
use frameshelf_core::services::thumbnails::ThumbnailService;
use frameshelf_core::traits::ThumbnailProvider;
use frameshelf_media::image::decode_image_rgba;
use frameshelf_media::{
    FfmpegThumbnailGenerator, MediaInfoReader, SkiaImageThumbnailGenerator,
    SkiaThumbnailFingerprinter,
};
use frameshelf_platform_win::{ShellThumbnailGenerator, WindowsNameComparer, WindowsRecycleBin};
use frameshelf_ui::app_state::AppState;
use frameshelf_ui::services::{
    AppServices, ImageBitmapLoader, LibraryFactory, LibraryServices, ThumbnailBitmapLoader,
};
use frameshelf_ui::thumbs::RgbaBitmap;

struct AppThumbnailLoader;

impl ThumbnailBitmapLoader for AppThumbnailLoader {
    fn load_thumbnail(&self, thumbnail_path: &Path) -> Option<RgbaBitmap> {
        decode_image_rgba(thumbnail_path, 960).map(|image| RgbaBitmap {
            width: image.width,
            height: image.height,
            rgba: image.rgba,
        })
    }
}

struct AppImageLoader;

impl ImageBitmapLoader for AppImageLoader {
    fn load_image(&self, path: &Path, max_long_side: u32) -> Option<RgbaBitmap> {
        decode_image_rgba(path, max_long_side).map(|image| RgbaBitmap {
            width: image.width,
            height: image.height,
            rgba: image.rgba,
        })
    }
}

struct AppLibraryFactory;

impl LibraryFactory for AppLibraryFactory {
    fn open_or_create(
        &self,
        root_path: &str,
        name: Option<&str>,
        settings: &AppSettings,
    ) -> Result<Arc<LibraryServices>, String> {
        let library = match name {
            Some(name) => frameshelf_core::services::library::create(root_path, name),
            None => frameshelf_core::services::library::open(root_path),
        }
        .map_err(|error| error.to_string())?;
        let store = frameshelf_core::services::library::open_store(&library)
            .map_err(|error| error.to_string())?;
        let playback = Arc::new(MediaPlaybackCoordinator::new());
        let shell = Arc::new(ShellThumbnailGenerator::new());
        let video = Arc::new(FfmpegThumbnailGenerator::new());
        let image = Arc::new(SkiaImageThumbnailGenerator::new());
        let thumbnail_service = Arc::new(
            ThumbnailService::new_with_kind_generators(
                shell,
                video,
                image,
                playback.clone(),
                settings.thumbnail_cache_limit_bytes,
            )
            .with_ffmpeg_path(settings.ffmpeg_path.clone()),
        );
        let thumbnails: Arc<dyn ThumbnailProvider> = thumbnail_service.clone();
        let metadata_reader = MediaInfoReader::from_env()
            .ok()
            .map(|reader| Arc::new(reader) as Arc<dyn frameshelf_core::traits::MetadataReader>);
        let fingerprinter: Arc<dyn frameshelf_core::traits::ThumbnailFingerprinter> =
            Arc::new(SkiaThumbnailFingerprinter::new());
        let recycle_bin: Arc<dyn frameshelf_core::traits::RecycleBin> =
            Arc::new(WindowsRecycleBin::new());
        Ok(Arc::new(LibraryServices {
            library,
            backend: store,
            thumbnails: Some(thumbnails),
            metadata_reader,
            fingerprinter: Some(fingerprinter),
            recycle_bin: Some(recycle_bin),
            thumbnail_loader: Some(Arc::new(AppThumbnailLoader)),
            image_loader: Some(Arc::new(AppImageLoader)),
            playback,
            name_comparer: Arc::new(WindowsNameComparer),
        }))
    }
}

fn parse_library_arg(args: &[String]) -> Option<String> {
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg.eq_ignore_ascii_case("--library") {
            return args.get(index + 1).cloned();
        }
        if let Some((flag, value)) = arg.split_once('=')
            && flag.eq_ignore_ascii_case("--library")
        {
            return Some(value.to_string());
        }
        index += 1;
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let settings_service = AppSettingsService::default_path()
        .and_then(|path| AppSettingsService::new(path).ok())
        .map(Arc::new);
    let settings = settings_service
        .as_ref()
        .map(|service| service.load())
        .unwrap_or_default();

    let services = AppServices {
        settings_store: settings_service,
        name_comparer: Arc::new(WindowsNameComparer),
        factory: Some(Arc::new(AppLibraryFactory)),
    };
    let mut state = AppState::new(settings.clone(), services);

    // Startup library: --library takes precedence over the recent list.
    let startup_library = parse_library_arg(&args).or_else(|| {
        settings
            .recent_libraries
            .iter()
            .find(|item| Path::new(&item.path).is_dir())
            .map(|item| item.path.clone())
    });
    if let Some(path) = startup_library
        && Path::new(&path).is_dir()
    {
        state.open_library_async(path, None);
    }

    let min_size = (900.0, 480.0);
    let width = window_size::try_clamp(
        settings.window_width,
        settings.window_height,
        900.0,
        480.0,
        f64::INFINITY,
        f64::INFINITY,
    )
    .map(|(w, h)| (w as f32, h as f32))
    .unwrap_or((1320.0, 840.0));

    let spec = frameshelf_ui::app_spec("FrameShelf", width, AppState::default, Some(min_size));
    spec.with_state(state).run();
}

#[allow(dead_code)]
fn _unused_pathbuf() -> PathBuf {
    PathBuf::new()
}
