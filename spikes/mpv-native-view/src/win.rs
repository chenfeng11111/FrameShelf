//! Win32 helpers for the app-owned child HWND hosted by Rune's `NativeView` container.
//!
//! The spike creates its own child window class ("FrameShelfMpvHost") inside the
//! `NativeView` container HWND obtained through `NativeView::window_handle()`, then passes
//! that child HWND to libmpv as `wid`.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, HBRUSH};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GetAncestor, GetClientRect,
    GetParent, GetWindowLongPtrW, GetWindowRect, IsWindow, RegisterClassExW, SWP_NOACTIVATE,
    SWP_NOZORDER, SetWindowPos, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    WS_EX_NOPARENTNOTIFY, WS_VISIBLE,
};

const HOST_CLASS: &str = "FrameShelfMpvHost";
const GA_ROOT: u32 = 2;

static CLASS_REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn hwnd_from_isize(hwnd: isize) -> HWND {
    hwnd as HWND
}

pub fn is_window(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    unsafe { IsWindow(hwnd_from_isize(hwnd)) != 0 }
}

/// Owns one app-created child HWND; destroys it on drop if still alive.
pub struct AppHwnd {
    pub hwnd: isize,
}

impl AppHwnd {
    pub fn new(parent: isize) -> Result<Self, String> {
        if !is_window(parent) {
            return Err(format!("parent HWND 0x{parent:x} is not a live window"));
        }
        ensure_class()?;

        let class = wide(HOST_CLASS);
        let title = wide("FrameShelf mpv host");
        // SAFETY: class is registered and parent is a live HWND on this thread.
        let hwnd = unsafe {
            let hinstance = GetModuleHandleW(ptr::null());
            CreateWindowExW(
                WS_EX_NOPARENTNOTIFY,
                class.as_ptr(),
                title.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0,
                0,
                640,
                360,
                hwnd_from_isize(parent),
                ptr::null_mut(),
                hinstance,
                ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err(format!(
                "CreateWindowExW failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        let app = Self {
            hwnd: hwnd as isize,
        };
        app.resize_to_parent(parent);
        Ok(app)
    }

    pub fn resize_to_parent(&self, parent: isize) {
        if !is_window(self.hwnd) || !is_window(parent) {
            return;
        }
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetClientRect(hwnd_from_isize(parent), &mut rc) };
        if ok == 0 {
            return;
        }
        let w = (rc.right - rc.left).max(1);
        let h = (rc.bottom - rc.top).max(1);
        unsafe {
            SetWindowPos(
                hwnd_from_isize(self.hwnd),
                ptr::null_mut(),
                0,
                0,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

impl Drop for AppHwnd {
    fn drop(&mut self) {
        if is_window(self.hwnd) {
            unsafe {
                DestroyWindow(hwnd_from_isize(self.hwnd));
            }
        }
    }
}

fn ensure_class() -> Result<(), String> {
    CLASS_REGISTERED
        .get_or_init(|| {
            let class = wide(HOST_CLASS);
            let hinstance = unsafe { GetModuleHandleW(ptr::null()) };
            // Dark neutral fallback color before mpv draws its first frame.
            let brush = unsafe { CreateSolidBrush(0x001c_1818) };
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(host_wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: ptr::null_mut(),
                hCursor: ptr::null_mut(),
                hbrBackground: brush as HBRUSH,
                lpszMenuName: ptr::null(),
                lpszClassName: class.as_ptr(),
                hIconSm: ptr::null_mut(),
            };
            // SAFETY: wc is fully initialized; class name pointer is valid for the call.
            let atom = unsafe { RegisterClassExW(&wc) };
            if atom != 0 {
                Ok(())
            } else {
                let err = std::io::Error::last_os_error();
                // ERROR_CLASS_ALREADY_EXISTS = 1410
                if err.raw_os_error() == Some(1410) {
                    Ok(())
                } else {
                    Err(format!("RegisterClassExW({HOST_CLASS}) failed: {err}"))
                }
            }
        })
        .clone()
}

unsafe extern "system" fn host_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: plain default handling; mpv renders through its own child window/swapchain.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[derive(Clone, Copy, Debug)]
pub struct WinRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl WinRect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

pub fn window_rect(hwnd: isize) -> Option<WinRect> {
    if !is_window(hwnd) {
        return None;
    }
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetWindowRect(hwnd_from_isize(hwnd), &mut rc) };
    (ok != 0).then_some(WinRect {
        left: rc.left,
        top: rc.top,
        right: rc.right,
        bottom: rc.bottom,
    })
}

pub fn client_size(hwnd: isize) -> Option<(i32, i32)> {
    if !is_window(hwnd) {
        return None;
    }
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetClientRect(hwnd_from_isize(hwnd), &mut rc) };
    (ok != 0).then_some((rc.right - rc.left, rc.bottom - rc.top))
}

pub fn root_window(hwnd: isize) -> isize {
    if !is_window(hwnd) {
        return 0;
    }
    unsafe { GetAncestor(hwnd_from_isize(hwnd), GA_ROOT) as isize }
}

pub fn parent_window(hwnd: isize) -> isize {
    if !is_window(hwnd) {
        return 0;
    }
    unsafe { GetParent(hwnd_from_isize(hwnd)) as isize }
}

pub fn window_dpi(hwnd: isize) -> u32 {
    if !is_window(hwnd) {
        return 0;
    }
    unsafe { GetDpiForWindow(hwnd_from_isize(hwnd)) }
}

/// Reads the Win32 window style/ex-style bits (useful for diagnostics).
pub fn window_style_bits(hwnd: isize) -> (isize, isize) {
    if !is_window(hwnd) {
        return (0, 0);
    }
    const GWL_STYLE: i32 = -16;
    unsafe {
        (
            GetWindowLongPtrW(hwnd_from_isize(hwnd), GWL_STYLE),
            GetWindowLongPtrW(hwnd_from_isize(hwnd), GWL_EXSTYLE),
        )
    }
}

#[allow(dead_code)]
pub fn is_extended_noactivate(hwnd: isize) -> bool {
    let (_, ex) = window_style_bits(hwnd);
    ex & (WS_EX_NOPARENTNOTIFY as isize) != 0
}

#[allow(dead_code)]
pub fn c_void_ptr(hwnd: isize) -> *mut c_void {
    hwnd as *mut c_void
}
