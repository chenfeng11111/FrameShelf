//! Single-instance guard and existing-window activation.

#![allow(unsafe_code)]

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, IsWindowVisible,
};
use windows::core::{BOOL, PCWSTR};

/// Keeps the named mutex alive for the lifetime of the first instance.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// Returns `Ok(Some(guard))` when this process is the first instance, and
/// `Ok(None)` when another instance already owns `name`.
pub fn acquire(name: &str) -> Result<Option<SingleInstanceGuard>, String> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }
        .map_err(|error| format!("CreateMutexW failed: {error}"))?;
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already {
        unsafe {
            let _ = CloseHandle(handle);
        }
        Ok(None)
    } else {
        Ok(Some(SingleInstanceGuard { handle }))
    }
}

struct Search<'a> {
    prefix: &'a str,
    found: isize,
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let search = unsafe { &mut *(lparam.0 as *mut Search<'_>) };
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return BOOL(1);
    }
    let length = unsafe { GetWindowTextLengthW(hwnd) };
    if length <= 0 {
        return BOOL(1);
    }
    let mut buffer = vec![0u16; length as usize + 1];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    let title = String::from_utf16_lossy(&buffer[..copied.max(0) as usize]);
    if title.starts_with(search.prefix) {
        search.found = hwnd.0 as isize;
        return BOOL(0);
    }
    BOOL(1)
}

/// Find a visible top-level window whose title starts with `prefix`.
pub fn find_window_by_title_prefix(prefix: &str) -> Option<isize> {
    let mut search = Search { prefix, found: 0 };
    let lparam = LPARAM((&mut search as *mut Search<'_>) as isize);
    unsafe {
        let _ = EnumWindows(Some(enum_proc), lparam);
    }
    (search.found != 0).then_some(search.found)
}

/// Bring an existing FrameShelf window to the foreground.
pub fn activate_existing_instance(prefix: &str) -> bool {
    if let Some(hwnd) = find_window_by_title_prefix(prefix) {
        crate::window::bring_to_front(hwnd);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_mutex_asserts_single_instance() {
        let name = format!("Local\\FrameShelf.Test.{}", std::process::id());
        let first = acquire(&name).expect("first acquire");
        assert!(first.is_some());
        let second = acquire(&name).expect("second acquire");
        assert!(second.is_none());
        drop(first);
        let third = acquire(&name).expect("third acquire");
        assert!(third.is_some());
    }
}
