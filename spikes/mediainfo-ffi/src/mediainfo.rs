//! Thin dynamic binding to the MediaInfo C API (`libmediainfo.dll`).
//!
//! Only the handful of entry points needed for metadata extraction are bound:
//! `New`, `Delete`, `Open`, `Close`, `Get`, `Option`, `Inform`, `Count_Get`,
//! `State_Get`. The C API uses UTF-16 (`wchar_t`) strings on Windows.

use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use libloading::Library;

// MediaInfo_stream_C
pub const STREAM_GENERAL: u32 = 0;
pub const STREAM_VIDEO: u32 = 1;
pub const STREAM_AUDIO: u32 = 2;
pub const STREAM_IMAGE: u32 = 5;

// MediaInfo_info_C
pub const INFO_NAME: u32 = 0;
pub const INFO_TEXT: u32 = 1;
pub const INFO_MEASURE: u32 = 2;

type NewFn = unsafe extern "system" fn() -> *mut c_void;
type DeleteFn = unsafe extern "system" fn(*mut c_void);
type OpenFn = unsafe extern "system" fn(*mut c_void, *const u16) -> usize;
type CloseFn = unsafe extern "system" fn(*mut c_void);
type InformFn = unsafe extern "system" fn(*mut c_void, usize) -> *const u16;
type GetFn = unsafe extern "system" fn(*mut c_void, u32, usize, *const u16, u32, u32) -> *const u16;
type OptionFn = unsafe extern "system" fn(*mut c_void, *const u16, *const u16) -> *const u16;
type StateGetFn = unsafe extern "system" fn(*mut c_void) -> usize;
type CountGetFn = unsafe extern "system" fn(*mut c_void, u32, usize) -> usize;

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

/// Copy a NUL-terminated UTF-16 string returned by the library.
///
/// The pointer is owned by MediaInfo and only valid until the next call on the
/// same handle, so the result is copied into an owned `String` immediately.
unsafe fn from_wide_ptr(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    // SAFETY: MediaInfo guarantees a NUL-terminated wchar_t string.
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

/// The loaded library and its resolved function pointers.
pub struct MediaInfoLib {
    _library: Library,
    new: NewFn,
    delete: DeleteFn,
    open: OpenFn,
    close: CloseFn,
    inform: InformFn,
    get: GetFn,
    option: OptionFn,
    state_get: StateGetFn,
    count_get: CountGetFn,
}

impl MediaInfoLib {
    /// Load `libmediainfo.dll` from `path`.
    ///
    /// `libloading::Library::new` calls `LoadLibraryExW(path, NULL, 0)`, which
    /// fails with `ERROR_MOD_NOT_FOUND` (126) for an absolute path whenever
    /// `libmediainfo.dll` has sibling dependency DLLs (libcurl / OpenSSL / ...)
    /// in its directory. `LOAD_WITH_ALTERED_SEARCH_PATH` makes Windows search
    /// the DLL's own directory for its dependencies.
    pub fn load(path: &Path) -> Result<Self, String> {
        use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library as WindowsLibrary};

        // SAFETY: loading a user-supplied native library is inherently unsafe;
        // this is the documented entry point for the spike.
        let library: Library =
            unsafe { WindowsLibrary::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH) }
                .map_err(|e| format!("failed to load {}: {e}", path.display()))?
                .into();

        // SAFETY: each symbol is looked up with its documented C signature.
        unsafe {
            let new = *library
                .get::<NewFn>(b"MediaInfo_New\0")
                .map_err(|e| format!("MediaInfo_New missing: {e}"))?;
            let delete = *library
                .get::<DeleteFn>(b"MediaInfo_Delete\0")
                .map_err(|e| format!("MediaInfo_Delete missing: {e}"))?;
            let open = *library
                .get::<OpenFn>(b"MediaInfo_Open\0")
                .map_err(|e| format!("MediaInfo_Open missing: {e}"))?;
            let close = *library
                .get::<CloseFn>(b"MediaInfo_Close\0")
                .map_err(|e| format!("MediaInfo_Close missing: {e}"))?;
            let inform = *library
                .get::<InformFn>(b"MediaInfo_Inform\0")
                .map_err(|e| format!("MediaInfo_Inform missing: {e}"))?;
            let get = *library
                .get::<GetFn>(b"MediaInfo_Get\0")
                .map_err(|e| format!("MediaInfo_Get missing: {e}"))?;
            let option = *library
                .get::<OptionFn>(b"MediaInfo_Option\0")
                .map_err(|e| format!("MediaInfo_Option missing: {e}"))?;
            let state_get = *library
                .get::<StateGetFn>(b"MediaInfo_State_Get\0")
                .map_err(|e| format!("MediaInfo_State_Get missing: {e}"))?;
            let count_get = *library
                .get::<CountGetFn>(b"MediaInfo_Count_Get\0")
                .map_err(|e| format!("MediaInfo_Count_Get missing: {e}"))?;

            Ok(Self {
                _library: library,
                new,
                delete,
                open,
                close,
                inform,
                get,
                option,
                state_get,
                count_get,
            })
        }
    }

    /// `MediaInfo_Option(NULL, ...)`: static options such as `Info_Version`.
    pub fn option_static(&self, name: &str, value: &str) -> String {
        let n = wide(OsStr::new(name));
        let v = wide(OsStr::new(value));
        // SAFETY: valid NUL-terminated wide strings and a null handle are
        // explicitly supported for static options.
        let ptr = unsafe { (self.option)(std::ptr::null_mut(), n.as_ptr(), v.as_ptr()) };
        unsafe { from_wide_ptr(ptr) }
    }

    /// Create a new `MediaInfo_Handle`. Each handle owns its own parse state
    /// and must not be used concurrently from multiple threads.
    pub fn new_handle(&self) -> Option<MediaInfo<'_>> {
        // SAFETY: plain constructor.
        let handle = unsafe { (self.new)() };
        if handle.is_null() {
            return None;
        }
        Some(MediaInfo {
            lib: self,
            handle,
            opened: false,
        })
    }
}

