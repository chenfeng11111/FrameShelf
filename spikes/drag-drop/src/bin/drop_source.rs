//! Win32 synthetic drag source for Spike 5 (`drop_source.exe`).
//!
//! Creates a visible "source" window, makes it foreground, moves the cursor over the target
//! Rune window and runs a real OLE `DoDragDrop` with an `IDataObject` that serves `CF_HDROP`
//! (UTF-16 `DROPFILES` in an `HGLOBAL`). `IDropSource::QueryContinueDrag` keeps the drag alive
//! for `--hover-ms` (so the drop highlight can be observed/screenshotted) and then returns
//! `DRAGDROP_S_DROP`, which makes OLE call the target's `IDropTarget::Drop`.
//!
//! Usage:
//!   drop_source --title "FrameShelf Drag-Drop Spike" [--hover-ms 1000] [--settle-ms 900]
//!               [--target-x 680 --target-y 100 --target-w 980 --target-h 800]
//!               -- <path> [<path> ...]

use std::ffi::c_void;
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, GlobalFree, HINSTANCE, HWND,
    LPARAM, LRESULT, POINT, S_OK, WPARAM,
};
use windows::Win32::Graphics::Gdi::{ClientToScreen, UpdateWindow};
use windows::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl,
    IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, DoDragDrop, IDropSource,
    IDropSource_Impl, OleInitialize, OleUninitialize,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::DROPFILES;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW, GetClientRect,
    GetForegroundWindow, GetSystemMetrics, GetWindowRect, HWND_TOPMOST, PostMessageW,
    RegisterClassW, SM_CXSCREEN, SW_SHOW, SWP_SHOWWINDOW, SetCursorPos, SetForegroundWindow,
    SetProcessDPIAware, SetWindowPos, ShowWindow, UnregisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_MOUSEMOVE, WNDCLASSW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{BOOL, HRESULT, PCWSTR, w};

const E_NOTIMPL: HRESULT = HRESULT(0x8000_4001u32 as i32);
const DV_E_FORMATETC: HRESULT = HRESULT(0x8004_0064u32 as i32);
const E_POINTER: HRESULT = HRESULT(0x8000_4003u32 as i32);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn hwnd_value(h: HWND) -> isize {
    h.0 as isize
}

struct Config {
    title: String,
    hover_ms: u64,
    settle_ms: u64,
    target_x: Option<i32>,
    target_y: Option<i32>,
    target_w: i32,
    target_h: i32,
    paths: Vec<PathBuf>,
}

fn parse_args() -> Result<Config, String> {
    let mut cfg = Config {
        title: "FrameShelf Drag-Drop Spike".into(),
        hover_ms: 1000,
        settle_ms: 900,
        target_x: None,
        target_y: None,
        target_w: 980,
        target_h: 800,
        paths: Vec::new(),
    };
    let mut args = std::env::args().skip(1).peekable();
    let mut positional_only = false;
    while let Some(arg) = args.next() {
        if positional_only {
            cfg.paths.push(PathBuf::from(arg));
            continue;
        }
        match arg.as_str() {
            "--" => positional_only = true,
            "--title" => cfg.title = args.next().ok_or("--title needs a value")?,
            "--hover-ms" => {
                cfg.hover_ms = args
                    .next()
                    .ok_or("--hover-ms needs a value")?
                    .parse()
                    .map_err(|_| "--hover-ms must be an integer")?;
            }
            "--settle-ms" => {
                cfg.settle_ms = args
                    .next()
                    .ok_or("--settle-ms needs a value")?
                    .parse()
                    .map_err(|_| "--settle-ms must be an integer")?;
            }
            "--target-x" => {
                cfg.target_x = Some(
                    args.next()
                        .ok_or("--target-x needs a value")?
                        .parse()
                        .map_err(|_| "--target-x must be an integer")?,
                );
            }
            "--target-y" => {
                cfg.target_y = Some(
                    args.next()
                        .ok_or("--target-y needs a value")?
                        .parse()
                        .map_err(|_| "--target-y must be an integer")?,
                );
            }
            "--target-w" => {
                cfg.target_w = args
                    .next()
                    .ok_or("--target-w needs a value")?
                    .parse()
                    .map_err(|_| "--target-w must be an integer")?;
            }
            "--target-h" => {
                cfg.target_h = args
                    .next()
                    .ok_or("--target-h needs a value")?
                    .parse()
                    .map_err(|_| "--target-h must be an integer")?;
            }
            "--help" | "-h" => {
                return Err(
                    "drop_source --title <title> [--hover-ms N] [--settle-ms N] -- <paths...>"
                        .into(),
                );
            }
            other => {
                if other.starts_with("--") {
                    return Err(format!("unknown option {other}"));
                }
                cfg.paths.push(PathBuf::from(arg));
            }
        }
    }
    if cfg.paths.is_empty() {
        return Err("no paths given".into());
    }
    Ok(cfg)
}

