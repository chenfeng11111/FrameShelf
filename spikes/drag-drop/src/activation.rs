//! Bringing the main window to the foreground after a drop, plus the optional Win32 fallback.
//!
//! Rune side (source-verified in the pinned checkout):
//! - `WindowHandle::show` / `set_visible` -> `crates/rune-host/src/window/handle/requests.rs:209-214`
//! - `WindowHandle::set_always_on_top(bool)` -> `requests.rs:30` (Topmost toggle equivalent)
//! - `WindowHandle::focus()` -> `requests.rs:230` (focus/activate, restoring if minimized)
//! - `WindowHandle::raise()` -> `crates/rune-host/src/window/handle.rs:686`
//!   (`SetWindowPos(HWND_TOP, SWP_NOACTIVATE)`, does not activate)
//! - `WindowHandle::with_raw_handle` -> `requests.rs:247` (used to obtain the Win32 `HWND`)
//!
//! Win32 fallback mirrors legacy `WindowActivation.BringToFront`:
//! restore if minimized, `SetWindowPos(HWND_TOPMOST)` then `SetWindowPos(HWND_NOTOPMOST)`,
//! `SetForegroundWindow`, then `AttachThreadInput` + `BringWindowToTop` + retry if the first
//! `SetForegroundWindow` did not make this window foreground.

use std::sync::{Mutex, OnceLock};

use rune::WindowHandle;

static WINDOW: OnceLock<Mutex<Option<WindowHandle>>> = OnceLock::new();

fn window_slot() -> &'static Mutex<Option<WindowHandle>> {
    WINDOW.get_or_init(|| Mutex::new(None))
}

/// Called from `App::on_ready` to capture the main window handle for later deferred activation.
pub fn store_window_handle(handle: &WindowHandle) {
    if let Ok(mut slot) = window_slot().lock() {
        *slot = Some(handle.clone());
    }
}