/// An open `MediaInfo_Handle`. Deleting it releases MediaInfo's internal state.
pub struct MediaInfo<'lib> {
    lib: &'lib MediaInfoLib,
    handle: *mut c_void,
    opened: bool,
}

impl MediaInfo<'_> {
    /// `MediaInfo_Open`: returns true when the file could be opened.
    pub fn open(&mut self, path: &Path) -> bool {
        let w = wide(path.as_os_str());
        // SAFETY: handle is alive; `w` is NUL-terminated and lives for the call.
        let result = unsafe { (self.lib.open)(self.handle, w.as_ptr()) };
        self.opened = result != 0;
        self.opened
    }

    /// `MediaInfo_Close`: release the currently opened file.
    pub fn close(&mut self) {
        if self.opened {
            // SAFETY: handle is alive and a file is open.
            unsafe { (self.lib.close)(self.handle) };
            self.opened = false;
        }
    }

    /// `MediaInfo_Option`: per-handle option, e.g. `("ReadByHuman", "0")`.
    pub fn option(&mut self, name: &str, value: &str) -> String {
        let n = wide(OsStr::new(name));
        let v = wide(OsStr::new(value));
        // SAFETY: handle is alive; both strings are NUL-terminated.
        let ptr = unsafe { (self.lib.option)(self.handle, n.as_ptr(), v.as_ptr()) };
        unsafe { from_wide_ptr(ptr) }
    }

    /// `MediaInfo_Get`: read one parameter by name.
    ///
    /// `info_kind` selects the representation (`INFO_TEXT`, `INFO_MEASURE`, ...),
    /// `search_kind` is always `INFO_NAME` here.
    pub fn get(
        &self,
        stream_kind: u32,
        stream_number: usize,
        parameter: &str,
        info_kind: u32,
    ) -> String {
        let p = wide(OsStr::new(parameter));
        // SAFETY: handle is alive; `p` is NUL-terminated. The returned pointer
        // is copied before any other call into MediaInfo.
        let ptr = unsafe {
            (self.lib.get)(
                self.handle,
                stream_kind,
                stream_number,
                p.as_ptr(),
                info_kind,
                INFO_NAME,
            )
        };
        unsafe { from_wide_ptr(ptr) }
    }

    /// `MediaInfo_Inform`: full text report (format controlled by the
    /// `Inform` option, default plain text).
    pub fn inform(&self) -> String {
        // SAFETY: handle is alive.
        let ptr = unsafe { (self.lib.inform)(self.handle, 0) };
        unsafe { from_wide_ptr(ptr) }
    }

    /// `MediaInfo_State_Get`: 0 = nothing, 5000 = header parsed, 10000 = done.
    pub fn state(&self) -> usize {
        // SAFETY: handle is alive.
        unsafe { (self.lib.state_get)(self.handle) }
    }

    /// `MediaInfo_Count_Get(handle, kind, -1)`: number of streams of `kind`.
    pub fn count(&self, stream_kind: u32) -> usize {
        // SAFETY: handle is alive; `usize::MAX` is the API's "all streams" value.
        unsafe { (self.lib.count_get)(self.handle, stream_kind, usize::MAX) }
    }
}

impl Drop for MediaInfo<'_> {
    fn drop(&mut self) {
        self.close();
        // SAFETY: handle was created by MediaInfo_New and is not used again.
        unsafe { (self.lib.delete)(self.handle) };
        self.handle = std::ptr::null_mut();
    }
}
