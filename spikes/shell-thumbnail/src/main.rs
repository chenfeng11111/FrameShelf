//! Phase 0 spike: Windows Shell thumbnails via `IShellItemImageFactory` on a dedicated STA thread.
//!
//! Usage:
//!   shell-thumbnail <input> <output.png> [--size 480] [--timeout-ms 30000] [--allow-bigger]
//!   shell-thumbnail ui-check <input> [--size 480] [--iterations 20]
//!   shell-thumbnail --help
//!
//! Exit codes:
//!   0  thumbnail written
//!   1  failure (path not accepted by Shell, COM/GDI/PNG error, ...)
//!   2  Shell accepted the item but has no thumbnail for it
//!   3  timed out waiting for the STA worker thread
//!   4  usage error

use std::ffi::c_void;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, HGDIOBJ, ReleaseDC,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, IBindCtx,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK,
    SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, HWND_MESSAGE, MSG, PM_REMOVE,
    PeekMessageW, RegisterClassW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_NULL, WNDCLASS_STYLES, WNDCLASSW,
};
use windows::core::{HRESULT, PCWSTR};

const EXIT_OK: i32 = 0;
const EXIT_FAILURE: i32 = 1;
const EXIT_NO_THUMBNAIL: i32 = 2;
const EXIT_TIMEOUT: i32 = 3;
const EXIT_USAGE: i32 = 4;

const HELP: &str = "\
spike-shell-thumbnail - Windows Shell thumbnail extraction (IShellItemImageFactory, STA thread)

USAGE:
    spike-shell-thumbnail <input> <output.png> [OPTIONS]
    spike-shell-thumbnail ui-check <input> [OPTIONS]
    spike-shell-thumbnail --help

OPTIONS (extract):
    --size <px>          Square request box in pixels (default: 480, matching the legacy WPF app)
    --timeout-ms <ms>    Timeout for the dedicated STA worker (default: 30000, matching legacy)
    --allow-bigger       OR SIIGBF_BIGGERSIZEOK (0x1) into the flags (legacy second pass)
    -h, --help           Show this help

OPTIONS (ui-check):
    --size <px>          Square request box in pixels (default: 480)
    --iterations <n>     Number of GetImage calls per phase (default: 20)
    --timeout-ms <ms>    Timeout for the STA worker phase (default: 30000)

EXIT CODES:
    0 thumbnail written
    1 failure (bad path, COM/GDI/PNG error, unexpected HRESULT)
    2 no thumbnail for an item Shell accepted
    3 timed out
    4 usage error

NOTES:
    Every extraction runs on a freshly created dedicated STA thread; the caller waits on a
    channel with a timeout, so a hung Shell extension cannot block the process forever.
    `ui-check` runs a message-only window with a watchdog thread that measures how long
    SendMessageTimeoutW(WM_NULL) waits. It compares calling GetImage directly on the
    message-pumping \"UI\" thread with calling it on the dedicated STA worker.
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match run(&args) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("error: {message}");
            EXIT_FAILURE
        }
    };
    std::process::exit(code);
}