pub fn stored_window_handle() -> Option<WindowHandle> {
    window_slot().lock().ok().and_then(|slot| slot.clone())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationMode {
    /// Rune window controls first, then the Win32 fallback if needed (default).
    Auto,
    /// Only `WindowHandle` controls (to measure how far the Rune API alone gets).
    RuneOnly,
    /// Only Win32 `SetWindowPos` / `SetForegroundWindow` fallback.
    Win32Only,
}

impl ActivationMode {
    /// Read `FS_ACTIVATION_MODE` = `auto` (default) | `rune` | `win32`.
    pub fn from_env() -> Self {
        match std::env::var("FS_ACTIVATION_MODE")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "rune" | "rune-only" | "rune_only" => Self::RuneOnly,
            "win32" | "win32-only" | "win32_only" => Self::Win32Only,
            _ => Self::Auto,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::RuneOnly => "rune-only",
            Self::Win32Only => "win32-only",
        }
    }

    pub fn uses_rune(self) -> bool {
        matches!(self, Self::Auto | Self::RuneOnly)
    }

    pub fn uses_win32(self) -> bool {
        matches!(self, Self::Auto | Self::Win32Only)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ActivationReport {
    pub mode: &'static str,
    pub had_window_handle: bool,
    pub rune_api_called: bool,
    pub win32_api_called: bool,
    pub hwnd: Option<isize>,
    pub was_minimized: Option<bool>,
    pub foreground_before: Option<isize>,
    pub foreground_after: Option<isize>,
    pub foreground_is_self: Option<bool>,
    pub set_foreground_returned: Option<bool>,
    pub notes: Vec<String>,
}

impl ActivationReport {
    pub fn summary(&self) -> String {
        let fg = match (self.foreground_after, self.hwnd) {
            (Some(after), Some(me)) if after == me => "主窗口已是前台窗口".to_string(),
            (Some(after), Some(me)) => format!("前台仍是其他窗口 (fg=0x{after:x}, self=0x{me:x})"),
            _ => "未在本机桌面验证前台状态".to_string(),
        };
        format!(
            "mode={} rune={} win32={} {}",
            self.mode, self.rune_api_called, self.win32_api_called, fg
        )
    }
}

/// Brings the main window to the front. Must be called on the UI thread (Rune `poll` hook).
/// In headless runs `stored_window_handle` is empty, so it only records that it was called.
pub fn bring_to_front(mode: ActivationMode) -> ActivationReport {
    let mut report = ActivationReport {
        mode: mode.as_str(),
        ..Default::default()
    };
    let Some(handle) = stored_window_handle() else {
        report
            .notes
            .push("headless/no-window-handle: skipped native activation".into());
        return report;
    };
    report.had_window_handle = true;

    // 1) Rune window-control API first: show -> Topmost on -> Topmost off -> focus -> raise.
    if mode.uses_rune() {
        handle.show();
        handle.set_always_on_top(true);
        handle.set_always_on_top(false);
        handle.focus();
        handle.raise();
        report.rune_api_called = true;
        report.notes.push(
            "rune: show, set_always_on_top(true), set_always_on_top(false), focus, raise".into(),
        );
    }

    // 2) Win32 fallback using the HWND that Rune's raw-window-handle API exposes.
    if mode.uses_win32() {
        let hwnd = handle
            .with_raw_handle(|raw| match raw.as_raw() {
                rune::raw_window_handle::RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
                _ => None,
            })
            .ok()
            .flatten();
        report.hwnd = hwnd;
        match hwnd {
            Some(raw_hwnd) => {
                win32_bring_to_front(raw_hwnd, &mut report);
                report.win32_api_called = true;
            }
            None => report
                .notes
                .push("with_raw_handle failed or not a Win32 window".into()),
        }
    }

    report
}

#[cfg(target_os = "windows")]
fn win32_bring_to_front(raw_hwnd: isize, report: &mut ActivationReport) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, HWND_NOTOPMOST,
        HWND_TOPMOST, IsIconic, SW_RESTORE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
        SetForegroundWindow, SetWindowPos, ShowWindow,
    };

    let hwnd = HWND(raw_hwnd as *mut core::ffi::c_void);
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;

    // SAFETY: `raw_hwnd` came from the live Rune window's raw handle on the UI thread; all calls
    // are ordinary user32 queries/requests on that top-level window.
    unsafe {
        let fg_before = GetForegroundWindow();
        report.foreground_before = Some(fg_before.0 as isize);

        let minimized = IsIconic(hwnd).as_bool();
        report.was_minimized = Some(minimized);
        if minimized {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        // Same Topmost = true; Topmost = false toggle as legacy WindowActivation.BringToFront.
        let topmost = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        let not_topmost = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
        report.notes.push(format!(
            "win32: SetWindowPos TOPMOST={:?} NOTOPMOST={:?}",
            topmost.is_ok(),
            not_topmost.is_ok()
        ));

        let first = SetForegroundWindow(hwnd);
        report.set_foreground_returned = Some(first.as_bool());

        if !first.as_bool() || GetForegroundWindow() != hwnd {
            // Foreground lock workaround: attach input to the current foreground thread, bring
            // our window to the top, retry SetForegroundWindow, then detach.
            let fg = GetForegroundWindow();
            let fg_tid = if fg.0.is_null() {
                0
            } else {
                GetWindowThreadProcessId(fg, None)
            };
            let cur_tid = GetCurrentThreadId();
            let attached = fg_tid != 0
                && fg_tid != cur_tid
                && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
            let _ = BringWindowToTop(hwnd);
            let retry = SetForegroundWindow(hwnd);
            report.notes.push(format!(
                "win32: retry with AttachThreadInput={attached} -> {retry:?}"
            ));
            if attached {
                let _ = AttachThreadInput(cur_tid, fg_tid, false);
            }
        }

        let fg_after = GetForegroundWindow();
        report.foreground_after = Some(fg_after.0 as isize);
        report.foreground_is_self = Some(fg_after == hwnd);
    }
}

#[cfg(not(target_os = "windows"))]
fn win32_bring_to_front(_raw_hwnd: isize, report: &mut ActivationReport) {
    report
        .notes
        .push("Win32 fallback only implemented on Windows".into());
}
