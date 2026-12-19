//! Minimal hand-written libmpv client API FFI, loaded dynamically with `libloading`.
//!
//! Every signature and struct layout below was checked against mpv v0.42.0
//! `include/mpv/client.h` (lines noted in `docs/spikes/mpv-native-view.md`).
//! Only the entry points needed by this spike are declared.

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_double, c_int, c_ulong, c_void};
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::ptr;
use std::rc::Rc;

pub type MpvHandle = *mut c_void;

pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_DOUBLE: c_int = 5;

// enum mpv_event_id (client.h:1246-1374)
const MPV_EVENT_NONE: c_int = 0;
const MPV_EVENT_SHUTDOWN: c_int = 1;
const MPV_EVENT_LOG_MESSAGE: c_int = 2;
const MPV_EVENT_START_FILE: c_int = 6;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;
const MPV_EVENT_SEEK: c_int = 20;
const MPV_EVENT_PLAYBACK_RESTART: c_int = 21;
const MPV_EVENT_QUEUE_OVERFLOW: c_int = 24;

/// `struct mpv_event` (client.h:1585-1606): `event_id` and `error` are C enums (int),
/// then `uint64_t reply_userdata`, then `void *data`.
#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

/// `struct mpv_event_log_message` (client.h:1438-1462).
#[repr(C)]
struct MpvEventLogMessage {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

type ClientApiVersionFn = unsafe extern "C" fn() -> c_ulong;
type ErrorStringFn = unsafe extern "C" fn(c_int) -> *const c_char;
type CreateFn = unsafe extern "C" fn() -> MpvHandle;
type InitializeFn = unsafe extern "C" fn(MpvHandle) -> c_int;
type DestroyFn = unsafe extern "C" fn(MpvHandle);
type TerminateDestroyFn = unsafe extern "C" fn(MpvHandle);
type SetOptionStringFn = unsafe extern "C" fn(MpvHandle, *const c_char, *const c_char) -> c_int;
type SetPropertyFn = unsafe extern "C" fn(MpvHandle, *const c_char, c_int, *mut c_void) -> c_int;
type GetPropertyFn = unsafe extern "C" fn(MpvHandle, *const c_char, c_int, *mut c_void) -> c_int;
type GetPropertyStringFn = unsafe extern "C" fn(MpvHandle, *const c_char) -> *mut c_char;
type CommandFn = unsafe extern "C" fn(MpvHandle, *const *const c_char) -> c_int;
type RequestLogMessagesFn = unsafe extern "C" fn(MpvHandle, *const c_char) -> c_int;
type WaitEventFn = unsafe extern "C" fn(MpvHandle, c_double) -> *mut MpvEvent;
type FreeFn = unsafe extern "C" fn(*mut c_void);

/// Loaded `libmpv-2.dll` plus resolved function pointers.
///
/// Kept alive in an `Rc` held by every `Mpv` instance, so function pointers stay valid
/// for the process lifetime (the library is never unloaded while handles exist).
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
    get_property: GetPropertyFn,
    get_property_string: GetPropertyStringFn,
    command: CommandFn,
    request_log_messages: RequestLogMessagesFn,
    wait_event: WaitEventFn,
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
    pub fn load(path: &Path) -> Result<Self, String> {
        use libloading::os::windows::{Library as WindowsLibrary, LOAD_WITH_ALTERED_SEARCH_PATH};

        // SAFETY: loading a user-supplied native library; search its own directory for
        // sibling dependency DLLs (matches the MediaInfo spike's approach).
        let library: libloading::Library = unsafe {
            WindowsLibrary::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH)
        }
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
        let get_property = load_sym!(library, "mpv_get_property", GetPropertyFn);
        let get_property_string =
            load_sym!(library, "mpv_get_property_string", GetPropertyStringFn);
        let command = load_sym!(library, "mpv_command", CommandFn);
        let request_log_messages =
            load_sym!(library, "mpv_request_log_messages", RequestLogMessagesFn);
        let wait_event = load_sym!(library, "mpv_wait_event", WaitEventFn);
        let free = load_sym!(library, "mpv_free", FreeFn);

        // SAFETY: plain version query, no arguments.
        let raw_version = unsafe { client_api_version() };
        let version = raw_version as u32;
        eprintln!(
            "libmpv client API version {}.{}",
            version >> 16,
            version & 0xffff
        );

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
            get_property,
            get_property_string,
            command,
            request_log_messages,
            wait_event,
            free,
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

/// Player option baseline applied with `mpv_set_option_string` before `mpv_initialize`.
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

/// Properties read back after initialization to prove the baseline took effect.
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
    "wid",
];

pub struct Mpv {
    api: Rc<MpvApi>,
    handle: MpvHandle,
    pub wid: isize,
    log: RefCell<BufWriter<File>>,
    initialized: bool,
}