fn run(args: &[String]) -> Result<i32, String> {
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{HELP}");
        return Ok(if args.is_empty() { EXIT_USAGE } else { EXIT_OK });
    }

    if args[0] == "ui-check" {
        return ui_check_command(&args[1..]);
    }

    let mut positional: Vec<String> = Vec::new();
    let mut size: u32 = 480;
    let mut timeout_ms: u64 = 30_000;
    let mut allow_bigger = false;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--size" => {
                size = parse_value(args, &mut index, "--size")?
                    .parse()
                    .map_err(|_| "invalid --size")?;
            }
            "--timeout-ms" => {
                timeout_ms = parse_value(args, &mut index, "--timeout-ms")?
                    .parse()
                    .map_err(|_| "invalid --timeout-ms")?;
            }
            "--allow-bigger" => allow_bigger = true,
            other if other.starts_with("--") => {
                return Err(format!("unknown option: {other} (see --help)"));
            }
            other => positional.push(other.to_string()),
        }
        index += 1;
    }

    if positional.len() != 2 {
        eprint!("{HELP}");
        return Ok(EXIT_USAGE);
    }
    if size == 0 || size > 4096 {
        return Err("--size must be between 1 and 4096".to_string());
    }

    let input = PathBuf::from(&positional[0]);
    let output = PathBuf::from(&positional[1]);
    let timeout = Duration::from_millis(timeout_ms);

    let mut flags = SIIGBF_THUMBNAILONLY;
    if allow_bigger {
        flags |= SIIGBF_BIGGERSIZEOK;
    }

    let started = Instant::now();
    let input_for_job = input.clone();
    let job = move |init: Result<f64, HRESULT>| -> ThumbOutcome {
        extract_thumbnail(&input_for_job, size, flags, init)
    };

    let sta = match on_sta_thread(timeout, job) {
        Ok(result) => result,
        Err(elapsed) => {
            println!("status: timeout");
            println!("input: {}", input.display());
            println!(
                "detail: no result from the STA worker within {} ms (waited {:.1} ms)",
                timeout_ms,
                elapsed.as_secs_f64() * 1000.0
            );
            return Ok(EXIT_TIMEOUT);
        }
    };
    let wall_until_worker_ms = started.elapsed().as_secs_f64() * 1000.0;
    let outcome = sta.value;

    match outcome {
        ThumbOutcome::Ok {
            width,
            height,
            source_bpp,
            alpha,
            alpha_mode,
            raw_center_bgra,
            rgba_center,
            rgba,
            timings,
        } => {
            let png_started = Instant::now();
            let png_bytes = encode_png(&output, width, height, &rgba)
                .map_err(|e| format!("failed to write {}: {e}", output.display()))?;
            let png_write_ms = ms(png_started.elapsed());

            println!("status: ok");
            println!("input: {}", input.display());
            println!("output: {}", output.display());
            println!("requested_size: {size}x{size}");
            println!("flags: {flags:?} (raw=0x{:02X})", flags.0);
            println!("bitmap: {width}x{height} source_bpp={source_bpp}");
            println!(
                "alpha: zero={} full={} partial={} partial_rgb_over_alpha={} -> {}",
                alpha.zero, alpha.full, alpha.partial, alpha.partial_rgb_over_alpha, alpha_mode
            );
            println!("center_pixel: raw_bgra={raw_center_bgra:?} rgba={rgba_center:?}");
            println!(
                "timings_ms: com_init={:.3} get_image={:.3} readbitmap={:.3} worker_total={:.3} wall_until_worker={:.3} png_write={:.3} total={:.3}",
                sta.init_ms,
                timings.get_image_ms,
                timings.read_ms,
                sta.worker_ms,
                wall_until_worker_ms,
                png_write_ms,
                ms(started.elapsed())
            );
            println!("png: {width}x{height} bytes={png_bytes}");
            Ok(EXIT_OK)
        }
        ThumbOutcome::NoThumbnail {
            stage,
            hr,
            message,
            get_image_ms,
        } => {
            println!("status: no-thumbnail");
            println!("input: {}", input.display());
            println!("stage: {stage}");
            println!("hresult: {}", format_hresult(hr));
            println!("message: {message}");
            println!(
                "timings_ms: com_init={:.3} get_image={:.3} worker_total={:.3} wall_until_worker={:.3}",
                sta.init_ms, get_image_ms, sta.worker_ms, wall_until_worker_ms
            );
            Ok(EXIT_NO_THUMBNAIL)
        }
        ThumbOutcome::Failure {
            stage,
            hr,
            message,
            get_image_ms,
        } => {
            println!("status: failure");
            println!("input: {}", input.display());
            println!("stage: {stage}");
            if let Some(hr) = hr {
                println!("hresult: {}", format_hresult(hr));
            }
            println!("message: {message}");
            println!(
                "timings_ms: com_init={:.3} get_image={:.3} worker_total={:.3} wall_until_worker={:.3}",
                sta.init_ms,
                get_image_ms.map_or(-1.0, |v| v),
                sta.worker_ms,
                wall_until_worker_ms
            );
            Ok(EXIT_FAILURE)
        }
    }
}

