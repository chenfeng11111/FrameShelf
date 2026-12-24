//! Phase 4 headless tests: libmpv playback integration (via a fake playback
//! backend), animated images, image zoom/pan, window placement persistence
//! and second-player lifecycle.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::{
    DuplicateCandidate, DuplicateScanResult, MediaKind, MediaLocationKind, MediaMetadata,
    MediaRecord,
};
use frameshelf_core::rules::natural_sort::PortableNaturalComparer;
use frameshelf_core::services::playback::MediaPlaybackCoordinator;
use frameshelf_core::store::SqliteLibraryStore;
use frameshelf_core::traits::{
    LibraryBackend, MetadataReader, RecycleBin, ThumbnailFingerprinter, ThumbnailProvider,
};
use frameshelf_ui::app_state::{AppState, DuplicateWindowState};
use frameshelf_ui::services::{
    AnimatedBitmap, ImageBitmapLoader, LibraryServices, PlaybackBackend, PlaybackController,
    PlayerEvent, PlayerSnapshot, ThumbnailBitmapLoader,
};
use frameshelf_ui::thumbs::RgbaBitmap;
use rune::{Env, Key, KeyEvent, Runtime};
use tempfile::TempDir;

const TS: &str = "2024-01-01T00:00:00.0000000+00:00";
const DT: f64 = 1.0 / 60.0;

// ── Fakes ──────────────────────────────────────────────────────────────────

struct FakeThumbProvider;
impl ThumbnailProvider for FakeThumbProvider {
    fn thumbnail_path(
        &self,
        _library: &frameshelf_core::models::Library,
        record: &MediaRecord,
        _cancel: &CancelToken,
    ) -> Option<PathBuf> {
        Some(PathBuf::from(format!("thumb-{}.jpg", record.id)))
    }
}

struct FakeThumbLoader;
impl ThumbnailBitmapLoader for FakeThumbLoader {
    fn load_thumbnail(&self, _path: &Path, _cancel: &CancelToken) -> Option<RgbaBitmap> {
        Some(RgbaBitmap {
            width: 8,
            height: 8,
            rgba: vec![200; 8 * 8 * 4],
        })
    }
}

struct FakeImageLoader;
impl ImageBitmapLoader for FakeImageLoader {
    fn load_image(&self, _path: &Path, _max: u32, _cancel: &CancelToken) -> Option<RgbaBitmap> {
        Some(RgbaBitmap {
            width: 1000,
            height: 500,
            rgba: vec![120; 1000 * 500 * 4],
        })
    }

    fn load_animation(
        &self,
        path: &Path,
        _max: u32,
        _cancel: &CancelToken,
    ) -> Option<AnimatedBitmap> {
        if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
        {
            let frame = |value: u8| RgbaBitmap {
                width: 4,
                height: 4,
                rgba: vec![value; 4 * 4 * 4],
            };
            Some(AnimatedBitmap {
                width: 4,
                height: 4,
                frames: vec![frame(10), frame(20), frame(30)],
                durations_ms: vec![100, 100, 200],
                play_count: None,
                cycle_ms: 400,
            })
        } else {
            None
        }
    }
}

struct FakeMetadataReader;
impl MetadataReader for FakeMetadataReader {
    fn extract(
        &self,
        _file_path: &Path,
        _kind: MediaKind,
        _cancel: &CancelToken,
    ) -> frameshelf_core::Result<Option<MediaMetadata>> {
        Ok(Some(MediaMetadata {
            width: Some(1280),
            height: Some(720),
            duration_ms: Some(10_000),
            video_codec: Some("AVC".to_string()),
            audio_codec: Some("AAC".to_string()),
            bitrate: Some(1_500_000),
            frame_rate: Some(30.0),
            extracted_at: TS.to_string(),
        }))
    }
}

struct FakeFingerprinter;
impl ThumbnailFingerprinter for FakeFingerprinter {
    fn fingerprint(&self, _thumbnail_path: &Path) -> Option<u64> {
        Some(1)
    }
}

struct FakeRecycleBin;
impl RecycleBin for FakeRecycleBin {
    fn send_to_recycle_bin(
        &self,
        path: &Path,
        cancel: &CancelToken,
    ) -> frameshelf_core::Result<frameshelf_core::traits::DeleteOutcome> {
        cancel.check()?;
        if path.is_dir() {
            fs::remove_dir_all(path)?;
        } else if path.is_file() {
            fs::remove_file(path)?;
        }
        Ok(frameshelf_core::traits::DeleteOutcome::Recycled)
    }
}

