//! Thin libmpv C API wrapper: dynamic loading, player state machine and a
//! dedicated event thread using `mpv_wait_event` + `mpv_observe_property`.
//!
//! The FFI surface is intentionally small and follows the declarations in
//! `target/libmpv/include/mpv/client.h` shipped with the pinned prebuilt
//! libmpv package.

#![allow(unsafe_code)]

use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char, c_double, c_int, c_ulong, c_void};
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use frameshelf_core::{CancelToken, Result as CoreResult};

pub type MpvHandle = *mut c_void;

pub const MPV_FORMAT_NONE: c_int = 0;
pub const MPV_FORMAT_STRING: c_int = 1;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_INT64: c_int = 4;
pub const MPV_FORMAT_DOUBLE: c_int = 5;

// enum mpv_event_id (client.h:1246-1374)
const MPV_EVENT_NONE: c_int = 0;
const MPV_EVENT_SHUTDOWN: c_int = 1;
const MPV_EVENT_LOG_MESSAGE: c_int = 2;
const MPV_EVENT_START_FILE: c_int = 6;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;
const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

/// `MPV_END_FILE_REASON_EOF` / `STOP` / `ERROR` from client.h.
pub const END_FILE_REASON_EOF: c_int = 0;
pub const END_FILE_REASON_STOP: c_int = 2;
pub const END_FILE_REASON_QUIT: c_int = 3;
pub const END_FILE_REASON_ERROR: c_int = 4;

const PROP_TIME_POS: u64 = 1;
const PROP_DURATION: u64 = 2;
const PROP_PAUSE: u64 = 3;
const PROP_EOF_REACHED: u64 = 4;
const PROP_CORE_IDLE: u64 = 5;
const PROP_PAUSED_FOR_CACHE: u64 = 6;
const PROP_TRACK_LIST: u64 = 7;
const PROP_VIDEO_OUT_PARAMS: u64 = 8;

/// `struct mpv_event` (client.h:1585-1606).
#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

/// `struct mpv_event_property` (client.h:1394-1418).
#[repr(C)]
struct MpvEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

/// `struct mpv_event_end_file` (client.h:1508-1550). Only the leading fields
/// (reason + error) are read; the trailing fields are preserved for layout.
#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
    playlist_insert_id: i64,
    playlist_insert_num_entries: c_int,
}

type ClientApiVersionFn = unsafe extern "C" fn() -> c_ulong;
type ErrorStringFn = unsafe extern "C" fn(c_int) -> *const c_char;
type CreateFn = unsafe extern "C" fn() -> MpvHandle;
type InitializeFn = unsafe extern "C" fn(MpvHandle) -> c_int;
type DestroyFn = unsafe extern "C" fn(MpvHandle);
type TerminateDestroyFn = unsafe extern "C" fn(MpvHandle);
type SetOptionStringFn = unsafe extern "C" fn(MpvHandle, *const c_char, *const c_char) -> c_int;
type SetPropertyFn = unsafe extern "C" fn(MpvHandle, *const c_char, c_int, *mut c_void) -> c_int;

type GetPropertyStringFn = unsafe extern "C" fn(MpvHandle, *const c_char) -> *mut c_char;
type CommandFn = unsafe extern "C" fn(MpvHandle, *const *const c_char) -> c_int;
type RequestLogMessagesFn = unsafe extern "C" fn(MpvHandle, *const c_char) -> c_int;
type ObservePropertyFn = unsafe extern "C" fn(MpvHandle, u64, *const c_char, c_int) -> c_int;
type WaitEventFn = unsafe extern "C" fn(MpvHandle, c_double) -> *mut MpvEvent;
type WakeupFn = unsafe extern "C" fn(MpvHandle);
type FreeFn = unsafe extern "C" fn(*mut c_void);

/// Loaded `libmpv-2.dll` plus resolved function pointers.
///
/// Kept alive in an `Arc` held by every player instance, so function pointers
/// stay valid for the process lifetime.
pub struct MpvApi {
    _lib: libloading::Library,
    version: u32,
    error_string: ErrorStringFn,
    create: CreateFn,
    initialize: InitializeFn,
    destroy: DestroyFn,
    terminate_destroy: TerminateDestroyFn,
    set_option_string: SetOptionStringFn,
    set_property: SetPropertyFn,
    get_property_string: GetPropertyStringFn,
    command: CommandFn,
    request_log_messages: RequestLogMessagesFn,
    observe_property: ObservePropertyFn,
    wait_event: WaitEventFn,
    wakeup: WakeupFn,
    free: FreeFn,
}