impl Mpv {
    /// `mpv_create` -> request verbose logs -> set options (including `wid`) -> `mpv_initialize`.
    pub fn create(api: Rc<MpvApi>, wid: isize, log_path: &Path) -> Result<Self, String> {
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err("mpv_create returned NULL".into());
        }

        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)
            .map_err(|e| format!("open log {}: {e}", log_path.display()))?;
        let mut log = BufWriter::new(file);
        let _ = writeln!(
            log,
            "=== mpv_create handle={handle:p} wid=0x{wid:x} ({wid}) ==="
        );
        let _ = log.flush();

        let mut mpv = Self {
            api,
            handle,
            wid,
            log: RefCell::new(log),
            initialized: false,
        };

        // Verbose log capture through MPV_EVENT_LOG_MESSAGE (drained on the UI thread).
        let level = CString::new("v").unwrap();
        let rc = unsafe { (mpv.api.request_log_messages)(handle, level.as_ptr()) };
        if rc < 0 {
            mpv.log_line(&format!(
                "request_log_messages(v) failed: {}",
                mpv.api.error_string(rc)
            ));
        }

        for &(name, value) in OPTION_BASELINE {
            if let Err(err) = mpv.set_option_string(name, value) {
                let msg = format!("set_option {name}={value} failed: {err}");
                mpv.log_line(&msg);
                mpv.cleanup_uninitialized();
                return Err(msg);
            }
            mpv.log_line(&format!("option {name}={value}"));
        }
        if let Err(err) = mpv.set_option_string("wid", &wid.to_string()) {
            let msg = format!("set_option wid={wid} failed: {err}");
            mpv.log_line(&msg);
            mpv.cleanup_uninitialized();
            return Err(msg);
        }
        mpv.log_line(&format!("option wid={wid} (0x{wid:x})"));

        let rc = unsafe { (mpv.api.initialize)(handle) };
        if rc < 0 {
            let msg = format!("mpv_initialize failed: {}", mpv.api.error_string(rc));
            mpv.log_line(&msg);
            mpv.cleanup_uninitialized();
            return Err(msg);
        }
        mpv.initialized = true;
        mpv.log_line("mpv_initialize ok");

        // Defaults matching the legacy preview (volume 80, unmuted, speed 1.0).
        if let Err(err) = mpv.set_property_double("volume", 80.0) {
            mpv.log_line(&format!("set volume=80 failed: {err}"));
        }
        mpv.drain_events();
        Ok(mpv)
    }

    fn cleanup_uninitialized(&mut self) {
        if !self.handle.is_null() {
            if self.initialized {
                unsafe { (self.api.terminate_destroy)(self.handle) };
            } else {
                unsafe { (self.api.destroy)(self.handle) };
            }
            self.handle = ptr::null_mut();
        }
    }

    fn log_line(&self, line: &str) {
        let mut log = self.log.borrow_mut();
        let _ = writeln!(log, "{line}");
        let _ = log.flush();
    }

    fn cname(name: &str) -> CString {
        CString::new(name).expect("property/option name has no NUL")
    }

    pub fn set_option_string(&self, name: &str, value: &str) -> Result<(), String> {
        let n = Self::cname(name);
        let v = CString::new(value).map_err(|_| "value contains NUL".to_string())?;
        let rc = unsafe { (self.api.set_option_string)(self.handle, n.as_ptr(), v.as_ptr()) };
        if rc < 0 {
            Err(self.api.error_string(rc))
        } else {
            Ok(())
        }
    }

    pub fn set_property_double(&self, name: &str, value: f64) -> Result<(), String> {
        let n = Self::cname(name);
        let mut v = value;
        let rc = unsafe {
            (self.api.set_property)(
                self.handle,
                n.as_ptr(),
                MPV_FORMAT_DOUBLE,
                (&mut v as *mut f64).cast::<c_void>(),
            )
        };
        if rc < 0 {
            Err(self.api.error_string(rc))
        } else {
            Ok(())
        }
    }

    pub fn set_property_flag(&self, name: &str, on: bool) -> Result<(), String> {
        let n = Self::cname(name);
        let mut v: c_int = if on { 1 } else { 0 };
        let rc = unsafe {
            (self.api.set_property)(
                self.handle,
                n.as_ptr(),
                MPV_FORMAT_FLAG,
                (&mut v as *mut c_int).cast::<c_void>(),
            )
        };
        if rc < 0 {
            Err(self.api.error_string(rc))
        } else {
            Ok(())
        }
    }

    pub fn get_property_string(&self, name: &str) -> Option<String> {
        if self.handle.is_null() {
            return None;
        }
        let n = Self::cname(name);
        let p = unsafe { (self.api.get_property_string)(self.handle, n.as_ptr()) };
        if p.is_null() {
            return None;
        }
        let text = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        unsafe { (self.api.free)(p.cast::<c_void>()) };
        Some(text)
    }

    pub fn get_property_double(&self, name: &str) -> Option<f64> {
        if self.handle.is_null() {
            return None;
        }
        let n = Self::cname(name);
        let mut v = 0.0f64;
        let rc = unsafe {
            (self.api.get_property)(
                self.handle,
                n.as_ptr(),
                MPV_FORMAT_DOUBLE,
                (&mut v as *mut f64).cast::<c_void>(),
            )
        };
        (rc >= 0).then_some(v)
    }

    pub fn get_property_flag(&self, name: &str) -> Option<bool> {
        if self.handle.is_null() {
            return None;
        }
        let n = Self::cname(name);
        let mut v: c_int = 0;
        let rc = unsafe {
            (self.api.get_property)(
                self.handle,
                n.as_ptr(),
                MPV_FORMAT_FLAG,
                (&mut v as *mut c_int).cast::<c_void>(),
            )
        };
        (rc >= 0).then_some(v != 0)
    }

    /// `mpv_command` with a NULL-terminated array of UTF-8 strings.
    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        if self.handle.is_null() {
            return Err("player already destroyed".into());
        }
        let owned: Vec<CString> = args
            .iter()
            .map(|a| CString::new(*a).map_err(|_| format!("argument contains NUL: {a:?}")))
            .collect::<Result<_, _>>()?;
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(ptr::null());
        let rc = unsafe { (self.api.command)(self.handle, ptrs.as_ptr()) };
        if rc < 0 {
            Err(self.api.error_string(rc))
        } else {
            Ok(())
        }
    }

    pub fn loadfile(&self, path: &str) -> Result<(), String> {
        self.command(&["loadfile", path, "replace"])
    }

    pub fn stop(&self) -> Result<(), String> {
        self.command(&["stop"])
    }

    pub fn seek_absolute_exact(&self, seconds: f64) -> Result<(), String> {
        let target = format!("{seconds:.3}");
        self.command(&["seek", &target, "absolute+exact"])
    }

    /// Drain queued mpv events (non-blocking, timeout 0) and append log lines to the player log.
    /// Returns the number of events consumed.
    pub fn drain_events(&self) -> usize {
        if self.handle.is_null() {
            return 0;
        }
        let mut count = 0usize;
        let mut log = self.log.borrow_mut();
        loop {
            let ev_ptr = unsafe { (self.api.wait_event)(self.handle, 0.0) };
            if ev_ptr.is_null() {
                break;
            }
            // SAFETY: mpv_wait_event never returns NULL and the event is valid until the next call.
            let ev = unsafe { &*ev_ptr };
            if ev.event_id == MPV_EVENT_NONE {
                break;
            }
            match ev.event_id {
                MPV_EVENT_LOG_MESSAGE => {
                    if !ev.data.is_null() {
                        // SAFETY: data points to mpv_event_log_message for this event id.
                        let msg = unsafe { &*(ev.data as *const MpvEventLogMessage) };
                        let prefix = cstr_or_empty(msg.prefix);
                        let level = cstr_or_empty(msg.level);
                        let text = cstr_or_empty(msg.text);
                        let _ = writeln!(
                            log,
                            "[{level}] {prefix}: {}",
                            text.trim_end_matches(['\r', '\n'])
                        );
                    }
                }
                MPV_EVENT_SHUTDOWN => {
                    let _ = writeln!(log, "[event] shutdown");
                }
                MPV_EVENT_START_FILE => {
                    let _ = writeln!(log, "[event] start-file");
                }
                MPV_EVENT_END_FILE => {
                    let _ = writeln!(log, "[event] end-file error={} reason={}", ev.error, {
                        if ev.data.is_null() {
                            -1
                        } else {
                            // mpv_event_end_file.reason is the first int field.
                            unsafe { *(ev.data as *const c_int) }
                        }
                    });
                }
                MPV_EVENT_FILE_LOADED => {
                    let _ = writeln!(log, "[event] file-loaded");
                }
                MPV_EVENT_SEEK => {
                    let _ = writeln!(log, "[event] seek");
                }
                MPV_EVENT_PLAYBACK_RESTART => {
                    let _ = writeln!(log, "[event] playback-restart");
                }
                MPV_EVENT_QUEUE_OVERFLOW => {
                    let _ = writeln!(log, "[event] queue-overflow");
                }
                other => {
                    let _ = writeln!(log, "[event] id={other} error={}", ev.error);
                }
            }
            count += 1;
            if count >= 4000 {
                let _ = writeln!(log, "[event] (drain limit reached this tick)");
                break;
            }
        }
        let _ = log.flush();
        count
    }

    /// `mpv_terminate_destroy` (blocks until the player core is destroyed). Idempotent.
    pub fn terminate_destroy(&mut self) {
        if self.handle.is_null() {
            return;
        }
        self.drain_events();
        self.log_line(&format!(
            "=== mpv_terminate_destroy begin handle={:p} ===",
            self.handle
        ));
        let handle = self.handle;
        self.handle = ptr::null_mut();
        unsafe { (self.api.terminate_destroy)(handle) };
        self.log_line("=== mpv_terminate_destroy returned ===");
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        self.terminate_destroy();
    }
}

fn cstr_or_empty(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
    }
}
