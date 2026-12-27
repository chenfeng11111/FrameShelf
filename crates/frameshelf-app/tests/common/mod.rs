//! Shared fakes, fixtures and helpers for headless UI integration tests.
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::{MediaKind, MediaLocationKind, MediaMetadata, MediaRecord};
use frameshelf_core::rules::natural_sort::PortableNaturalComparer;
use frameshelf_core::services::playback::MediaPlaybackCoordinator;
use frameshelf_core::store::SqliteLibraryStore;
use frameshelf_core::traits::{
    LibraryBackend, MetadataReader, RecycleBin, ThumbnailFingerprinter, ThumbnailProvider,
};
use frameshelf_ui::app_state::AppState;
use frameshelf_ui::services::{
    AnimatedBitmap, ImageBitmapLoader, LibraryServices, PlaybackBackend, PlaybackController,
    PlayerEvent, PlayerSnapshot, ThumbnailBitmapLoader,
};
use frameshelf_ui::thumbs::RgbaBitmap;
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use tempfile::TempDir;

pub const TS: &str = "2024-01-01T00:00:00.0000000+00:00";
pub const DT: f64 = 1.0 / 60.0;

// ── Fakes ──────────────────────────────────────────────────────────────────

pub struct FakeThumbProvider;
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

pub struct FakeThumbLoader;
impl ThumbnailBitmapLoader for FakeThumbLoader {
    fn load_thumbnail(&self, _path: &Path, _cancel: &CancelToken) -> Option<RgbaBitmap> {
        Some(RgbaBitmap {
            width: 8,
            height: 8,
            rgba: vec![200; 8 * 8 * 4],
        })
    }
}

pub struct FakeImageLoader;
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

pub struct FakeMetadataReader {
    fixed_duration_ms: Option<i64>,
}

impl FakeMetadataReader {
    pub fn new(fixed_duration_ms: Option<i64>) -> Self {
        Self { fixed_duration_ms }
    }
}

impl MetadataReader for FakeMetadataReader {
    fn extract(
        &self,
        file_path: &Path,
        _kind: MediaKind,
        _cancel: &CancelToken,
    ) -> frameshelf_core::Result<Option<MediaMetadata>> {
        let duration_ms = match self.fixed_duration_ms {
            Some(duration_ms) => duration_ms,
            None => {
                let name = file_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if name.starts_with("dupa") {
                    5000
                } else if name.starts_with("dupb") {
                    5200
                } else if name.starts_with("other") {
                    8000
                } else if name.contains("clip") {
                    5000
                } else {
                    1200
                }
            }
        };
        Ok(Some(MediaMetadata {
            width: Some(1280),
            height: Some(720),
            duration_ms: Some(duration_ms),
            video_codec: Some("AVC".to_string()),
            audio_codec: Some("AAC".to_string()),
            bitrate: Some(1_500_000),
            frame_rate: Some(30.0),
            extracted_at: TS.to_string(),
        }))
    }
}

pub struct FakeFingerprinter;
impl ThumbnailFingerprinter for FakeFingerprinter {
    fn fingerprint(&self, thumbnail_path: &Path) -> Option<u64> {
        let text = thumbnail_path.to_string_lossy();
        let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
        Some(digits.parse::<u64>().unwrap_or(1))
    }
}

pub struct FakeRecycleBin;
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
pub struct FakePlayerState {
    pub loaded_path: Option<PathBuf>,
    pub stopped: u32,
    pub paused: Option<bool>,
    pub seeks: Vec<f64>,
    pub speed: f64,
    pub volume: i32,
    pub mute: bool,
    pub time_pos: Option<f64>,
    pub duration: Option<f64>,
    pub error: Option<String>,
}

pub struct FakePlayer {
    pub state: Mutex<FakePlayerState>,
    pub events: Mutex<VecDeque<PlayerEvent>>,
    pub destroyed: AtomicBool,
}