macro_rules! load_sym {
    ($lib:expr, $name:literal, $ty:ty) => {{
        let sym = unsafe { $lib.get::<$ty>(concat!($name, "\0").as_bytes()) }
            .map_err(|e| format!("missing symbol {}: {e}", $name))?;
        *sym
    }};
}

impl MpvApi {
    /// Load `libmpv-2.dll` from an explicit path.
    pub fn load(path: &Path) -> Result<Self, String> {
        use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library as WindowsLibrary};

        // SAFETY: loading a user-supplied native library; search its own directory
        // for sibling dependency DLLs.
        let library: libloading::Library =
            unsafe { WindowsLibrary::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH) }
                .map_err(|e| format!("failed to load {}: {e}", path.display()))?
                .into();

        let client_api_version: ClientApiVersionFn =
            load_sym!(library, "mpv_client_api_version", ClientApiVersionFn);
        let error_string = load_sym!(library, "mpv_error_string", ErrorStringFn);
        let create = load_sym!(library, "mpv_create", CreateFn);
        let initialize = load_sym!(library, "mpv_initialize", InitializeFn);
        let destroy = load_sym!(library, "mpv_destroy", DestroyFn);
        let terminate_destroy = load_sym!(library, "mpv_terminate_destroy", TerminateDestroyFn);
        let set_option_string = load_sym!(library, "mpv_set_option_string", SetOptionStringFn);
        let set_property = load_sym!(library, "mpv_set_property", SetPropertyFn);
        let get_property_string =
            load_sym!(library, "mpv_get_property_string", GetPropertyStringFn);
        let command = load_sym!(library, "mpv_command", CommandFn);
        let request_log_messages =
            load_sym!(library, "mpv_request_log_messages", RequestLogMessagesFn);
        let observe_property = load_sym!(library, "mpv_observe_property", ObservePropertyFn);
        let wait_event = load_sym!(library, "mpv_wait_event", WaitEventFn);
        let wakeup = load_sym!(library, "mpv_wakeup", WakeupFn);
        let free = load_sym!(library, "mpv_free", FreeFn);

        // SAFETY: plain version query, no arguments.
        let raw_version = unsafe { client_api_version() };
        let version = raw_version as u32;

        Ok(Self {
            _lib: library,
            version,
            error_string,
            create,
            initialize,
            destroy,
            terminate_destroy,
            set_option_string,
            set_property,
            get_property_string,
            command,
            request_log_messages,
            observe_property,
            wait_event,
            wakeup,
            free,
        })
    }

    /// Locate and load the prebuilt DLL using the same lookup order as the
    /// Phase 0 spike and the dev helper script:
    /// executable directory (the DLL shipped with the package; when present it
    /// is the only DLL used and no external paths are consulted),
    /// otherwise `FRAMESHELF_LIBMPV_DLL`, `FRAMESHELF_LIBMPV`,
    /// `target/libmpv/libmpv-2.dll` relative to the working directory, and
    /// finally the repository path relative to the test executable.
    pub fn load_default() -> Result<Self, String> {
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            let bundled = dir.join("libmpv-2.dll");
            if bundled.is_file() {
                return Self::load(&bundled);
            }
        }
        let mut candidates: Vec<PathBuf> = Vec::new();
        for key in ["FRAMESHELF_LIBMPV_DLL", "FRAMESHELF_LIBMPV"] {
            if let Some(value) = std::env::var_os(key)
                && !value.is_empty()
            {
                candidates.push(PathBuf::from(value));
            }
        }
        candidates.push(PathBuf::from("target").join("libmpv").join("libmpv-2.dll"));
        if let Ok(exe) = std::env::current_exe() {
            let mut dir = exe.parent();
            for _ in 0..6 {
                let Some(current) = dir else { break };
                candidates.push(current.join("target").join("libmpv").join("libmpv-2.dll"));
                dir = current.parent();
            }
        }
        let mut errors = Vec::new();
        for candidate in candidates {
            if !candidate.is_file() {
                continue;
            }
            match Self::load(&candidate) {
                Ok(api) => return Ok(api),
                Err(error) => errors.push(error),
            }
        }
        Err(if errors.is_empty() {
            "未找到 libmpv-2.dll（可设置 FRAMESHELF_LIBMPV_DLL 或运行 scripts/fetch-libmpv.ps1）"
                .to_string()
        } else {
            errors.join("; ")
        })
    }

    /// `mpv_client_api_version()` packed as `(major << 16) | minor`.
    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn error_string(&self, rc: c_int) -> String {
        let p = unsafe { (self.error_string)(rc) };
        if p.is_null() {
            format!("mpv error {rc}")
        } else {
            let text = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
            format!("{text} ({rc})")
        }
    }
}