#[derive(Default)]
struct FakePlayerState {
    loaded_path: Option<PathBuf>,
    stopped: u32,
    paused: Option<bool>,
    seeks: Vec<f64>,
    speed: f64,
    volume: i32,
    mute: bool,
    time_pos: Option<f64>,
    duration: Option<f64>,
    error: Option<String>,
}

struct FakePlayer {
    state: Mutex<FakePlayerState>,
    events: Mutex<VecDeque<PlayerEvent>>,
    destroyed: AtomicBool,
}

impl FakePlayer {
    fn new() -> Self {
        Self {
            state: Mutex::new(FakePlayerState {
                speed: 1.0,
                volume: 80,
                ..Default::default()
            }),
            events: Mutex::new(VecDeque::new()),
            destroyed: AtomicBool::new(false),
        }
    }

    fn set_time(&self, seconds: f64) {
        if let Ok(mut state) = self.state.lock() {
            state.time_pos = Some(seconds);
        }
    }

    fn loaded_path(&self) -> Option<PathBuf> {
        self.state.lock().ok().and_then(|s| s.loaded_path.clone())
    }

    fn state_snapshot(&self) -> FakePlayerState {
        let s = self.state.lock().unwrap();
        FakePlayerState {
            loaded_path: s.loaded_path.clone(),
            stopped: s.stopped,
            paused: s.paused,
            seeks: s.seeks.clone(),
            speed: s.speed,
            volume: s.volume,
            mute: s.mute,
            time_pos: s.time_pos,
            duration: s.duration,
            error: s.error.clone(),
        }
    }
}

impl PlaybackController for FakePlayer {
    fn load(&self, path: &Path) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        state.loaded_path = Some(path.to_path_buf());
        state.time_pos = Some(0.0);
        state.duration = Some(10.0);
        self.events
            .lock()
            .unwrap()
            .push_back(PlayerEvent::FileLoaded);
        Ok(())
    }

    fn stop(&self) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        state.stopped += 1;
        state.loaded_path = None;
        state.time_pos = None;
        Ok(())
    }

    fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.state.lock().unwrap().paused = Some(paused);
        Ok(())
    }

    fn seek_exact(&self, seconds: f64) -> Result<(), String> {
        self.state.lock().unwrap().seeks.push(seconds);
        Ok(())
    }

    fn set_speed(&self, speed: f64) -> Result<(), String> {
        self.state.lock().unwrap().speed = speed;
        Ok(())
    }

    fn set_volume(&self, volume: i32) -> Result<(), String> {
        self.state.lock().unwrap().volume = volume;
        Ok(())
    }

    fn set_mute(&self, muted: bool) -> Result<(), String> {
        self.state.lock().unwrap().mute = muted;
        Ok(())
    }

    fn snapshot(&self) -> PlayerSnapshot {
        let state = self.state.lock().unwrap();
        PlayerSnapshot {
            time_pos: state.time_pos,
            duration: state.duration,
            paused: state.paused,
            eof_reached: None,
            core_idle: None,
            paused_for_cache: None,
            loaded: state.loaded_path.is_some(),
            error: state.error.clone(),
        }
    }

    fn take_events(&self) -> Vec<PlayerEvent> {
        self.events.lock().unwrap().drain(..).collect()
    }

    fn destroy(&self) {
        self.destroyed.store(true, Ordering::Release);
        if let Ok(mut state) = self.state.lock() {
            state.loaded_path = None;
        }
    }
}

struct FakeBackend {
    created: Mutex<Vec<Arc<FakePlayer>>>,
    pending_failures: AtomicUsize,
}

impl FakeBackend {
    fn new() -> Self {
        Self {
            created: Mutex::new(Vec::new()),
            pending_failures: AtomicUsize::new(0),
        }
    }

    fn players(&self) -> Vec<Arc<FakePlayer>> {
        self.created.lock().unwrap().clone()
    }

    fn last(&self) -> Option<Arc<FakePlayer>> {
        self.players().last().cloned()
    }
}