impl FakePlayer {
    pub fn new() -> Self {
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

    pub fn set_time(&self, seconds: f64) {
        if let Ok(mut state) = self.state.lock() {
            state.time_pos = Some(seconds);
        }
    }

    pub fn loaded_path(&self) -> Option<PathBuf> {
        self.state.lock().ok().and_then(|s| s.loaded_path.clone())
    }

    pub fn state_snapshot(&self) -> FakePlayerState {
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

pub struct FakeBackend {
    created: Mutex<Vec<Arc<FakePlayer>>>,
    pub pending_failures: AtomicUsize,
}

impl FakeBackend {
    pub fn new() -> Self {
        Self {
            created: Mutex::new(Vec::new()),
            pending_failures: AtomicUsize::new(0),
        }
    }

    pub fn players(&self) -> Vec<Arc<FakePlayer>> {
        self.created.lock().unwrap().clone()
    }

    pub fn last(&self) -> Option<Arc<FakePlayer>> {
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

pub fn fake_services(
    library: frameshelf_core::models::Library,
    store: Arc<SqliteLibraryStore>,
    metadata_duration_ms: Option<i64>,
) -> Arc<LibraryServices> {
    let backend: Arc<dyn LibraryBackend> = store;
    Arc::new(LibraryServices {
        library,
        backend,
        thumbnails: Some(Arc::new(FakeThumbProvider)),
        metadata_reader: Some(Arc::new(FakeMetadataReader::new(metadata_duration_ms))),
        metadata_reader_error: None,
        fingerprinter: Some(Arc::new(FakeFingerprinter)),
        recycle_bin: Some(Arc::new(FakeRecycleBin)),
        thumbnail_loader: Some(Arc::new(FakeThumbLoader)),
        image_loader: Some(Arc::new(FakeImageLoader)),
        playback: Arc::new(MediaPlaybackCoordinator::new()),
        name_comparer: Arc::new(PortableNaturalComparer),
    })
}

// ── Fixtures & helpers ─────────────────────────────────────────────────────

pub struct Fixture {
    pub _temp: TempDir,
    pub root: PathBuf,
    pub library: frameshelf_core::models::Library,
    pub store: Arc<SqliteLibraryStore>,
    pub ids: HashMap<String, i64>,
    pub metadata_duration_ms: Option<i64>,
}

impl Fixture {
    pub fn new(name: &str) -> Self {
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
            ids: HashMap::new(),
            metadata_duration_ms: None,
        }
    }

    pub fn with_fixed_metadata_duration(name: &str, duration_ms: i64) -> Self {
        let mut fixture = Self::new(name);
        fixture.metadata_duration_ms = Some(duration_ms);
        fixture
    }

    pub fn add_file(&mut self, relative: &str, kind: MediaKind, content: &[u8]) -> i64 {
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
            file_name: file_name.clone(),
            kind,
            size_bytes: content.len() as i64,
            last_write_time: TS.to_string(),
            imported_at: TS.to_string(),
            rating: 0,
        };
        let inserted = self.store.add_media(&[record]).unwrap();
        let id = inserted[0].id;
        self.ids.insert(file_name, id);
        id
    }

    pub fn services(&self) -> Arc<LibraryServices> {
        fake_services(
            self.library.clone(),
            self.store.clone(),
            self.metadata_duration_ms,
        )
    }

    pub fn state(&self) -> AppState {
        let mut state = AppState::default();
        state
            .install_library_services_sync(self.services())
            .unwrap();
        state
    }

    pub fn state_with_backend(&self, backend: Arc<FakeBackend>) -> AppState {
        let mut state = AppState::default();
        state.app_services.playback_backend = Some(backend);
        state
            .install_library_services_sync(self.services())
            .unwrap();
        state
    }
}

pub fn runtime_with(state: AppState) -> Runtime<AppState> {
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

pub fn wait_until(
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

pub fn frame(rt: &mut Runtime<AppState>) {
    rt.frame(DT);
}

pub fn elem_text(rt: &Runtime<AppState>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .and_then(|e| e.text.or(e.label).or(e.accessible_name))
}

pub fn text_exists(rt: &Runtime<AppState>, needle: &str) -> bool {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.text)
        .any(|text| text.contains(needle))
}

pub fn key(rt: &mut Runtime<AppState>, key: Key) {
    rt.key(KeyEvent::from(key));
    rt.frame(DT);
}

pub fn key_mods(rt: &mut Runtime<AppState>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(DT);
}