/// Player option baseline applied before `mpv_initialize`.
///
/// - Rendering: `vo=gpu-next` + `gpu-api=d3d11` + `hwdec=auto-safe`, embedded in `wid`.
/// - mpv OSD / input disabled; Rune owns all chrome, input and focus.
/// - Slow-disk cache baseline: ~3 s readahead (`cache=yes`, `demuxer-readahead-secs=3`,
///   `demuxer-max-bytes=64MiB`, `cache-secs=3`).
pub const OPTION_BASELINE: &[(&str, &str)] = &[
    ("vo", "gpu-next"),
    ("gpu-api", "d3d11"),
    ("hwdec", "auto-safe"),
    ("osc", "no"),
    ("osd-level", "0"),
    ("input-default-bindings", "no"),
    ("input-vo-keyboard", "no"),
    ("input-cursor", "no"),
    ("config", "no"),
    ("audio-pitch-correction", "yes"),
    ("volume-max", "100"),
    ("cache", "yes"),
    ("demuxer-readahead-secs", "3"),
    ("demuxer-max-bytes", "64MiB"),
    ("cache-secs", "3"),
    ("keep-open", "no"),
    ("idle", "yes"),
    ("terminal", "no"),
    ("input-terminal", "no"),
];

/// Properties read back after initialization by integration tests.
pub const VERIFY_OPTIONS: &[&str] = &[
    "vo",
    "gpu-api",
    "hwdec",
    "osc",
    "osd-level",
    "input-default-bindings",
    "input-vo-keyboard",
    "input-cursor",
    "audio-pitch-correction",
    "volume-max",
    "cache",
    "demuxer-readahead-secs",
    "demuxer-max-bytes",
    "cache-secs",
];

/// Observed property snapshot shared between the event thread and the UI.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerState {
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
        reason: c_int,
        eof: bool,
        error: Option<String>,
    },
    Shutdown,
}

struct Shared {
    state: Mutex<PlayerState>,
    events: Mutex<VecDeque<PlayerEvent>>,
}

impl Shared {
    fn with_state(&self, f: impl FnOnce(&mut PlayerState)) {
        if let Ok(mut state) = self.state.lock() {
            f(&mut state);
        }
    }

    fn push_event(&self, event: PlayerEvent) {
        if let Ok(mut events) = self.events.lock() {
            events.push_back(event);
        }
    }
}

/// One libmpv instance backed by a dedicated event thread.
pub struct MpvPlayer {
    api: Arc<MpvApi>,
    handle: Mutex<Option<MpvHandle>>,
    event_thread: Mutex<Option<JoinHandle<()>>>,
    stop: Arc<AtomicBool>,
    shared: Arc<Shared>,
}

// SAFETY: libmpv's client API is thread-safe for commands/properties; the
// handle is mutex-protected and only ever read by the dedicated event thread
// until that thread is joined before `mpv_terminate_destroy`.
unsafe impl Send for MpvPlayer {}
unsafe impl Sync for MpvPlayer {}

impl MpvPlayer {
    /// Create a player embedded into `wid` (the app-owned child HWND).
    pub fn new(api: Arc<MpvApi>, wid: isize) -> Result<Self, String> {
        let overrides: &[(&str, &str)] = &[];
        Self::create_with(api, Some(wid), overrides)
    }

    /// Create a headless player (null video/audio output) for tests.
    pub fn new_headless(api: Arc<MpvApi>) -> Result<Self, String> {
        Self::create_with(
            api,
            None,
            &[("vo", "null"), ("ao", "null"), ("hwdec", "no")],
        )
    }