struct DropState {
    paths: Vec<PathBuf>,
    hover_ms: u64,
    started: Instant,
    queries: AtomicU32,
    done: AtomicBool,
}

#[windows::core::implement(IDataObject)]
struct DropData {
    state: Arc<DropState>,
}

impl IDataObject_Impl for DropData_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        let ft = unsafe { pformatetcin.as_ref() }
            .ok_or_else(|| windows::core::Error::from_hresult(E_POINTER))?;
        if ft.cfFormat != CF_HDROP.0 || (ft.tymed & TYMED_HGLOBAL.0 as u32) == 0 {
            return Err(windows::core::Error::from_hresult(DV_E_FORMATETC));
        }

        // Build the classic CF_HDROP payload: DROPFILES header + UTF-16 path list, double-NUL.
        let mut utf16: Vec<u16> = Vec::new();
        for path in &self.state.paths {
            utf16.extend(path.to_string_lossy().encode_utf16());
            utf16.push(0);
        }
        utf16.push(0);
        let header = size_of::<DROPFILES>();
        let total = header + utf16.len() * size_of::<u16>();

        unsafe {
            let hglobal = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total)?;
            let ptr = GlobalLock(hglobal);
            if ptr.is_null() {
                let _ = GlobalFree(Some(hglobal));
                return Err(windows::core::Error::from_hresult(E_POINTER));
            }
            let dropfiles = DROPFILES {
                pFiles: header as u32,
                pt: POINT { x: 0, y: 0 },
                fNC: BOOL(0),
                fWide: BOOL(1),
            };
            std::ptr::copy_nonoverlapping(
                (&dropfiles as *const DROPFILES).cast::<u8>(),
                ptr.cast::<u8>(),
                header,
            );
            std::ptr::copy_nonoverlapping(
                utf16.as_ptr(),
                ptr.cast::<u8>().add(header).cast::<u16>(),
                utf16.len(),
            );
            let _ = GlobalUnlock(hglobal);
            Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: hglobal },
                pUnkForRelease: core::mem::ManuallyDrop::new(None),
            })
        }
    }

    fn GetDataHere(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *mut STGMEDIUM,
    ) -> windows::core::Result<()> {
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }

    fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
        let Some(ft) = (unsafe { pformatetc.as_ref() }) else {
            return E_POINTER;
        };
        if ft.cfFormat == CF_HDROP.0
            && (ft.tymed & TYMED_HGLOBAL.0 as u32) != 0
            && (ft.dwAspect == DVASPECT_CONTENT.0 || ft.dwAspect == 0)
        {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn GetCanonicalFormatEtc(
        &self,
        _pformatectin: *const FORMATETC,
        _pformatetcout: *mut FORMATETC,
    ) -> HRESULT {
        E_NOTIMPL
    }

    fn SetData(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *const STGMEDIUM,
        _frelease: BOOL,
    ) -> windows::core::Result<()> {
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }

    fn EnumFormatEtc(&self, _dwdirection: u32) -> windows::core::Result<IEnumFORMATETC> {
        let _ = DATADIR_GET;
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }

    fn DAdvise(
        &self,
        _pformatetc: *const FORMATETC,
        _advf: u32,
        _padvsink: windows::core::Ref<IAdviseSink>,
    ) -> windows::core::Result<u32> {
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }

    fn DUnadvise(&self, _dwconnection: u32) -> windows::core::Result<()> {
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }

    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }
}

#[windows::core::implement(IDropSource)]
struct DropSource {
    state: Arc<DropState>,
}

impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, _grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if fescapepressed.as_bool() {
            println!("source.escape_pressed -> CANCEL");
            self.state.done.store(true, Ordering::Release);
            return DRAGDROP_S_CANCEL;
        }
        let n = self.state.queries.fetch_add(1, Ordering::Relaxed) + 1;
        let elapsed = self.state.started.elapsed().as_millis() as u64;
        if elapsed >= self.state.hover_ms {
            println!("source.query_continue n={n} elapsed_ms={elapsed} -> DRAGDROP_S_DROP");
            self.state.done.store(true, Ordering::Release);
            DRAGDROP_S_DROP
        } else {
            if n == 1 {
                println!("source.query_continue n=1 elapsed_ms={elapsed} -> continue");
            }
            S_OK
        }
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("drop_source error: {err}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<i32, String> {
    let cfg = parse_args().map_err(|e| e.to_string())?;
    println!(
        "source.start title={:?} paths={} hover_ms={} settle_ms={}",
        cfg.title,
        cfg.paths.len(),
        cfg.hover_ms,
        cfg.settle_ms
    );
    for p in &cfg.paths {
        if !p.exists() {
            return Err(format!("path does not exist: {}", p.display()));
        }
    }

    // Physical pixels throughout: without this the cursor/HWND coordinates are DPI-virtualized
    // and can land on the wrong window on a scaled (e.g. 150%) display.
    unsafe {
        let _ = SetProcessDPIAware();
    }

    unsafe {
        OleInitialize(None).map_err(|e| format!("OleInitialize: {e}"))?;
    }
    let _ole = OleGuard;

    // Register CF_HDROP / CFSTR_DROPDESCRIPTION names so OLE is initialized for shell formats.
    unsafe {
        let _ = RegisterClipboardFormatW(w!("CF_HDROP"));
    }

    let title = wide(&cfg.title);
    let target = unsafe { FindWindowW(None, PCWSTR(title.as_ptr())) }
        .map_err(|e| format!("FindWindowW({:?}) failed: {e}", cfg.title))?;
    if target.0.is_null() {
        return Err(format!("target window {:?} not found", cfg.title));
    }
    println!("source.target_hwnd=0x{:x}", hwnd_value(target));

    // Position the target deterministically on the right (topmost so background windows from
    // other processes cannot cover the drop point), leaving the left side for our source window.
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let target_x = cfg
        .target_x
        .unwrap_or((screen_w - cfg.target_w - 40).max(0));
    let target_y = cfg.target_y.unwrap_or(80);
    unsafe {
        SetWindowPos(
            target,
            Some(HWND_TOPMOST),
            target_x,
            target_y,
            cfg.target_w,
            cfg.target_h,
            SWP_SHOWWINDOW,
        )
        .map_err(|e| format!("SetWindowPos(target): {e}"))?;
    }
    std::thread::sleep(Duration::from_millis(200));

    let mut client = windows::Win32::Foundation::RECT::default();
    unsafe {
        GetClientRect(target, &mut client).map_err(|e| format!("GetClientRect: {e}"))?;
    }
    let mut drop_point = POINT {
        x: client.right * 72 / 100,
        y: client.bottom * 55 / 100,
    };
    unsafe {
        let _ = ClientToScreen(target, &mut drop_point);
    }
    let mut target_rect = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = GetWindowRect(target, &mut target_rect);
    }
    println!(
        "source.target_rect=({},{})..({},{}) drop_point=({},{})",
        target_rect.left,
        target_rect.top,
        target_rect.right,
        target_rect.bottom,
        drop_point.x,
        drop_point.y
    );

    // Visible source window at the top-left, made foreground before the drag.
    let hmodule =
        unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;
    let hinstance = HINSTANCE(hmodule.0);
    let class = wide("FrameShelfSpikeDragSource");
    let wc = WNDCLASSW {
        style: Default::default(),
        lpfnWndProc: Some(source_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: Default::default(),
        hCursor: Default::default(),
        hbrBackground: Default::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: PCWSTR(class.as_ptr()),
    };
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(format!(
            "RegisterClassW failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let source_title = wide("Explorer-like Drag Source (Spike)");
    let style = WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0 | WS_VISIBLE.0);
    let source_window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR(source_title.as_ptr()),
            style,
            40,
            140,
            360,
            220,
            None,
            None,
            Some(hinstance),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW(source): {e}"))?;
    unsafe {
        // Topmost as well, created after the target so it sits above it in the topmost band;
        // the two windows do not overlap, so the drop point over the target stays reachable.
        let _ = SetWindowPos(
            source_window,
            Some(HWND_TOPMOST),
            40,
            140,
            360,
            220,
            SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(source_window, SW_SHOW);
        let _ = UpdateWindow(source_window);
        let _ = BringWindowToTop(source_window);
        let _ = SetForegroundWindow(source_window);
    }
    std::thread::sleep(Duration::from_millis(250));
    unsafe {
        let _ = SetCursorPos(drop_point.x, drop_point.y);
    }
    std::thread::sleep(Duration::from_millis(150));
    let fg_before = unsafe { GetForegroundWindow() };
    println!(
        "source.foreground_before_drag=0x{:x} source_hwnd=0x{:x} is_source={}",
        hwnd_value(fg_before),
        hwnd_value(source_window),
        fg_before == source_window
    );

    let state = Arc::new(DropState {
        paths: cfg.paths.clone(),
        hover_ms: cfg.hover_ms,
        started: Instant::now(),
        queries: AtomicU32::new(0),
        done: AtomicBool::new(false),
    });

    let data: IDataObject = DropData {
        state: state.clone(),
    }
    .into();
    let drop_source: IDropSource = DropSource {
        state: state.clone(),
    }
    .into();
    let mut effect = DROPEFFECT_NONE;
    println!(
        "source.do_drag_drop.begin drag_started_ms={}",
        Instant::now().elapsed().as_millis()
    );

    // OLE's modal drag loop without a real mouse button down can sit waiting for input before
    // calling IDropSource::QueryContinueDrag. A tiny jitter thread supplies real mouse-move
    // messages around the drop point (the target sees DragOver), and QueryContinueDrag stops it.
    let mover_state = state.clone();
    let mover_point = drop_point;
    let source_raw = source_window.0 as isize;
    let mover = std::thread::spawn(move || {
        let lparam = LPARAM((((mover_point.y & 0xffff) << 16) | (mover_point.x & 0xffff)) as isize);
        for tick in 0..480u32 {
            if mover_state.done.load(Ordering::Acquire) {
                break;
            }
            let dx = if tick % 2 == 0 { 1 } else { -1 };
            unsafe {
                let _ = SetCursorPos(mover_point.x + dx, mover_point.y + dx);
                // OLE's modal loop pumps messages for the calling thread; injected cursor moves
                // over the target go to the target's queue, so post mouse moves to our own
                // source window to wake the drag loop and make it call DragOver/QueryContinueDrag.
                let _ = PostMessageW(
                    Some(HWND(source_raw as *mut c_void)),
                    WM_MOUSEMOVE,
                    WPARAM(MK_LBUTTON.0 as usize),
                    lparam,
                );
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    });

    let drag_started = Instant::now();
    let hr = unsafe { DoDragDrop(&data, &drop_source, DROPEFFECT_COPY, &mut effect) };
    state.done.store(true, Ordering::Release);
    let _ = mover.join();
    let drag_elapsed_ms = drag_started.elapsed().as_millis();
    let queries = state.queries.load(Ordering::Relaxed);
    println!(
        "source.do_drag_drop.end hr=0x{:08x} effect=0x{:x} queries={} elapsed_ms={}",
        hr.0 as u32, effect.0, queries, drag_elapsed_ms
    );
    if hr.is_err() {
        unsafe {
            let _ = DestroyWindow(source_window);
            let _ = UnregisterClassW(PCWSTR(class.as_ptr()), Some(hinstance));
        }
        return Err(format!("DoDragDrop failed: 0x{:08x}", hr.0 as u32));
    }
    if effect == DROPEFFECT_NONE {
        println!("source.result=no_drop_effect");
    }

    std::thread::sleep(Duration::from_millis(cfg.settle_ms));
    let fg_after = unsafe { GetForegroundWindow() };
    let fg_is_target = fg_after == target;
    println!(
        "source.foreground_after_drop=0x{:x} target_hwnd=0x{:x} foreground_is_target={}",
        hwnd_value(fg_after),
        hwnd_value(target),
        fg_is_target
    );

    unsafe {
        let _ = DestroyWindow(source_window);
        let _ = UnregisterClassW(PCWSTR(class.as_ptr()), Some(hinstance));
    }

    if effect == DROPEFFECT_NONE || !fg_is_target {
        Ok(2)
    } else {
        Ok(0)
    }
}

struct OleGuard;

impl Drop for OleGuard {
    fn drop(&mut self) {
        unsafe {
            OleUninitialize();
        }
    }
}

unsafe extern "system" fn source_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

// Keep the `c_void` import used on all feature combinations of the `windows` bindings.
const _: Option<*mut c_void> = None;