fn parse_value<'a>(args: &'a [String], index: &mut usize, name: &str) -> Result<&'a str, String> {
    *index += 1;
    args.get(*index)
        .map(String::as_str)
        .ok_or_else(|| format!("{name} requires a value"))
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

use std::os::windows::ffi::OsStrExt;

// ---------------------------------------------------------------------------
// COM / STA plumbing
// ---------------------------------------------------------------------------

struct StaOk<T> {
    value: T,
    init_ms: f64,
    worker_ms: f64,
}

fn on_sta_thread<T, F>(timeout: Duration, job: F) -> Result<StaOk<T>, Duration>
where
    T: Send + 'static,
    F: FnOnce(Result<f64, HRESULT>) -> T + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    let started = Instant::now();
    let spawn_result = thread::Builder::new()
        .name("FrameShelf.ShellThumbnails.STA".to_string())
        .spawn(move || {
            let init_started = Instant::now();
            // S_OK and S_FALSE both mean this thread is now in an STA and must call CoUninitialize.
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let init_ms = ms(init_started.elapsed());
            let init = if hr.is_ok() { Ok(init_ms) } else { Err(hr) };
            let value = job(init);
            if hr.is_ok() {
                unsafe { CoUninitialize() };
            }
            let worker_ms = ms(started.elapsed());
            let _ = tx.send(StaOk {
                value,
                init_ms,
                worker_ms,
            });
        });

    if let Err(error) = spawn_result {
        eprintln!("failed to spawn STA worker thread: {error}");
        return Err(Duration::ZERO);
    }

    match rx.recv_timeout(timeout) {
        Ok(result) => Ok(result),
        Err(RecvTimeoutError::Timeout) => Err(started.elapsed()),
        Err(RecvTimeoutError::Disconnected) => {
            eprintln!("STA worker thread panicked before sending a result");
            Err(started.elapsed())
        }
    }
}

// ---------------------------------------------------------------------------
// Extraction
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct AlphaStats {
    zero: usize,
    full: usize,
    partial: usize,
    partial_rgb_over_alpha: usize,
}

#[derive(Debug, Clone, Copy)]
struct Timings {
    get_image_ms: f64,
    read_ms: f64,
}

enum ThumbOutcome {
    Ok {
        width: u32,
        height: u32,
        source_bpp: u16,
        alpha: AlphaStats,
        alpha_mode: &'static str,
        raw_center_bgra: [u8; 4],
        rgba_center: [u8; 4],
        rgba: Vec<u8>,
        timings: Timings,
    },
    NoThumbnail {
        stage: &'static str,
        hr: HRESULT,
        message: String,
        get_image_ms: f64,
    },
    Failure {
        stage: &'static str,
        hr: Option<HRESULT>,
        message: String,
        get_image_ms: Option<f64>,
    },
}

/// `GetImage(SIIGBF_THUMBNAILONLY)` has no dedicated "no thumbnail" HRESULT; the Shell returns
/// generic failure codes when no thumbnail handler / cached thumbnail exists. Codes observed in
/// this spike for thumbnailable-but-no-thumbnail items are classified here as `NoThumbnail`.
/// Everything else is treated as a real failure and reported with its raw HRESULT.
fn is_no_thumbnail_hresult(hr: HRESULT) -> bool {
    matches!(
        hr.0 as u32,
        0x8004B200 // WTS_E_FAILEDEXTRACTION (observed for .txt, .unknownext and an empty .jpg)
            | 0x8004B201 // WTS_E_EXTRACTIONTIMEDOUT
            | 0x8004B202 // WTS_E_SURROGATEUNAVAILABLE
            | 0x8004B203 // WTS_E_FASTEXTRACTIONNOTSUPPORTED
            | 0x8004B204 // WTS_E_DATAFILEUNAVAILABLE
            | 0x8004B205 // WTS_E_EXTRACTIONPENDING
            | 0x8004B206 // WTS_E_EXTRACTIONBLOCKED
            | 0x8004B207 // WTS_E_NOSTORAGEPROVIDERTHUMBNAILHANDLER
            | 0x80004005 // E_FAIL
            | 0x80070002 // HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)
            | 0x80070032 // HRESULT_FROM_WIN32(ERROR_NOT_SUPPORTED)
            | 0x80004001 // E_NOTIMPL
    )
}