    fn create_with(
        api: Arc<MpvApi>,
        wid: Option<isize>,
        overrides: &[(&str, &str)],
    ) -> Result<Self, String> {
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err("mpv_create returned NULL".into());
        }
        let mut initialized = false;
        let result = (|| -> Result<(), String> {
            let level = CString::new("error").unwrap();
            let rc = unsafe { (api.request_log_messages)(handle, level.as_ptr()) };
            if rc < 0 {
                return Err(format!(
                    "mpv_request_log_messages failed: {}",
                    api.error_string(rc)
                ));
            }
            for &(name, value) in OPTION_BASELINE {
                if let Some((_, override_value)) = overrides
                    .iter()
                    .find(|(override_name, _)| *override_name == name)
                {
                    set_option(api.as_ref(), handle, name, override_value)?;
                } else if wid.is_some() || !matches!(name, "vo" | "gpu-api" | "hwdec") {
                    set_option(api.as_ref(), handle, name, value)?;
                }
            }
            for &(name, value) in overrides {
                if !OPTION_BASELINE.iter().any(|(base, _)| *base == name) {
                    set_option(api.as_ref(), handle, name, value)?;
                }
            }
            if let Some(wid) = wid {
                set_option(api.as_ref(), handle, "wid", &wid.to_string())?;
            }
            let rc = unsafe { (api.initialize)(handle) };
            if rc < 0 {
                return Err(format!("mpv_initialize failed: {}", api.error_string(rc)));
            }
            initialized = true;
            Ok(())
        })();
        if let Err(error) = result {
            unsafe {
                if initialized {
                    (api.terminate_destroy)(handle);
                } else {
                    (api.destroy)(handle);
                }
            }
            return Err(error);
        }

        // Defaults matching the legacy preview (volume 80, unmuted, speed 1.0).
        let _ = set_property_double(api.as_ref(), handle, "volume", 80.0);
        let _ = set_property_double(api.as_ref(), handle, "speed", 1.0);
        let _ = set_property_flag(api.as_ref(), handle, "mute", false);

        for (id, name, format) in [
            (PROP_TIME_POS, "time-pos", MPV_FORMAT_DOUBLE),
            (PROP_DURATION, "duration", MPV_FORMAT_DOUBLE),
            (PROP_PAUSE, "pause", MPV_FORMAT_FLAG),
            (PROP_EOF_REACHED, "eof-reached", MPV_FORMAT_FLAG),
            (PROP_CORE_IDLE, "core-idle", MPV_FORMAT_FLAG),
            (PROP_PAUSED_FOR_CACHE, "paused-for-cache", MPV_FORMAT_FLAG),
            (PROP_TRACK_LIST, "track-list", MPV_FORMAT_NONE),
            (PROP_VIDEO_OUT_PARAMS, "video-out-params", MPV_FORMAT_NONE),
        ] {
            let cname = CString::new(name).unwrap();
            let rc = unsafe { (api.observe_property)(handle, id, cname.as_ptr(), format) };
            if rc < 0 {
                let _ = rc;
            }
        }

