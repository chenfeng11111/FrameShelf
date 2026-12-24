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
        // SAFETY: `self.handle` 由 `CreateMutexW` 创建且由本守卫独占，只关闭一次。
        unsafe {
            if let Err(error) = CloseHandle(self.handle) {
                eprintln!("FrameShelf: failed to close single-instance mutex handle: {error}");
            }
        }
    }
}

/// Returns `Ok(Some(guard))` when this process is the first instance, and
/// `Ok(None)` when another instance already owns `name`.
pub fn acquire(name: &str) -> Result<Option<SingleInstanceGuard>, String> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` 在本调用期间存活且以 NUL 结尾。
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }
        .map_err(|error| format!("CreateMutexW failed: {error}"))?;
    // SAFETY: 仅读取线程局部的 Win32 最后错误码。
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if already {
        // SAFETY: 刚创建的互斥体句柄由本分支独占，此处关闭后不再使用。
        unsafe {
            if let Err(error) = CloseHandle(handle) {
                eprintln!("FrameShelf: failed to close duplicate mutex handle: {error}");
            }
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

/// # Safety
///
/// `lparam` 必须是调用方在回调期间保活的可变 `Search` 指针。
unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: 由 `find_window_by_title_prefix` 传入指向 `search` 的有效指针。
    let search = unsafe { &mut *(lparam.0 as *mut Search<'_>) };
    // SAFETY: `hwnd` 由系统回调传入，是有效的窗口句柄。
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return BOOL(1);
    }
    // SAFETY: `hwnd` 有效；该函数只读取标题长度。
    let length = unsafe { GetWindowTextLengthW(hwnd) };
    if length <= 0 {
        return BOOL(1);
    }
    let capacity = usize::try_from(length).unwrap_or(0).saturating_add(1);
    let mut buffer = vec![0u16; capacity];
    // SAFETY: `buffer` 是可写且足够容纳 `length` 个字符加 NUL 的切片。
    let copied = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    let copied = usize::try_from(copied).unwrap_or(0).min(buffer.len());
    let title = String::from_utf16_lossy(&buffer[..copied]);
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
    // SAFETY: 回调在本次调用返回前执行，`search` 在同一栈帧内保持有效。
    unsafe {
        if let Err(error) = EnumWindows(Some(enum_proc), lparam) {
            eprintln!("FrameShelf: EnumWindows failed: {error}");
        }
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