impl PlaybackBackend for FakeBackend {
    fn create_player(
        &self,
        _native_view: &rune::NativeView,
    ) -> Result<Arc<dyn PlaybackController>, String> {
        if self.pending_failures.load(Ordering::Acquire) > 0 {
            self.pending_failures.fetch_sub(1, Ordering::AcqRel);
            return Err("pending: container not attached".to_string());
        }
        let player = Arc::new(FakePlayer::new());
        self.created.lock().unwrap().push(Arc::clone(&player));
        Ok(player)
    }
}

fn fake_services(
    library: frameshelf_core::models::Library,
    store: Arc<SqliteLibraryStore>,
) -> Arc<LibraryServices> {
    let backend: Arc<dyn LibraryBackend> = store;
    Arc::new(LibraryServices {
        library,
        backend,
        thumbnails: Some(Arc::new(FakeThumbProvider)),
        metadata_reader: Some(Arc::new(FakeMetadataReader)),
        metadata_reader_error: None,
        fingerprinter: Some(Arc::new(FakeFingerprinter)),
        recycle_bin: Some(Arc::new(FakeRecycleBin)),
        thumbnail_loader: Some(Arc::new(FakeThumbLoader)),
        image_loader: Some(Arc::new(FakeImageLoader)),
        playback: Arc::new(MediaPlaybackCoordinator::new()),
        name_comparer: Arc::new(PortableNaturalComparer),
    })
}

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
    library: frameshelf_core::models::Library,
    store: Arc<SqliteLibraryStore>,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("MediaLibrary");
        let library =
            frameshelf_core::services::library::create(root.to_str().unwrap(), name).unwrap();
        let store = frameshelf_core::services::library::open_store(&library).unwrap();
        Self {
            _temp: temp,
            root,
            library,
            store,
        }
    }

    fn add_file(&mut self, relative: &str, kind: MediaKind, content: &[u8]) -> i64 {
        let full = self.root.join(relative);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&full, content).unwrap();
        let file_name = full.file_name().unwrap().to_string_lossy().into_owned();
        let folder = relative
            .rsplit_once(['\\', '/'])
            .map(|(folder, _)| folder.replace('/', "\\"))
            .unwrap_or_default();
        let record = MediaRecord {
            id: 0,
            location_kind: MediaLocationKind::Library,
            stored_path: relative.replace('/', "\\"),
            folder,
            file_name,
            kind,
            size_bytes: content.len() as i64,
            last_write_time: TS.to_string(),
            imported_at: TS.to_string(),
            rating: 0,
        };
        let inserted = self.store.add_media(&[record]).unwrap();
        inserted[0].id
    }

    fn services(&self) -> Arc<LibraryServices> {
        fake_services(self.library.clone(), self.store.clone())
    }

    fn state_with_backend(&self, backend: Arc<FakeBackend>) -> AppState {
        let mut state = AppState::default();
        state.app_services.playback_backend = Some(backend);
        state
            .install_library_services_sync(self.services())
            .unwrap();
        state
    }
}