        let shared = Arc::new(Shared {
            state: Mutex::new(PlayerState::default()),
            events: Mutex::new(VecDeque::new()),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let thread_shared = Arc::clone(&shared);
        let thread_stop = Arc::clone(&stop);
        let thread_api = Arc::clone(&api);
        let handle_addr = handle as usize;
        let event_thread = thread::Builder::new()
            .name("frameshelf-mpv-events".to_string())
            .spawn(move || {
                event_loop(
                    thread_api,
                    handle_addr as MpvHandle,
                    thread_shared,
                    thread_stop,
                );
            })
            .map_err(|error| {
                // Failed to spawn the event thread: tear down the player cleanly.
                unsafe { (api.terminate_destroy)(handle) };
                format!("无法启动 mpv 事件线程: {error}")
            })?;

        Ok(Self {
            api,
            handle: Mutex::new(Some(handle)),
            event_thread: Mutex::new(Some(event_thread)),
            stop,
            shared,
        })
    }

    pub fn snapshot(&self) -> PlayerState {
        self.shared
            .state
            .lock()
            .map(|state| state.clone())
            .unwrap_or_default()
    }

    pub fn take_events(&self) -> Vec<PlayerEvent> {
        self.shared
            .events
            .lock()
            .map(|mut events| events.drain(..).collect())
            .unwrap_or_default()
    }

    fn with_handle<T>(
        &self,
        f: impl FnOnce(&MpvApi, MpvHandle) -> Result<T, String>,
    ) -> Result<T, String> {
        let guard = self
            .handle
            .lock()
            .map_err(|_| "mpv handle lock poisoned".to_string())?;
        let Some(handle) = *guard else {
            return Err("播放器已销毁".to_string());
        };
        f(self.api.as_ref(), handle)
    }

    pub fn loadfile(&self, path: &str) -> Result<(), String> {
        self.shared.with_state(|state| {
            state.error = None;
            state.eof_reached = Some(false);
            state.time_pos = None;
            state.duration = None;
            state.loaded = false;
        });
        self.with_handle(|api, handle| command(api, handle, &["loadfile", path, "replace"]))
    }

    pub fn stop(&self) -> Result<(), String> {
        self.with_handle(|api, handle| command(api, handle, &["stop"]))
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.with_handle(|api, handle| set_property_flag(api, handle, "pause", paused))
    }

    pub fn set_speed(&self, speed: f64) -> Result<(), String> {
        self.with_handle(|api, handle| set_property_double(api, handle, "speed", speed))
    }

    pub fn set_volume(&self, volume: i32) -> Result<(), String> {
        self.with_handle(|api, handle| {
            set_property_double(api, handle, "volume", f64::from(volume))
        })
    }

    pub fn set_mute(&self, muted: bool) -> Result<(), String> {
        self.with_handle(|api, handle| set_property_flag(api, handle, "mute", muted))
    }

    pub fn seek_exact(&self, seconds: f64) -> Result<(), String> {
        let target = format!("{seconds:.3}");
        self.with_handle(|api, handle| command(api, handle, &["seek", &target, "absolute+exact"]))
    }

    /// Save the currently displayed video frame (the exact playback frame) to
    /// `destination` as a JPEG image. The filename extension chooses the format,
    /// so callers should use a `.jpg` path.
    pub fn screenshot_to_file(&self, destination: &Path) -> Result<(), String> {
        let destination_text = destination.to_string_lossy().into_owned();
        let _ = fs::remove_file(destination);
        self.with_handle(|api, handle| {
            command(
                api,
                handle,
                &["screenshot-to-file", &destination_text, "video"],
            )
        })?;

        // `screenshot-to-file` can complete asynchronously on the video output
        // thread; wait briefly for the file to appear and become non-empty.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if fs::metadata(destination)
                .map(|metadata| metadata.is_file() && metadata.len() > 0)
                .unwrap_or(false)
            {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err("截取当前画面超时".to_string());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn get_property_string(&self, name: &str) -> Option<String> {
        self.with_handle(|api, handle| {
            let n = CString::new(name).map_err(|_| "property name contains NUL".to_string())?;
            let p = unsafe { (api.get_property_string)(handle, n.as_ptr()) };
            if p.is_null() {
                return Ok(None);
            }
            let text = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
            unsafe { (api.free)(p.cast::<c_void>()) };
            Ok(Some(text))
        })
        .ok()
        .flatten()
    }

    /// Stop the event thread, destroy the mpv core and release the file handle.
    pub fn destroy(&self) {
        let handle = self.handle.lock().ok().and_then(|mut guard| guard.take());
        let Some(handle) = handle else {
            return;
        };
        self.stop.store(true, Ordering::Release);
        unsafe { (self.api.wakeup)(handle) };
        let join = self
            .event_thread
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        if let Some(join) = join {
            let _ = join.join();
        }
        // SAFETY: the event thread has joined and no other call can obtain the
        // handle (it was removed from the mutex above).
        unsafe { (self.api.terminate_destroy)(handle) };
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn event_loop(api: Arc<MpvApi>, handle: MpvHandle, shared: Arc<Shared>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Acquire) {
        let ev_ptr = unsafe { (api.wait_event)(handle, 0.1) };
        if ev_ptr.is_null() {
            continue;
        }
        // SAFETY: the event pointer stays valid until the next wait_event call.
        let event = unsafe { &*ev_ptr };
        match event.event_id {
            MPV_EVENT_NONE => {}
            MPV_EVENT_PROPERTY_CHANGE => {
                if event.data.is_null() {
                    continue;
                }
                // SAFETY: data points to mpv_event_property for this event id.
                let prop = unsafe { &*(event.data as *const MpvEventProperty) };
                apply_property(&shared, event.reply_userdata, prop);
            }
            MPV_EVENT_START_FILE => {
                shared.with_state(|state| {
                    state.loaded = false;
                    state.error = None;
                    state.eof_reached = Some(false);
                });
            }
            MPV_EVENT_FILE_LOADED => {
                shared.with_state(|state| {
                    state.loaded = true;
                    state.error = None;
                });
                shared.push_event(PlayerEvent::FileLoaded);
            }
            MPV_EVENT_END_FILE => {
                let (reason, error_code) = if event.data.is_null() {
                    (-1, 0)
                } else {
                    // SAFETY: data points to mpv_event_end_file for this event id.
                    let end = unsafe { &*(event.data as *const MpvEventEndFile) };
                    (end.reason, end.error)
                };
                let eof = reason == END_FILE_REASON_EOF;
                let error = if reason == END_FILE_REASON_ERROR || error_code != 0 {
                    Some(api.error_string(error_code))
                } else {
                    None
                };
                shared.with_state(|state| {
                    state.loaded = false;
                    state.core_idle = Some(true);
                    if eof {
                        state.eof_reached = Some(true);
                    }
                    if let Some(error) = &error {
                        state.error = Some(error.clone());
                    }
                });
                shared.push_event(PlayerEvent::EndFile { reason, eof, error });
            }
            MPV_EVENT_SHUTDOWN => {
                shared.push_event(PlayerEvent::Shutdown);
                break;
            }
            MPV_EVENT_LOG_MESSAGE => {}
            _ => {}
        }
    }
}

fn apply_property(shared: &Shared, id: u64, prop: &MpvEventProperty) {
    let name = if prop.name.is_null() {
        ""
    } else {
        // SAFETY: property names are static NUL-terminated strings in libmpv.
        unsafe { CStr::from_ptr(prop.name) }.to_str().unwrap_or("")
    };
    let id = if id != 0 {
        id
    } else {
        match name {
            "time-pos" => PROP_TIME_POS,
            "duration" => PROP_DURATION,
            "pause" => PROP_PAUSE,
            "eof-reached" => PROP_EOF_REACHED,
            "core-idle" => PROP_CORE_IDLE,
            "paused-for-cache" => PROP_PAUSED_FOR_CACHE,
            "track-list" => PROP_TRACK_LIST,
            "video-out-params" => PROP_VIDEO_OUT_PARAMS,
            _ => 0,
        }
    };
    shared.with_state(|state| match id {
        PROP_TIME_POS => {
            state.time_pos = property_double(prop);
        }
        PROP_DURATION => {
            state.duration = property_double(prop);
        }
        PROP_PAUSE => {
            state.paused = property_flag(prop);
        }
        PROP_EOF_REACHED => {
            state.eof_reached = property_flag(prop);
        }
        PROP_CORE_IDLE => {
            state.core_idle = property_flag(prop);
        }
        PROP_PAUSED_FOR_CACHE => {
            state.paused_for_cache = property_flag(prop);
        }
        // track-list / video-out-params are observed with MPV_FORMAT_NONE
        // purely as low-level change notifications; no value is stored.
        _ => {}
    });
}

fn property_double(prop: &MpvEventProperty) -> Option<f64> {
    if prop.format != MPV_FORMAT_DOUBLE || prop.data.is_null() {
        return None;
    }
    // SAFETY: format == MPV_FORMAT_DOUBLE means data points to a C double.
    Some(unsafe { *(prop.data as *const f64) })
}

fn property_flag(prop: &MpvEventProperty) -> Option<bool> {
    if prop.format != MPV_FORMAT_FLAG || prop.data.is_null() {
        return None;
    }
    // SAFETY: format == MPV_FORMAT_FLAG means data points to a C int.
    Some(unsafe { *(prop.data as *const c_int) } != 0)
}

fn set_option(api: &MpvApi, handle: MpvHandle, name: &str, value: &str) -> Result<(), String> {
    let n = CString::new(name).map_err(|_| "option name contains NUL".to_string())?;
    let v = CString::new(value).map_err(|_| "option value contains NUL".to_string())?;
    let rc = unsafe { (api.set_option_string)(handle, n.as_ptr(), v.as_ptr()) };
    if rc < 0 {
        Err(format!(
            "set_option {name}={value} failed: {}",
            api.error_string(rc)
        ))
    } else {
        Ok(())
    }
}

fn set_property_double(
    api: &MpvApi,
    handle: MpvHandle,
    name: &str,
    value: f64,
) -> Result<(), String> {
    let n = CString::new(name).map_err(|_| "property name contains NUL".to_string())?;
    let mut v = value;
    let rc = unsafe {
        (api.set_property)(
            handle,
            n.as_ptr(),
            MPV_FORMAT_DOUBLE,
            (&mut v as *mut f64).cast::<c_void>(),
        )
    };
    if rc < 0 {
        Err(api.error_string(rc))
    } else {
        Ok(())
    }
}

fn set_property_flag(api: &MpvApi, handle: MpvHandle, name: &str, on: bool) -> Result<(), String> {
    let n = CString::new(name).map_err(|_| "property name contains NUL".to_string())?;
    let mut v: c_int = if on { 1 } else { 0 };
    let rc = unsafe {
        (api.set_property)(
            handle,
            n.as_ptr(),
            MPV_FORMAT_FLAG,
            (&mut v as *mut c_int).cast::<c_void>(),
        )
    };
    if rc < 0 {
        Err(api.error_string(rc))
    } else {
        Ok(())
    }
}

fn command(api: &MpvApi, handle: MpvHandle, args: &[&str]) -> Result<(), String> {
    let owned: Vec<CString> = args
        .iter()
        .map(|arg| CString::new(*arg).map_err(|_| format!("argument contains NUL: {arg:?}")))
        .collect::<Result<_, _>>()?;
    let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
    ptrs.push(ptr::null());
    let rc = unsafe { (api.command)(handle, ptrs.as_ptr()) };
    if rc < 0 {
        Err(api.error_string(rc))
    } else {
        Ok(())
    }
}

/// Read a numeric option back as a string (used by verification tests).
pub fn read_option(player: &MpvPlayer, name: &str) -> Option<String> {
    player.get_property_string(&format!("options/{name}"))
}

/// Scale filter matching the legacy thumbnail box: fit into 480×480 without upscaling.
const THUMBNAIL_SCALE_FILTER: &str =
    "scale=w=[min(480,iw)]:h=[min(480,ih)]:force_original_aspect_ratio=decrease";

/// Capture one video frame into an image file under `output_dir` using mpv's `image` VO.
///
/// The mpv instance is headless (`vo=image`, `ao=null`, audio disabled) and configured to
/// seek to `seek_seconds` and output exactly one JPEG frame at JPEG quality 85, scaled into
/// the 480×480 thumbnail box. Returns `Ok(true)` when mpv finished the file without error;
/// the caller checks the produced file in `output_dir`. Returns `Ok(false)` when the
/// instance cannot be configured/initialized, loadfile fails, or playback ends with an
/// error or the timeout expires. Cancellation returns [`Error::Cancelled`].
pub(crate) fn capture_frame_to_image_dir(
    api: &MpvApi,
    source: &Path,
    output_dir: &Path,
    seek_seconds: f64,
    timeout: Duration,
    cancel: &CancelToken,
) -> CoreResult<bool> {
    cancel.check()?;

    let handle = unsafe { (api.create)() };
    if handle.is_null() {
        return Ok(false);
    }

    let mut initialized = false;
    let outcome = (|| -> CoreResult<bool> {
        let output_dir = output_dir.to_string_lossy().into_owned();
        let seek = format!("{seek_seconds:.3}");
        let options = [
            ("config", "no"),
            ("terminal", "no"),
            ("input-terminal", "no"),
            ("osc", "no"),
            ("osd-level", "0"),
            ("ao", "null"),
            ("audio", "no"),
            ("vo", "image"),
            ("vo-image-outdir", output_dir.as_str()),
            ("vo-image-format", "jpg"),
            ("vo-image-jpeg-quality", "85"),
            ("vf", THUMBNAIL_SCALE_FILTER),
            ("hwdec", "no"),
            ("start", seek.as_str()),
            ("frames", "1"),
        ];
        for (name, value) in options {
            if set_option(api, handle, name, value).is_err() {
                return Ok(false);
            }
        }

        let rc = unsafe { (api.initialize)(handle) };
        if rc < 0 {
            return Ok(false);
        }
        initialized = true;

        let source_text = source.to_string_lossy();
        if command(api, handle, &["loadfile", &source_text, "replace"]).is_err() {
            return Ok(false);
        }

        let deadline = Instant::now() + timeout;
        loop {
            cancel.check()?;

            let event_ptr = unsafe { (api.wait_event)(handle, 0.02) };
            if !event_ptr.is_null() {
                // SAFETY: the event pointer stays valid until the next wait_event call.
                let event = unsafe { &*event_ptr };
                match event.event_id {
                    MPV_EVENT_END_FILE => {
                        let succeeded = if event.data.is_null() {
                            true
                        } else {
                            // SAFETY: data points to mpv_event_end_file for this event id.
                            let end = unsafe { &*(event.data as *const MpvEventEndFile) };
                            end.reason == END_FILE_REASON_EOF && end.error == 0
                        };
                        return Ok(succeeded);
                    }
                    MPV_EVENT_SHUTDOWN => return Ok(false),
                    _ => {}
                }
            }

            if Instant::now() >= deadline {
                return Ok(false);
            }
        }
    })();

    // SAFETY: the handle is still owned here; the local event loop has stopped.
    unsafe {
        if initialized {
            (api.terminate_destroy)(handle);
        } else {
            (api.destroy)(handle);
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api_or_skip() -> Option<Arc<MpvApi>> {
        match MpvApi::load_default() {
            Ok(api) => Some(Arc::new(api)),
            Err(error) => {
                eprintln!("skipping libmpv test: {error}");
                None
            }
        }
    }

    fn wait_for(
        player: &MpvPlayer,
        timeout: Duration,
        mut check: impl FnMut(&PlayerState) -> bool,
    ) {
        let deadline = Instant::now() + timeout;
        loop {
            if check(&player.snapshot()) {
                return;
            }
            if Instant::now() >= deadline {
                panic!(
                    "timed out waiting for player state: {:?}",
                    player.snapshot()
                );
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn baseline_options_are_pinned() {
        assert_eq!(OPTION_BASELINE.len(), 19);
        assert!(OPTION_BASELINE.contains(&("vo", "gpu-next")));
        assert!(OPTION_BASELINE.contains(&("gpu-api", "d3d11")));
        assert!(OPTION_BASELINE.contains(&("hwdec", "auto-safe")));
        assert!(OPTION_BASELINE.contains(&("osc", "no")));
        assert!(OPTION_BASELINE.contains(&("audio-pitch-correction", "yes")));
        assert!(OPTION_BASELINE.contains(&("cache", "yes")));
        assert!(OPTION_BASELINE.contains(&("cache-secs", "3")));
        assert!(OPTION_BASELINE.contains(&("demuxer-readahead-secs", "3")));
        assert!(OPTION_BASELINE.contains(&("demuxer-max-bytes", "64MiB")));
    }

    #[test]
    fn loads_api_and_reports_version_when_dll_is_available() {
        let Some(api) = api_or_skip() else {
            return;
        };
        let version = api.version();
        assert!(version >> 16 >= 2, "client api version {version:#x}");
        let player = MpvPlayer::new_headless(api.clone()).unwrap();
        assert_eq!(
            player.get_property_string("volume").as_deref(),
            Some("80.000000")
        );
        assert_eq!(
            read_option(&player, "audio-pitch-correction").as_deref(),
            Some("yes")
        );
        assert_eq!(
            read_option(&player, "volume-max").as_deref(),
            Some("100.000000")
        );
        player.destroy();
        // Destroy is idempotent.
        player.destroy();
    }

    #[test]
    fn observes_properties_and_plays_seeks_speeds_and_stops() {
        let Some(api) = api_or_skip() else {
            return;
        };
        let clip = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests")
            .join("fixtures")
            .join("legacy-library")
            .join("视频")
            .join("clip.mp4");
        if !clip.is_file() {
            eprintln!("skipping playback test: missing fixture {}", clip.display());
            return;
        }
        let player = MpvPlayer::new_headless(api).unwrap();
        player.loadfile(&clip.to_string_lossy()).unwrap();
        wait_for(&player, Duration::from_secs(8), |state| {
            state.loaded && state.duration.is_some_and(|d| d > 1.0)
        });
        wait_for(&player, Duration::from_secs(4), |state| {
            state.time_pos.is_some_and(|t| t > 0.1)
        });
        assert!(player.snapshot().paused == Some(false));
        player.set_paused(true).unwrap();
        wait_for(&player, Duration::from_secs(3), |state| {
            state.paused == Some(true)
        });
        player.seek_exact(1.0).unwrap();
        wait_for(&player, Duration::from_secs(3), |state| {
            state.time_pos.is_some_and(|t| (t - 1.0).abs() < 0.35)
        });
        player.set_speed(1.5).unwrap();
        player.set_volume(55).unwrap();
        player.set_mute(true).unwrap();
        assert!(
            player
                .take_events()
                .iter()
                .any(|e| matches!(e, PlayerEvent::FileLoaded))
        );
        player.stop().unwrap();
        wait_for(&player, Duration::from_secs(3), |state| {
            state.core_idle == Some(true) && !state.loaded
        });
        player.destroy();
    }
}