fn extract_thumbnail(
    input: &Path,
    size: u32,
    flags: SIIGBF,
    init: Result<f64, HRESULT>,
) -> ThumbOutcome {
    if let Err(hr) = init {
        return ThumbOutcome::Failure {
            stage: "CoInitializeEx(COINIT_APARTMENTTHREADED)",
            hr: Some(hr),
            message: "COM STA initialization failed".to_string(),
            get_image_ms: None,
        };
    }

    let wpath = wide(input);
    let item: IShellItemImageFactory =
        match unsafe { SHCreateItemFromParsingName(PCWSTR(wpath.as_ptr()), None::<&IBindCtx>) } {
            Ok(item) => item,
            Err(error) => {
                return ThumbOutcome::Failure {
                    stage: "SHCreateItemFromParsingName",
                    hr: Some(error.code()),
                    message: format!(
                        "Shell rejected the path (missing file, bad syntax or no shell item): {}",
                        error.message()
                    ),
                    get_image_ms: None,
                };
            }
        };

    let get_started = Instant::now();
    let bitmap = unsafe {
        item.GetImage(
            SIZE {
                cx: size as i32,
                cy: size as i32,
            },
            flags,
        )
    };
    let get_image_ms = ms(get_started.elapsed());

    let bitmap = match bitmap {
        Ok(bitmap) if !bitmap.0.is_null() => bitmap,
        Ok(_) => {
            return ThumbOutcome::NoThumbnail {
                stage: "GetImage",
                hr: HRESULT(0),
                message: "GetImage returned S_OK with a null HBITMAP".to_string(),
                get_image_ms,
            };
        }
        Err(error) => {
            let hr = error.code();
            let message = error.message();
            if is_no_thumbnail_hresult(hr) {
                return ThumbOutcome::NoThumbnail {
                    stage: "GetImage(SIIGBF_THUMBNAILONLY)",
                    hr,
                    message: format!(
                        "Shell has no thumbnail for this item ({})",
                        format_hresult(hr)
                    ),
                    get_image_ms,
                };
            }
            return ThumbOutcome::Failure {
                stage: "GetImage",
                hr: Some(hr),
                message,
                get_image_ms: Some(get_image_ms),
            };
        }
    };

    // DeleteObject must run on every path after GetImage succeeds.
    let guard = BitmapGuard(bitmap);
    let read_started = Instant::now();
    let read = unsafe { read_hbitmap_rgba(guard.0) };
    let read_ms = ms(read_started.elapsed());
    let timings = Timings {
        get_image_ms,
        read_ms,
    };

    match read {
        Ok(decoded) => ThumbOutcome::Ok {
            width: decoded.width,
            height: decoded.height,
            source_bpp: decoded.source_bpp,
            alpha: decoded.alpha,
            alpha_mode: decoded.alpha_mode,
            raw_center_bgra: decoded.raw_center_bgra,
            rgba_center: decoded.rgba_center,
            rgba: decoded.rgba,
            timings,
        },
        Err(message) => ThumbOutcome::Failure {
            stage: "HBITMAP -> RGBA",
            hr: None,
            message,
            get_image_ms: Some(get_image_ms),
        },
    }
}

struct BitmapGuard(HBITMAP);

impl Drop for BitmapGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.0.0));
        }
    }
}

struct DecodedBitmap {
    width: u32,
    height: u32,
    source_bpp: u16,
    alpha: AlphaStats,
    alpha_mode: &'static str,
    raw_center_bgra: [u8; 4],
    rgba_center: [u8; 4],
    rgba: Vec<u8>,
}