fn runtime_with(state: AppState) -> Runtime<AppState> {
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
    rt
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

// ── Tests ──────────────────────────────────────────────────────────────────

#[test]
fn real_mpv_integration_uses_backend_and_keeps_state_machine() {
    let mut fx = Fixture::new("播放");
    let clip = fx.add_file("clip.mp4", MediaKind::Video, b"video");
    let backend = Arc::new(FakeBackend::new());
    backend.pending_failures.store(1, Ordering::Release);
    let mut rt = runtime_with(fx.state_with_backend(Arc::clone(&backend)));
    rt.click(&format!("card-{clip}"));
    wait_until(&mut rt, "video metadata", |s| {
        s.item_by_id(clip)
            .and_then(|item| item.metadata.clone())
            .is_some()
    });
    assert!(!rt.state.preview.show_video);
    assert!(rt.state.preview.player.is_none());

    // First click: container not ready -> pending retry creates the player on poll.
    rt.click("play-toggle");
    rt.frame(DT);
    assert!(rt.state.preview.show_video);
    assert!(rt.state.preview.playback_lease.is_some());
    wait_until(&mut rt, "player created", |s| s.preview.player.is_some());
    let player = backend.last().expect("fake player");
    assert!(player.loaded_path().is_some());
    wait_until(&mut rt, "file loaded", |s| s.preview.file_loaded);

    let state = player.state_snapshot();
    assert_eq!(state.speed, 1.0);
    assert_eq!(state.volume, 80);
    assert!(!state.mute);
    assert_eq!(state.paused, Some(false));

    // Observed time-pos drives progress/time and seek commands.
    player.set_time(2.5);
    rt.frame(0.06);
    assert!((rt.state.preview.position_ms - 2500).abs() <= 60);
    assert_eq!(rt.state.preview.duration_ms, 10_000);
    rt.state.seek_preview_to(4_000);
    assert_eq!(player.state_snapshot().seeks.last().copied(), Some(4.0));

    // Speed / volume / mute propagate to the player immediately.
    rt.state.preview_set_speed(1.5);
    rt.state.preview_set_volume(60);
    rt.state.toggle_preview_mute();
    let state = player.state_snapshot();
    assert_eq!(state.speed, 1.5);
    assert_eq!(state.volume, 60);
    assert!(state.mute);

    // Pause keeps the lease and pauses only the player.
    rt.click("play-toggle");
    rt.frame(DT);
    assert!(!rt.state.preview.is_playing);
    assert!(rt.state.preview.playback_lease.is_some());
    assert_eq!(player.state_snapshot().paused, Some(true));
    rt.click("play-toggle");
    rt.frame(DT);
    assert_eq!(player.state_snapshot().paused, Some(false));

    // End-of-file releases the lease and restores the cover.
    player
        .events
        .lock()
        .unwrap()
        .push_back(PlayerEvent::EndFile {
            reason: 0,
            eof: true,
            error: None,
        });
    rt.frame(DT);
    assert!(!rt.state.preview.show_video);
    assert!(rt.state.preview.playback_lease.is_none());
    assert!(rt.find("preview-cover").is_some());

    // Explicit stop unloads the current file.
    rt.click("play-toggle");
    rt.frame(DT);
    wait_until(&mut rt, "file loaded again", |s| s.preview.file_loaded);
    rt.click("stop-button");
    rt.frame(DT);
    assert!(
        rt.state.preview.player.is_some(),
        "main player handle is reused"
    );
    assert!(player.state_snapshot().stopped >= 1);
    assert!(rt.state.preview.playback_lease.is_none());

    // Error from mpv surfaces as a message and releases occupancy.
    rt.click("play-toggle");
    rt.frame(DT);
    wait_until(&mut rt, "file loaded third time", |s| s.preview.file_loaded);
    player
        .events
        .lock()
        .unwrap()
        .push_back(PlayerEvent::EndFile {
            reason: 4,
            eof: false,
            error: Some("failed".to_string()),
        });
    rt.frame(DT);
    assert!(rt.state.preview.message.is_some());
    assert!(rt.state.preview.playback_lease.is_none());

    // Dropping the state destroys the main player.
    drop(rt);
    assert!(player.destroyed.load(Ordering::Acquire));
}

#[test]
fn switching_selection_stops_playback_and_releases_lease() {
    let mut fx = Fixture::new("切换");
    let a = fx.add_file("a.mp4", MediaKind::Video, b"a");
    let b = fx.add_file("b.jpg", MediaKind::Image, b"b");
    let backend = Arc::new(FakeBackend::new());
    let mut rt = runtime_with(fx.state_with_backend(Arc::clone(&backend)));
    rt.click(&format!("card-{a}"));
    wait_until(&mut rt, "select a", |s| s.preview.media_id == Some(a));
    rt.click("play-toggle");
    wait_until(&mut rt, "player loaded", |s| s.preview.file_loaded);
    let player = backend.last().unwrap();
    rt.click(&format!("card-{b}"));
    wait_until(&mut rt, "select b", |s| s.preview.media_id == Some(b));
    assert!(rt.state.preview.playback_lease.is_none());
    assert!(!rt.state.preview.show_video);
    assert!(player.state_snapshot().stopped >= 1);
    assert!(player.loaded_path().is_none());
}

#[test]
fn animated_image_playback_pause_resume_and_release() {
    let mut fx = Fixture::new("动图");
    let gif = fx.add_file("anim.gif", MediaKind::Image, b"gif");
    let clip = fx.add_file("clip.mp4", MediaKind::Video, b"v");
    let backend = Arc::new(FakeBackend::new());
    let mut rt = runtime_with(fx.state_with_backend(Arc::clone(&backend)));
    rt.click(&format!("card-{gif}"));
    wait_until(&mut rt, "animation decoded", |s| {
        s.preview.animation.is_some()
    });
    assert!(!rt.state.preview.is_loading);
    assert!(rt.state.preview.display_pixels().is_some());
    assert!(rt.find("animation-toggle").is_some());

    // Advance the virtual clock: frame index follows durations 100/100/200.
    rt.frame(0.0);
    let initial = rt.state.preview.animation.as_ref().unwrap().frame_index;
    assert_eq!(initial, 0);
    rt.frame(0.11);
    assert_eq!(rt.state.preview.animation.as_ref().unwrap().frame_index, 1);
    rt.frame(0.11);
    assert_eq!(rt.state.preview.animation.as_ref().unwrap().frame_index, 2);
    rt.frame(0.21);
    assert_eq!(rt.state.preview.animation.as_ref().unwrap().frame_index, 0);

    // Pause keeps the current frame; resume continues from the same frame.
    rt.click("animation-toggle");
    rt.frame(DT);
    assert!(!rt.state.preview.animation.as_ref().unwrap().is_playing);
    let paused_frame = rt.state.preview.animation.as_ref().unwrap().frame_index;
    rt.frame(0.5);
    assert_eq!(
        rt.state.preview.animation.as_ref().unwrap().frame_index,
        paused_frame
    );
    rt.click("animation-toggle");
    rt.frame(DT);
    assert!(rt.state.preview.animation.as_ref().unwrap().is_playing);
    rt.frame(0.5);
    assert_ne!(
        rt.state.preview.animation.as_ref().unwrap().frame_index,
        paused_frame
    );

    // Switching selection drops the animation frames.
    rt.click(&format!("card-{clip}"));
    wait_until(&mut rt, "switch to video", |s| {
        s.preview.media_id == Some(clip)
    });
    assert!(rt.state.preview.animation.is_none());
}

#[test]
fn image_zoom_pan_double_click_and_clamping() {
    let mut fx = Fixture::new("缩放");
    let img = fx.add_file("big.jpg", MediaKind::Image, b"img");
    let backend = Arc::new(FakeBackend::new());
    let mut rt = runtime_with(fx.state_with_backend(Arc::clone(&backend)));
    rt.click(&format!("card-{img}"));
    wait_until(&mut rt, "image loaded", |s| s.preview.image.is_some());
    assert_eq!(rt.state.preview.image_size, (1000, 500));
    rt.frame(0.0);
    // Preview image area for a 1280x800 window; use a known viewport.
    rt.state.layout_probe.preview_image_size.set((400.0, 200.0));
    // fit = 0.4; toggle-fit goes to 1:1 (zoom = 2.5).
    assert_eq!(rt.state.preview.zoom.get(), 1.0);
    rt.state.preview_toggle_fit();
    assert!((rt.state.preview.zoom.get() - 2.5).abs() < 1e-4);

    // Pan is clamped to half the overflow: rendered 1000 - 400 = 600 -> 300.
    rt.state.preview_pan_by(10_000.0, 10_000.0);
    let offset = rt.state.preview.offset.get();
    assert!((offset[0] - 300.0).abs() < 1e-3);
    assert!((offset[1] - 150.0).abs() < 1e-3);
    rt.state.preview_pan_by(-10_000.0, -10_000.0);
    let offset = rt.state.preview.offset.get();
    assert!((offset[0] + 300.0).abs() < 1e-3);
    assert!((offset[1] + 150.0).abs() < 1e-3);

    // Zoom out clamps offsets back to zero.
    rt.state.preview_zoom_by(0.01);
    assert_eq!(rt.state.preview.zoom.get(), 1.0);
    assert_eq!(rt.state.preview.offset.get(), [0.0, 0.0]);
    rt.state.preview_zoom_by(100.0);
    assert_eq!(rt.state.preview.zoom.get(), 8.0);
    // Double click toggles back to fit.
    rt.state.preview_toggle_fit();
    assert_eq!(rt.state.preview.zoom.get(), 1.0);
    assert_eq!(rt.state.preview.offset.get(), [0.0, 0.0]);
}

#[test]
fn window_placement_round_trips_into_settings() {
    let mut state = AppState::default();
    let placement = rune::WindowPlacement {
        position: (150, 90),
        content_position: (150, 120),
        content_size: (1650, 1050),
        scale: 1.5,
        maximized: true,
        minimized: false,
        full_screen: false,
        restore: Some(((150, 90), (1500, 900))),
        display: Some(((0, 0), (2560, 1600))),
        work_area: Some(((0, 0), (2560, 1500))),
    };
    state.apply_window_placement(placement);
    assert!(state.settings.window_maximized);
    assert!((state.settings.window_width - 1000.0).abs() < 1e-3);
    assert!((state.settings.window_height - 600.0).abs() < 1e-3);
    assert!((state.settings.window_left.unwrap() - 100.0).abs() < 1e-3);
    assert!((state.settings.window_top.unwrap() - 60.0).abs() < 1e-3);
    assert!((state.layout.work_area.0 - 1706.6667).abs() < 0.1);

    let normal = rune::WindowPlacement {
        position: (300, 200),
        content_size: (1200, 750),
        scale: 1.0,
        maximized: false,
        restore: None,
        ..Default::default()
    };
    state.apply_window_placement(normal);
    assert!(!state.settings.window_maximized);
    assert_eq!(state.settings.window_width, 1200.0);
    assert_eq!(state.settings.window_height, 750.0);
    assert_eq!(state.settings.window_left, Some(300.0));
    assert_eq!(state.settings.window_top, Some(200.0));
}

#[test]
fn plain_wheel_scrolls_one_row_per_notch_and_accumulates_precise_deltas() {
    let mut fx = Fixture::new("滚轮");
    for index in 0..60 {
        fx.add_file(&format!("img{index:02}.jpg"), MediaKind::Image, b"x");
    }
    let backend = Arc::new(FakeBackend::new());
    let mut rt = runtime_with(fx.state_with_backend(backend));
    rt.frame(DT);
    let max_y = rt.state.scroll_probe.max_y.get();
    assert!(max_y > 0.0, "grid must be scrollable with 60 items");
    let (x, y) = rt.find("browse-grid-scroll").expect("grid viewport");
    let pitch = frameshelf_ui::layout::card_metrics(
        rt.state.layout_probe.center_width.get(),
        rt.state.browse.items_per_row,
    )
    .row_pitch;
    assert_eq!(rt.state.scroll_probe.y.get(), 0.0);

    // One wheel notch (negative ticks = content moves up/view later) scrolls one row.
    rt.wheel_event(
        rune::WheelEvent::new(0.0, -120.0)
            .at(x, y)
            .phase(rune::GesturePhase::Moved)
            .notch(true)
            .ticks(Some(-1.0)),
    );
    rt.frame(DT);
    let after_notch = rt.state.scroll_probe.y.get();
    assert!(
        (after_notch - f64::from(pitch)).abs() <= 2.0,
        "expected one row ({pitch}), got {after_notch}"
    );

    // Precise trackpad deltas accumulate until a whole row is reached.
    let half = -pitch / 2.0 - 1.0;
    rt.wheel_event(
        rune::WheelEvent::new(0.0, half)
            .at(x, y)
            .phase(rune::GesturePhase::Moved)
            .precise(true),
    );
    rt.frame(DT);
    assert!(
        (rt.state.scroll_probe.y.get() - after_notch).abs() <= 2.0,
        "partial precise delta must not scroll yet"
    );
    rt.wheel_event(
        rune::WheelEvent::new(0.0, half)
            .at(x, y)
            .phase(rune::GesturePhase::Moved)
            .precise(true),
    );
    rt.frame(DT);
    let after_precise = rt.state.scroll_probe.y.get();
    assert!(
        (after_precise - (after_notch + f64::from(pitch))).abs() <= 2.0,
        "accumulated precise deltas should move one row: {after_notch} -> {after_precise}"
    );
}

#[test]
fn arrow_navigation_scrolls_grid_only_when_selection_leaves_viewport() {
    let mut fx = Fixture::new("键盘滚动");
    for index in 0..60 {
        fx.add_file(&format!("img{index:02}.jpg"), MediaKind::Image, b"x");
    }
    let backend = Arc::new(FakeBackend::new());
    let mut rt = runtime_with(fx.state_with_backend(backend));
    rt.frame(DT);
    rt.update(|_, tx| tx.focus("pane-center", true));
    rt.frame(DT);

    let press = |rt: &mut Runtime<AppState>, key: Key| {
        rt.key(KeyEvent::from(key));
        rt.frame(DT);
    };

    let cols = rt.state.grid_columns();
    let metrics = rt.state.grid_metrics();
    let viewport_h = rt.state.scroll_probe.viewport_h.get();
    assert!(viewport_h > 0.0, "grid viewport height must be known");
    assert!(rt.state.scroll_probe.max_y.get() > 0.0);

    // 第一行可见，方向键在可见区域内移动时不应改变滚动位置。
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Right);
    assert_eq!(rt.state.scroll_probe.y.get(), 0.0);
    if metrics.card_height + metrics.row_pitch <= viewport_h {
        press(&mut rt, Key::Down);
        assert_eq!(
            rt.state.scroll_probe.y.get(),
            0.0,
            "moving to an already visible row must not scroll"
        );
    }

    // End 跳到末尾：应只滚动到末行刚好进入窗口底部，而不是把末行顶到窗口最上方。
    press(&mut rt, Key::End);
    let y = rt.state.scroll_probe.y.get() as f32;
    let last_row = (rt.state.browse.items.len() - 1) / cols;
    let last_top = last_row as f32 * metrics.row_pitch;
    let last_bottom = last_top + metrics.card_height;
    assert!(y > 0.0);
    assert!(
        (y + viewport_h - last_bottom).abs() <= 2.0,
        "last row should align with viewport bottom: y={y}, viewport={viewport_h}, bottom={last_bottom}"
    );
    assert!(
        last_top >= y - 0.5,
        "last row top {last_top} should remain visible below scroll offset {y}"
    );

    // Home 回到开头，再把首行滚动回窗口顶部。
    press(&mut rt, Key::Home);
    assert_eq!(rt.state.scroll_probe.y.get(), 0.0);
}

