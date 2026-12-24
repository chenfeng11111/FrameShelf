//! Headless UI test for the custom video cover button and storage flow.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::{Library, MediaKind, MediaLocationKind, MediaRecord};
use frameshelf_core::rules::natural_sort::PortableNaturalComparer;
use frameshelf_core::services::playback::MediaPlaybackCoordinator;
use frameshelf_core::traits::{LibraryBackend, ThumbnailProvider};
use frameshelf_ui::app_state::AppState;
use frameshelf_ui::services::{
    LibraryServices, PlaybackBackend, PlaybackController, PlayerEvent, PlayerSnapshot,
    ThumbnailBitmapLoader,
};
use frameshelf_ui::thumbs::RgbaBitmap;
use rune::{Env, Runtime};

const TS: &str = "2024-01-01T00:00:00.0000000+00:00";
const DT: f64 = 1.0 / 60.0;

struct FakeProvider;
impl ThumbnailProvider for FakeProvider {
    fn thumbnail_path(
        &self,
        _library: &Library,
        _record: &MediaRecord,
        _cancel: &CancelToken,
    ) -> Option<PathBuf> {
        None
    }
}

struct FakeLoader;
impl ThumbnailBitmapLoader for FakeLoader {
    fn load_thumbnail(&self, _thumbnail_path: &Path, _cancel: &CancelToken) -> Option<RgbaBitmap> {
        None
    }
}

struct FakePlayer {
    loaded: Mutex<Option<PathBuf>>,
    time_pos: Mutex<Option<f64>>,
    events: Mutex<VecDeque<PlayerEvent>>,
    captured: Mutex<Vec<PathBuf>>,
}

impl FakePlayer {
    fn new() -> Self {
        Self {
            loaded: Mutex::new(None),
            time_pos: Mutex::new(Some(0.0)),
            events: Mutex::new(VecDeque::new()),
            captured: Mutex::new(Vec::new()),
        }
    }

    fn set_time(&self, seconds: f64) {
        *self.time_pos.lock().unwrap() = Some(seconds);
    }

    fn captured_paths(&self) -> Vec<PathBuf> {
        self.captured.lock().unwrap().clone()
    }
}

impl PlaybackController for FakePlayer {
    fn load(&self, path: &Path) -> Result<(), String> {
        *self.loaded.lock().unwrap() = Some(path.to_path_buf());
        *self.time_pos.lock().unwrap() = Some(0.0);
        self.events
            .lock()
            .unwrap()
            .push_back(PlayerEvent::FileLoaded);
        Ok(())
    }

    fn stop(&self) -> Result<(), String> {
        *self.loaded.lock().unwrap() = None;
        *self.time_pos.lock().unwrap() = None;
        Ok(())
    }

    fn set_paused(&self, _paused: bool) -> Result<(), String> {
        Ok(())
    }

    fn seek_exact(&self, seconds: f64) -> Result<(), String> {
        *self.time_pos.lock().unwrap() = Some(seconds);
        Ok(())
    }

    fn set_speed(&self, _speed: f64) -> Result<(), String> {
        Ok(())
    }

    fn set_volume(&self, _volume: i32) -> Result<(), String> {
        Ok(())
    }

    fn set_mute(&self, _muted: bool) -> Result<(), String> {
        Ok(())
    }

    fn capture_frame(&self, destination: &Path) -> Result<(), String> {
        self.captured
            .lock()
            .unwrap()
            .push(destination.to_path_buf());
        fs::write(destination, b"fake-current-frame-jpeg").map_err(|e| e.to_string())
    }

    fn snapshot(&self) -> PlayerSnapshot {
        PlayerSnapshot {
            time_pos: *self.time_pos.lock().unwrap(),
            duration: Some(10.0),
            paused: Some(false),
            eof_reached: None,
            core_idle: None,
            paused_for_cache: None,
            loaded: self.loaded.lock().unwrap().is_some(),
            error: None,
        }
    }

    fn take_events(&self) -> Vec<PlayerEvent> {
        self.events.lock().unwrap().drain(..).collect()
    }

    fn destroy(&self) {
        *self.loaded.lock().unwrap() = None;
    }
}

struct FakeBackend {
    player: Arc<FakePlayer>,
}