unsafe fn read_hbitmap_rgba(bitmap: HBITMAP) -> Result<DecodedBitmap, String> {
    let mut bm = BITMAP::default();
    let got = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut BITMAP as *mut c_void),
        )
    };
    if got == 0 {
        return Err(format!(
            "GetObjectW failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    if bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        return Err(format!(
            "HBITMAP has invalid dimensions {}x{}",
            bm.bmWidth, bm.bmHeight
        ));
    }
    let width = bm.bmWidth as u32;
    let height = bm.bmHeight as u32;
    if width > 16_384 || height > 16_384 {
        return Err(format!("HBITMAP too large: {width}x{height}"));
    }

    // Ask GDI for a top-down 32bpp BGRA copy. This works for both DDBs and DIB sections and for
    // 24bpp/32bpp sources; a negative biHeight gives top-down rows (no bottom-up flip needed).
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: bm.bmWidth,
        biHeight: -bm.bmHeight,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: width * height * 4,
        ..Default::default()
    };

    let hdc = unsafe { GetDC(None) };
    if hdc.0.is_null() {
        return Err(format!("GetDC failed: {}", std::io::Error::last_os_error()));
    }
    let mut buffer = vec![0u8; (width as usize) * (height as usize) * 4];
    let scanlines = unsafe {
        GetDIBits(
            hdc,
            bitmap,
            0,
            height,
            Some(buffer.as_mut_ptr() as *mut c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    unsafe { ReleaseDC(None, hdc) };
    if scanlines == 0 {
        return Err(format!(
            "GetDIBits failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    if scanlines as u32 != height {
        return Err(format!(
            "GetDIBits copied {scanlines} of {height} scanlines"
        ));
    }

    let source_bpp = bm.bmBitsPixel;
    let pixels = (width as usize) * (height as usize);
    let mut zero = 0usize;
    let mut full = 0usize;
    let mut partial = 0usize;
    for pixel in buffer.chunks_exact_mut(4) {
        match pixel[3] {
            0 => zero += 1,
            255 => full += 1,
            _ => partial += 1,
        }
    }
    let center_index = ((height / 2) as usize * width as usize + (width / 2) as usize) * 4;
    let raw_center_bgra = [
        buffer[center_index],
        buffer[center_index + 1],
        buffer[center_index + 2],
        buffer[center_index + 3],
    ];

    // Shell thumbnail bitmaps are 32bpp BGRA. Some handlers (and 24bpp sources) leave the alpha
    // byte at 0 for every pixel: treat that as fully opaque. Otherwise the channels are copied
    // as-is: measurements on this machine show the Shell returns STRAIGHT (non-premultiplied)
    // alpha for semi-transparent PNGs (e.g. RGBA(100,150,200,128) comes back unchanged), so
    // un-premultiplying would corrupt the colors. Count partial-alpha pixels whose color channel
    // exceeds alpha; a non-zero count is direct evidence that the data is not premultiplied.
    let mut partial_rgb_over_alpha = 0usize;
    let alpha_mode;
    if source_bpp <= 24 || zero == pixels {
        alpha_mode = "opaque (all alpha bytes were 0 -> forced to 255)";
        for pixel in buffer.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    } else if partial > 0 {
        alpha_mode = "kept as straight alpha (channels copied as-is, not premultiplied)";
        for pixel in buffer.chunks_exact(4) {
            let a = pixel[3];
            if a > 0 && a < 255 && (pixel[0] > a || pixel[1] > a || pixel[2] > a) {
                partial_rgb_over_alpha += 1;
            }
        }
    } else {
        alpha_mode = "opaque (alpha is 0 or 255 only)";
    }
    let alpha = AlphaStats {
        zero,
        full,
        partial,
        partial_rgb_over_alpha,
    };

    // BGRA -> RGBA in place.
    for pixel in buffer.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let rgba_center = [
        buffer[center_index],
        buffer[center_index + 1],
        buffer[center_index + 2],
        buffer[center_index + 3],
    ];

    Ok(DecodedBitmap {
        width,
        height,
        source_bpp,
        alpha,
        alpha_mode,
        raw_center_bgra,
        rgba_center,
        rgba: buffer,
    })
}

fn encode_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<usize, String> {
    let file = File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    let bytes = std::fs::metadata(path).map_err(|e| e.to_string())?.len() as usize;
    Ok(bytes)
}

fn format_hresult(hr: HRESULT) -> String {
    let code = hr.0 as u32;
    let mut text = format!("0x{code:08X}");
    if let Some(name) = known_hresult_name(code) {
        text.push_str(&format!(" {name}"));
    }
    if let Some(win32) = win32_code_from_hresult(code) {
        text.push_str(&format!(" (HRESULT_FROM_WIN32({win32}))"));
    }
    let error = windows::core::Error::from_hresult(hr);
    let message = error.message();
    if !message.is_empty() {
        text.push_str(": ");
        text.push_str(message.trim());
    }
    text
}

fn known_hresult_name(code: u32) -> Option<&'static str> {
    Some(match code {
        0x8004B200 => "WTS_E_FAILEDEXTRACTION",
        0x8004B201 => "WTS_E_EXTRACTIONTIMEDOUT",
        0x8004B202 => "WTS_E_SURROGATEUNAVAILABLE",
        0x8004B203 => "WTS_E_FASTEXTRACTIONNOTSUPPORTED",
        0x8004B204 => "WTS_E_DATAFILEUNAVAILABLE",
        0x8004B205 => "WTS_E_EXTRACTIONPENDING",
        0x8004B206 => "WTS_E_EXTRACTIONBLOCKED",
        0x8004B207 => "WTS_E_NOSTORAGEPROVIDERTHUMBNAILHANDLER",
        0x80004005 => "E_FAIL",
        0x80004001 => "E_NOTIMPL",
        0x80004003 => "E_POINTER",
        0x80070002 => "ERROR_FILE_NOT_FOUND",
        0x80070003 => "ERROR_PATH_NOT_FOUND",
        0x80070005 => "ERROR_ACCESS_DENIED",
        0x80070020 => "ERROR_SHARING_VIOLATION",
        0x80070057 => "E_INVALIDARG",
        0x800401F0 => "CO_E_NOTINITIALIZED",
        0x80010106 => "RPC_E_CHANGED_MODE",
        _ => return None,
    })
}

fn win32_code_from_hresult(code: u32) -> Option<u32> {
    if code & 0xFFFF_0000 == 0x8007_0000 {
        Some(code & 0xFFFF)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// UI-thread blocking experiment
// ---------------------------------------------------------------------------

const PROBE_TIMEOUT_MS: u32 = 1000;

struct ProbeStats {
    probes: usize,
    timeouts: usize,
    median_ms: f64,
    max_ms: f64,
}

struct ProbeSession {
    stop: Arc<AtomicBool>,
    stats: mpsc::Receiver<ProbeStats>,
}

static PROBE_CLASS_SEQ: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn probe_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

struct ProbeWindow {
    hwnd: HWND,
    hinstance: HINSTANCE,
    class_name: Vec<u16>,
}

impl Drop for ProbeWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = windows::Win32::UI::WindowsAndMessaging::UnregisterClassW(
                PCWSTR(self.class_name.as_ptr()),
                Some(self.hinstance),
            );
        }
    }
}

fn create_probe_window() -> Result<ProbeWindow, String> {
    let hmodule = unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?;
    let hinstance = HINSTANCE(hmodule.0);
    let seq = PROBE_CLASS_SEQ.fetch_add(1, Ordering::Relaxed);
    let class_name: Vec<u16> = format!("FrameShelfSpikeProbe.{}.{}", std::process::id(), seq)
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let wc = WNDCLASSW {
        style: WNDCLASS_STYLES(0),
        lpfnWndProc: Some(probe_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: Default::default(),
        hCursor: Default::default(),
        hbrBackground: Default::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
    };
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(format!(
            "RegisterClassW failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinstance),
            None,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(error) => {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::UnregisterClassW(
                    PCWSTR(class_name.as_ptr()),
                    Some(hinstance),
                );
            }
            return Err(format!("CreateWindowExW failed: {error}"));
        }
    };
    Ok(ProbeWindow {
        hwnd,
        hinstance,
        class_name,
    })
}

fn pump_once(sleep_ms: u64) {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if sleep_ms > 0 {
        thread::sleep(Duration::from_millis(sleep_ms));
    }
}

fn pump_for(duration: Duration) {
    let start = Instant::now();
    while start.elapsed() < duration {
        pump_once(1);
    }
}

fn start_probe(hwnd_addr: usize) -> ProbeSession {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_worker = Arc::clone(&stop);
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("FrameShelf.Spike.Probe".to_string())
        .spawn(move || {
            let hwnd = HWND(hwnd_addr as *mut c_void);
            let mut latencies: Vec<f64> = Vec::new();
            let mut timeouts = 0usize;
            while !stop_worker.load(Ordering::Relaxed) {
                let started = Instant::now();
                let mut result: usize = 0;
                let ok = unsafe {
                    SendMessageTimeoutW(
                        hwnd,
                        WM_NULL,
                        WPARAM(0),
                        LPARAM(0),
                        SMTO_ABORTIFHUNG,
                        PROBE_TIMEOUT_MS,
                        Some(&mut result),
                    )
                };
                let elapsed = ms(started.elapsed());
                if ok.0 == 0 {
                    timeouts += 1;
                }
                latencies.push(elapsed);
                thread::sleep(Duration::from_millis(5));
            }
            latencies.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let median_ms = latencies.get(latencies.len() / 2).copied().unwrap_or(0.0);
            let max_ms = latencies.last().copied().unwrap_or(0.0);
            let _ = tx.send(ProbeStats {
                probes: latencies.len(),
                timeouts,
                median_ms,
                max_ms,
            });
        })
        .expect("spawn probe thread");
    ProbeSession { stop, stats: rx }
}

impl ProbeSession {
    fn finish(self) -> ProbeStats {
        self.stop.store(true, Ordering::Relaxed);
        // Keep pumping while waiting for the watchdog to exit, otherwise the watchdog's last
        // in-flight SendMessageTimeoutW would time out simply because we stopped pumping here.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            pump_once(0);
            match self.stats.recv_timeout(Duration::from_millis(2)) {
                Ok(stats) => return stats,
                Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => continue,
                Err(_) => {
                    return ProbeStats {
                        probes: 0,
                        timeouts: 0,
                        median_ms: 0.0,
                        max_ms: 0.0,
                    };
                }
            }
        }
    }
}

fn ui_check_command(args: &[String]) -> Result<i32, String> {
    let mut positional: Vec<String> = Vec::new();
    let mut size: u32 = 480;
    let mut iterations: u32 = 20;
    let mut timeout_ms: u64 = 30_000;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--size" => {
                size = parse_value(args, &mut index, "--size")?
                    .parse()
                    .map_err(|_| "invalid --size")?;
            }
            "--iterations" => {
                iterations = parse_value(args, &mut index, "--iterations")?
                    .parse()
                    .map_err(|_| "invalid --iterations")?;
            }
            "--timeout-ms" => {
                timeout_ms = parse_value(args, &mut index, "--timeout-ms")?
                    .parse()
                    .map_err(|_| "invalid --timeout-ms")?;
            }
            other if other.starts_with("--") => return Err(format!("unknown option: {other}")),
            other => positional.push(other.to_string()),
        }
        index += 1;
    }
    if positional.len() != 1 {
        eprint!("{HELP}");
        return Ok(EXIT_USAGE);
    }
    if size == 0 || iterations == 0 {
        return Err("--size and --iterations must be > 0".to_string());
    }

    let input = PathBuf::from(&positional[0]);
    println!("input: {}", input.display());
    println!("requested_size: {size}x{size}");
    println!("iterations_per_phase: {iterations}");
    println!("flags: SIIGBF_THUMBNAILONLY (0x08)");
    println!(
        "probe: SendMessageTimeoutW(WM_NULL, timeout={PROBE_TIMEOUT_MS} ms) from watchdog thread"
    );

    // This is the simulated UI thread: it pumps messages while idle.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if hr.is_err() {
        return Err(format!(
            "CoInitializeEx on main thread failed: {}",
            format_hresult(hr)
        ));
    }

    // Phase A: call GetImage directly on the message-pumping UI thread.
    let window = create_probe_window()?;
    let session = start_probe(window.hwnd.0 as usize);
    pump_for(Duration::from_millis(300));
    let phase_a_started = Instant::now();
    let mut ok_a = 0u32;
    let mut err_a: Option<HRESULT> = None;
    for _ in 0..iterations {
        match fetch_bitmap_direct(&input, size, SIIGBF_THUMBNAILONLY) {
            Ok(bitmap) => {
                ok_a += 1;
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(bitmap.0));
                }
            }
            Err(hr) => {
                err_a = Some(hr);
                break;
            }
        }
    }
    let phase_a_action_ms = ms(phase_a_started.elapsed());
    pump_for(Duration::from_millis(300));
    let stats_a = session.finish();
    drop(window);
    println!("phase_a_on_ui_thread:");
    println!(
        "  calls_ok: {ok_a}/{iterations} first_error: {}",
        err_a.map_or("none".to_string(), format_hresult)
    );
    println!("  blocking_call_total_ms: {phase_a_action_ms:.3}");
    println!(
        "  ui_probe_ms: samples={} timeouts={} median={:.3} max={:.3}",
        stats_a.probes, stats_a.timeouts, stats_a.median_ms, stats_a.max_ms
    );

    // Phase B: same calls on a dedicated STA worker; UI thread keeps pumping messages.
    let window = create_probe_window()?;
    let session = start_probe(window.hwnd.0 as usize);
    pump_for(Duration::from_millis(300));
    let input_for_job = input.clone();
    let job = move |init: Result<f64, HRESULT>| -> Result<u32, String> {
        init.map_err(|hr| format!("CoInitializeEx failed: {}", format_hresult(hr)))?;
        let mut ok = 0u32;
        for _ in 0..iterations {
            let bitmap = fetch_bitmap_direct(&input_for_job, size, SIIGBF_THUMBNAILONLY)
                .map_err(|hr| format!("GetImage failed: {}", format_hresult(hr)))?;
            ok += 1;
            unsafe {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
            }
        }
        Ok(ok)
    };
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("FrameShelf.ShellThumbnails.STA.PhaseB".to_string())
        .spawn(move || {
            let started = Instant::now();
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let result = if hr.is_ok() {
                let value = job(Ok(0.0));
                unsafe { CoUninitialize() };
                value
            } else {
                Err(format!("CoInitializeEx failed: {}", format_hresult(hr)))
            };
            let _ = tx.send((result, ms(started.elapsed())));
        })
        .map_err(|e| e.to_string())?;

    let wait_started = Instant::now();
    let mut phase_b_action_ms = 0.0;
    let phase_b_result = loop {
        pump_once(0);
        match rx.recv_timeout(Duration::from_millis(2)) {
            Ok((result, elapsed)) => {
                phase_b_action_ms = elapsed;
                break result;
            }
            Err(RecvTimeoutError::Timeout) => {
                if wait_started.elapsed() > Duration::from_millis(timeout_ms) {
                    break Err(format!("STA worker timed out after {timeout_ms} ms"));
                }
            }
            Err(RecvTimeoutError::Disconnected) => break Err("STA worker disconnected".to_string()),
        }
    };
    pump_for(Duration::from_millis(300));
    let stats_b = session.finish();
    drop(window);
    println!("phase_b_on_dedicated_sta_worker:");
    match phase_b_result {
        Ok(ok) => println!("  calls_ok: {ok}/{iterations}"),
        Err(message) => println!("  error: {message}"),
    }
    println!("  blocking_call_total_ms: {phase_b_action_ms:.3}");
    println!(
        "  ui_probe_ms: samples={} timeouts={} median={:.3} max={:.3}",
        stats_b.probes, stats_b.timeouts, stats_b.median_ms, stats_b.max_ms
    );

    unsafe { CoUninitialize() };
    Ok(EXIT_OK)
}

fn fetch_bitmap_direct(input: &Path, size: u32, flags: SIIGBF) -> Result<HBITMAP, HRESULT> {
    let wpath = wide(input);
    let item: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(PCWSTR(wpath.as_ptr()), None::<&IBindCtx>) }
            .map_err(|e| e.code())?;
    unsafe {
        item.GetImage(
            SIZE {
                cx: size as i32,
                cy: size as i32,
            },
            flags,
        )
    }
    .map_err(|e| e.code())
}