#[test]
fn duplicate_window_second_player_lifecycle_and_close_release() {
    let mut fx = Fixture::new("查重播放");
    let a = fx.add_file("dupA.mp4", MediaKind::Video, b"aaaaaaaaaa");
    let b = fx.add_file("dupB.mp4", MediaKind::Video, b"bbbbbbbbbb");
    let backend = Arc::new(FakeBackend::new());
    let mut state = fx.state_with_backend(Arc::clone(&backend));
    let result = DuplicateScanResult {
        tolerance_ms: 1000,
        candidates: vec![
            DuplicateCandidate {
                record: state.item_by_id(a).map(|i| i.record.clone()).unwrap(),
                duration_ms: 5000,
                width: Some(1280),
                height: Some(720),
                visual_hash: None,
                is_suggested_keep: true,
            },
            DuplicateCandidate {
                record: state.item_by_id(b).map(|i| i.record.clone()).unwrap(),
                duration_ms: 5000,
                width: Some(1280),
                height: Some(720),
                visual_hash: None,
                is_suggested_keep: false,
            },
        ],
        ..Default::default()
    };
    let mut dup = DuplicateWindowState::new("".to_string(), 1000, 0.3134);
    dup.is_scanning = false;
    state.duplicate = Some(dup);
    state.apply_duplicate_result(result);
    let mut rt = runtime_with(state);

    rt.state.duplicate_row_click(a, false, false);
    rt.frame(DT);
    rt.state.duplicate_preview_play_pause();
    wait_until(&mut rt, "second player loaded", |s| {
        s.duplicate.as_ref().is_some_and(|d| d.preview.file_loaded)
    });
    let players = backend.players();
    assert_eq!(players.len(), 1);
    let second = Arc::clone(&players[0]);
    assert!(second.loaded_path().is_some());
    assert!(
        rt.state.preview.player.is_none(),
        "main preview not created"
    );
    assert!(
        rt.state
            .duplicate
            .as_ref()
            .is_some_and(|d| d.preview.playback_lease.is_some())
    );

    // Selecting another row stops the previous file and releases its lease.
    rt.state.duplicate_row_click(b, false, false);
    rt.frame(DT);
    assert!(second.state_snapshot().stopped >= 1);
    assert!(
        rt.state
            .duplicate
            .as_ref()
            .is_some_and(|d| d.preview.playback_lease.is_none())
    );

    // Play row B then close the duplicate window: second player is destroyed.
    rt.state.duplicate_preview_play_pause();
    wait_until(&mut rt, "row b loaded", |s| {
        s.duplicate.as_ref().is_some_and(|d| d.preview.file_loaded)
    });
    assert_eq!(backend.players().len(), 1, "second player handle reused");
    rt.update(|s, _| s.on_duplicate_window_closed());
    rt.frame(DT);
    assert!(rt.state.duplicate.is_none());
    assert!(second.destroyed.load(Ordering::Acquire));
}