impl PlaybackBackend for FakeBackend {
    fn create_player(
        &self,
        _native_view: &rune::NativeView,
    ) -> Result<Arc<dyn PlaybackController>, String> {
        Ok(self.player.clone())
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_temp_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "frameshelf-ui-cover-test-{}-{nanos}-{sequence}",
        std::process::id()
    ))
}

fn wait_until(
    rt: &mut Runtime<AppState>,
    label: &str,
    mut condition: impl FnMut(&AppState) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        rt.frame(DT);
        if condition(&rt.state) {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timeout waiting for {label}; status={:?}",
                rt.state.status_text()
            );
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn set_cover_button_captures_current_frame_into_separate_covers_directory() {
    let temp = unique_temp_dir();
    let root = temp.join("Library");
    fs::create_dir_all(&root).unwrap();
    let library =
        frameshelf_core::services::library::create(root.to_string_lossy().as_ref(), "测试库")
            .unwrap();
    let store = frameshelf_core::services::library::open_store(&library).unwrap();

    let relative = "视频/clip.mp4";
    let media_path = root.join("视频").join("clip.mp4");
    fs::create_dir_all(media_path.parent().unwrap()).unwrap();
    fs::write(&media_path, b"fake video bytes").unwrap();
    let record = MediaRecord {
        id: 0,
        location_kind: MediaLocationKind::Library,
        stored_path: relative.to_string(),
        folder: "视频".to_string(),
        file_name: "clip.mp4".to_string(),
        kind: MediaKind::Video,
        size_bytes: 16,
        last_write_time: TS.to_string(),
        imported_at: TS.to_string(),
        rating: 0,
    };
    let media_id = store.add_media(&[record]).unwrap()[0].id;

    let player = Arc::new(FakePlayer::new());
    let backend: Arc<dyn frameshelf_core::traits::LibraryBackend> = store;
    let services = Arc::new(LibraryServices {
        library: library.clone(),
        backend,
        thumbnails: Some(Arc::new(FakeProvider)),
        metadata_reader: None,
        metadata_reader_error: None,
        fingerprinter: None,
        recycle_bin: None,
        thumbnail_loader: Some(Arc::new(FakeLoader)),
        image_loader: None,
        playback: Arc::new(MediaPlaybackCoordinator::new()),
        name_comparer: Arc::new(PortableNaturalComparer),
    });

    let mut state = AppState::default();
    state.app_services.playback_backend = Some(Arc::new(FakeBackend {
        player: Arc::clone(&player),
    }));
    state.install_library_services_sync(services).unwrap();

    let spec = frameshelf_ui::app_spec(
        "FrameShelf",
        (1280.0, 800.0),
        AppState::default,
        Some((900.0, 480.0)),
    );
    let mut rt = spec
        .with_state(state)
        .headless_runtime((1280.0, 800.0), Env::new(true, 1.0));
    rt.frame(0.0);

    rt.click(&format!("card-{media_id}"));
    rt.frame(DT);
    wait_until(&mut rt, "video selected", |s| {
        s.preview.media_id == Some(media_id) && s.preview.is_video
    });

    // The button sits beside "add-marker" even before playback starts.
    assert!(rt.find("add-marker").is_some());
    assert!(rt.find("set-cover").is_some());

    rt.click("play-toggle");
    wait_until(&mut rt, "player loaded", |s| {
        s.preview.show_video && s.preview.file_loaded && s.preview.player.is_some()
    });
    player.set_time(3.25);
    wait_until(&mut rt, "position polled", |s| {
        s.preview.position_ms == 3_250
    });

    rt.click("set-cover");
    let cover_path = frameshelf_core::services::covers::cover_path(&library, media_id);
    wait_until(&mut rt, "cover saved", |s| {
        cover_path.is_file() && s.last_action == "已设置视频封面"
    });

    assert_eq!(
        fs::read(&cover_path).unwrap(),
        b"fake-current-frame-jpeg",
        "cover should come from the captured current frame"
    );
    assert_eq!(
        cover_path,
        root.join(".frameshelf")
            .join("covers")
            .join(format!("{media_id}.jpg"))
    );
    assert!(
        !library
            .thumbnail_directory()
            .join(format!("{media_id}.jpg"))
            .exists(),
        "custom cover must not be stored in the thumbnail cache directory"
    );
    assert_eq!(player.captured_paths().len(), 1);
    assert_eq!(
        frameshelf_core::services::covers::cover_path(&library, media_id),
        cover_path
    );

    let _ = fs::remove_dir_all(&temp);
}
