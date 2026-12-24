//! Windows native helpers: an app-owned child HWND hosted inside Rune's
//! `NativeView` container (for libmpv `wid`), window queries and activation.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::OnceLock;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetParent, IsWindow,
    RegisterClassExW, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos,
    ShowWindow, WINDOW_STYLE, WNDCLASS_STYLES, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS, WS_EX_NOPARENTNOTIFY, WS_VISIBLE,
};

const HOST_CLASS: &str = "FrameShelfMpvHost\0";

static CLASS_REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn hwnd_from_isize(hwnd: isize) -> HWND {
    HWND(hwnd as *mut c_void)
}

fn isize_from_hwnd(hwnd: HWND) -> isize {
    hwnd.0 as isize
}

pub fn is_window(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    // SAFETY: 非零句柄直接交给 Win32 查询，`IsWindow` 对任意值都安全。
    unsafe { IsWindow(Some(hwnd_from_isize(hwnd))).as_bool() }
}

/// App-owned child window used as libmpv's `wid`. Its parent is the HWND of
/// Rune's `NativeView` container; Rune resizes direct children automatically.
pub struct ChildHostWindow {
    hwnd: isize,
}

impl ChildHostWindow {
    pub fn new(parent: isize) -> Result<Self, String> {
        if !is_window(parent) {
            return Err(format!("parent HWND 0x{parent:x} is not a live window"));
        }
        ensure_class()?;
        let class = wide(HOST_CLASS.trim_end_matches('\0'));
        let title = wide("FrameShelf mpv host");
        // SAFETY: 无参数查询当前模块句柄，始终安全。
        let instance = unsafe { GetModuleHandleW(None) }
            .map_err(|error| format!("GetModuleHandleW failed: {error}"))?;
        let hinstance = HINSTANCE(instance.0);
        // SAFETY: class is registered and parent is a live HWND on this thread.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOPARENTNOTIFY,
                windows::core::PCWSTR(class.as_ptr()),
                windows::core::PCWSTR(title.as_ptr()),
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0 | WS_CLIPCHILDREN.0 | WS_CLIPSIBLINGS.0),
                0,
                0,
                640,
                360,
                Some(hwnd_from_isize(parent)),
                None,
                Some(hinstance),
                None,
            )
        }
        .map_err(|error| format!("CreateWindowExW failed: {error}"))?;
        if hwnd.0.is_null() {
            return Err("CreateWindowExW returned a null HWND".to_string());
        }
        let window = Self {
            hwnd: isize_from_hwnd(hwnd),
        };
        window.resize_to_parent(parent);
        Ok(window)
    }

    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    pub fn resize_to_parent(&self, parent: isize) {
        if !is_window(self.hwnd) || !is_window(parent) {
            return;
        }
        let mut rect = RECT::default();
        // SAFETY: `parent` 已通过 `is_window` 校验，`rect` 是有效的可写结构。
        let ok = unsafe { GetClientRect(hwnd_from_isize(parent), &mut rect) }.is_ok();
        if !ok {
            return;
        }
        let width = (rect.right - rect.left).max(1);
        let height = (rect.bottom - rect.top).max(1);
        // SAFETY: 两个 HWND 均已校验有效，尺寸来自父窗口客户区。
        if let Err(error) = unsafe {
            SetWindowPos(
                hwnd_from_isize(self.hwnd),
                None,
                0,
                0,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        } {
            eprintln!("FrameShelf: failed to resize mpv host window: {error}");
        }
    }
}

impl Drop for ChildHostWindow {
    fn drop(&mut self) {
        if is_window(self.hwnd) {
            // SAFETY: 句柄由本结构拥有且已确认有效，销毁后不再使用。
            if let Err(error) = unsafe { DestroyWindow(hwnd_from_isize(self.hwnd)) } {
                eprintln!("FrameShelf: failed to destroy mpv host window: {error}");
            }
        }
    }
}

fn ensure_class() -> Result<(), String> {
    CLASS_REGISTERED
        .get_or_init(|| {
            let class = wide(HOST_CLASS.trim_end_matches('\0'));
            // SAFETY: 无参数查询当前模块句柄，始终安全。
            let instance = unsafe { GetModuleHandleW(None) }
                .map_err(|error| format!("GetModuleHandleW failed: {error}"))?;
            // SAFETY: 创建 GDI 画刷只分配系统资源，失败时返回空句柄。
            let brush = unsafe { CreateSolidBrush(COLORREF(0x001c_1818)) };
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: WNDCLASS_STYLES(0),
                lpfnWndProc: Some(host_wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: HINSTANCE(instance.0),
                hIcon: Default::default(),
                hCursor: Default::default(),
                hbrBackground: brush,
                lpszMenuName: windows::core::PCWSTR::null(),
                lpszClassName: windows::core::PCWSTR(class.as_ptr()),
                hIconSm: Default::default(),
            };
            // SAFETY: wc is fully initialized and class name stays alive for the call.
            let atom = unsafe { RegisterClassExW(&wc) };
            if atom != 0 {
                Ok(())
            } else {
                let error = std::io::Error::last_os_error();
                // ERROR_CLASS_ALREADY_EXISTS = 1410
                if error.raw_os_error() == Some(1410) {
                    Ok(())
                } else {
                    Err(format!(
                        "RegisterClassExW({}) failed: {error}",
                        HOST_CLASS.trim_end_matches('\0')
                    ))
                }
            }
        })
        .clone()
}

/// # Safety
///
/// `hwnd` 必须是窗口过程收到的有效窗口句柄。
unsafe extern "system" fn host_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: plain default handling; mpv renders through its own output surface.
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
    let mut rc = RECT::default();
    // SAFETY: `hwnd` 已校验有效，`rc` 是有效的可写结构。
    let ok = unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd_from_isize(hwnd), &mut rc)
    }
    .is_ok();
    ok.then_some(WinRect {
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
    let mut rc = RECT::default();
    // SAFETY: `hwnd` 已校验有效，`rc` 是有效的可写结构。
    unsafe { GetClientRect(hwnd_from_isize(hwnd), &mut rc) }
        .ok()
        .map(|_| (rc.right - rc.left, rc.bottom - rc.top))
}

pub fn parent_window(hwnd: isize) -> isize {
    if !is_window(hwnd) {
        return 0;
    }
    // SAFETY: `hwnd` 已校验有效。
    unsafe { GetParent(hwnd_from_isize(hwnd)) }
        .map(isize_from_hwnd)
        .unwrap_or(0)
}

/// Bring a top-level window to the foreground by toggling a brief topmost
/// state (works around Windows' foreground lock) before focusing it.
pub fn bring_to_front(hwnd: isize) {
    if !is_window(hwnd) {
        return;
    }
    let target = hwnd_from_isize(hwnd);
    // SAFETY: `target` 已校验为有效窗口句柄；操作只是显示并提升窗口。
    unsafe {
        // 返回值表示调用前的可见状态，不是错误。
        let _was_visible = ShowWindow(target, SW_SHOW);
        if let Err(error) = SetWindowPos(
            target,
            Some(HWND(-1isize as *mut c_void)),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE
                | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE,
        ) {
            eprintln!("FrameShelf: SetWindowPos(topmost) failed: {error}");
        }
        if let Err(error) = SetWindowPos(
            target,
            Some(HWND(-2isize as *mut c_void)),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE
                | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE,
        ) {
            eprintln!("FrameShelf: SetWindowPos(notopmost) failed: {error}");
        }
        if !SetForegroundWindow(target).as_bool() {
            eprintln!("FrameShelf: SetForegroundWindow did not bring the window to front");
        }
    }
}
