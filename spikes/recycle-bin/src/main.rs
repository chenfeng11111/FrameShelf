//! Phase 0 spike: move files/directories to the Windows Recycle Bin with `IFileOperation`
//! (primary) or `SHFileOperationW` (fallback).
//!
//! Usage:
//!   recycle-bin <path> [--method ifileoperation|shfileoperation] [--apartment sta|mta|none]
//!                      [--timeout-ms 30000]
//!   recycle-bin self-test <dir-under-temp> [--timeout-ms 30000]
//!   recycle-bin --help
//!
//! Exit codes:
//!   0  recycled (or all self-test expectations met)
//!   1  failure (operation error, unexpected HRESULT/Win32 code, aborted, self-test mismatch)
//!   3  timed out waiting for the STA worker thread
//!   4  usage error

use std::fs::{self, OpenOptions};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IBindCtx,
};
use windows::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FileOperation,
    IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
    SHCreateItemFromParsingName, SHFILEOPSTRUCTW, SHFileOperationW,
};
use windows::core::{HRESULT, PCWSTR, Ref};

const EXIT_OK: i32 = 0;
const EXIT_FAILURE: i32 = 1;
const EXIT_TIMEOUT: i32 = 3;
const EXIT_USAGE: i32 = 4;

const HELP: &str = "\
spike-recycle-bin - send files/directories to the Windows Recycle Bin

USAGE:
    spike-recycle-bin <path> [OPTIONS]
    spike-recycle-bin self-test <dir-under-temp> [OPTIONS]
    spike-recycle-bin --help

OPTIONS:
    --method <m>         ifileoperation (default) or shfileoperation
    --apartment <a>      sta (default), mta, or none (skip CoInitializeEx; experiment only)
    --timeout-ms <ms>    Timeout for the dedicated worker thread (default: 30000)
    -h, --help           Show this help

NOTES:
    Every operation runs on a freshly spawned worker thread that calls
    CoInitializeEx(COINIT_APARTMENTTHREADED) and CoUninitialize, because IFileOperation is
    documented to require a single-threaded apartment. The caller waits on a channel with a
    timeout so a hung Shell extension cannot block the process forever.

    IFileOperation flags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT.
    SHFileOperationW uses the same flags packed into its u16 fFlags field.

    `self-test <dir>` only operates inside the given directory, which must be located under
    %TEMP%. It creates disposable files/directories there and moves them to the Recycle Bin:
    normal file, directory tree, locked file (exclusive handle in this process), missing path,
    and observational runs with MTA / without COM initialization. Never point it at real data.

EXIT CODES:
    0 success / all self-test expectations met
    1 failure / self-test mismatch
    3 timeout
    4 usage error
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

    if args[0] == "self-test" {
        return self_test_command(&args[1..]);
    }

    let mut positional: Vec<String> = Vec::new();
    let mut method = Method::IfileOperation;
    let mut apartment = Apartment::Sta;
    let mut timeout_ms: u64 = 30_000;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--method" => {
                let value = parse_value(args, &mut index, "--method")?;
                method = Method::parse(value).ok_or_else(|| format!("unknown method: {value}"))?;
            }
            "--apartment" => {
                let value = parse_value(args, &mut index, "--apartment")?;
                apartment =
                    Apartment::parse(value).ok_or_else(|| format!("unknown apartment: {value}"))?;
            }
            "--timeout-ms" => {
                timeout_ms = parse_value(args, &mut index, "--timeout-ms")?
                    .parse()
                    .map_err(|_| "invalid --timeout-ms")?;
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown option: {other} (see --help)"));
            }
            other => positional.push(other.to_string()),
        }
        index += 1;
    }

    if positional.len() != 1 {
        eprint!("{HELP}");
        return Ok(EXIT_USAGE);
    }

    let path = PathBuf::from(&positional[0]);
    let existed_before = path.exists();
    let report = recycle_on_worker(&path, method, apartment, Duration::from_millis(timeout_ms));

    println!("path: {}", path.display());
    println!("method: {}", method.as_str());
    println!("apartment: {}", apartment.as_str());
    println!(
        "flags: {} (0x{:04X})",
        flags_description(method),
        flags_value(method)
    );
    println!("exists_before: {existed_before}");

    match report {
        Err(elapsed) => {
            println!("status: timeout");
            println!(
                "detail: no result within {timeout_ms} ms (waited {:.1} ms)",
                elapsed.as_secs_f64() * 1000.0
            );
            println!("exists_after: {}", path.exists());
            Ok(EXIT_TIMEOUT)
        }
        Ok(report) => {
            let ok = report.result.is_ok();
            print_report_details(&report);
            println!("status: {}", if ok { "ok" } else { "failure" });
            if let Err(error) = &report.result {
                for line in describe_error(error) {
                    println!("error: {line}");
                }
            }
            println!("exists_after: {}", path.exists());
            Ok(if ok { EXIT_OK } else { EXIT_FAILURE })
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

/// NUL-terminated UTF-16 string for PCWSTR APIs. Forgetting the trailing NUL makes
/// `SHCreateItemFromParsingName` read past the buffer and fail intermittently, depending on
/// whatever happens to follow the allocation on the heap.
fn wide_os(value: &std::ffi::OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// CLI enums
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    IfileOperation,
    ShFileOperation,
}

impl Method {
    fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "ifileoperation" | "ifo" => Some(Self::IfileOperation),
            "shfileoperation" | "shfo" => Some(Self::ShFileOperation),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::IfileOperation => "ifileoperation",
            Self::ShFileOperation => "shfileoperation",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Apartment {
    Sta,
    Mta,
    None,
}

impl Apartment {
    fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "sta" => Some(Self::Sta),
            "mta" => Some(Self::Mta),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Sta => "sta",
            Self::Mta => "mta",
            Self::None => "none",
        }
    }
}

// FOF_ALLOWUNDO(0x0040) | FOF_NOCONFIRMATION(0x0010) | FOF_NOERRORUI(0x0400) | FOF_SILENT(0x0004)
fn flags_value(_method: Method) -> u32 {
    (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_NOERRORUI.0 | FOF_SILENT.0) as u32
}

fn flags_description(method: Method) -> &'static str {
    match method {
        Method::IfileOperation => "FOF_ALLOWUNDO|FOF_NOCONFIRMATION|FOF_NOERRORUI|FOF_SILENT",
        Method::ShFileOperation => "FOF_ALLOWUNDO|FOF_NOCONFIRMATION|FOF_NOERRORUI|FOF_SILENT",
    }
}

// ---------------------------------------------------------------------------
// Worker thread and operation
// ---------------------------------------------------------------------------

struct RecycleSuccess {
    op_ms: f64,
}

enum RecycleError {
    Spawn(String),
    ComInit {
        hr: HRESULT,
    },
    HResult {
        stage: &'static str,
        hr: HRESULT,
    },
    Aborted {
        stage: &'static str,
    },
    ShFileOp {
        stage: &'static str,
        code: i32,
        aborted: bool,
    },
}

struct RecycleReport {
    result: Result<RecycleSuccess, RecycleError>,
    init_hr: Option<HRESULT>,
    init_ms: f64,
    worker_ms: f64,
}

fn recycle_on_worker(
    path: &Path,
    method: Method,
    apartment: Apartment,
    timeout: Duration,
) -> Result<RecycleReport, Duration> {
    let (tx, rx) = mpsc::channel();
    let path = path.to_path_buf();
    let started = Instant::now();

    let spawn_result = thread::Builder::new()
        .name("FrameShelf.RecycleBin.Worker".to_string())
        .spawn(move || {
            let init_started = Instant::now();
            let mut initialized = false;
            let mut init_hr = None;
            match apartment {
                Apartment::Sta | Apartment::Mta => {
                    let coinit = if apartment == Apartment::Sta {
                        COINIT_APARTMENTTHREADED
                    } else {
                        COINIT_MULTITHREADED
                    };
                    let hr = unsafe { CoInitializeEx(None, coinit) };
                    if hr.is_ok() {
                        initialized = true;
                    } else {
                        init_hr = Some(hr);
                    }
                }
                Apartment::None => {}
            }
            let init_ms = ms(init_started.elapsed());

            let result = if apartment != Apartment::None && !initialized {
                Err(RecycleError::ComInit {
                    hr: init_hr.unwrap_or(HRESULT(0)),
                })
            } else {
                run_operation(&path, method)
            };

            if initialized {
                unsafe { CoUninitialize() };
            }
            let worker_ms = ms(started.elapsed());
            let _ = tx.send(RecycleReport {
                result,
                init_hr,
                init_ms,
                worker_ms,
            });
        });

    if let Err(error) = spawn_result {
        // Report the spawn failure through a synthetic report rather than a timeout.
        return Ok(RecycleReport {
            result: Err(RecycleError::Spawn(error.to_string())),
            init_hr: None,
            init_ms: 0.0,
            worker_ms: ms(started.elapsed()),
        });
    }

    match rx.recv_timeout(timeout) {
        Ok(report) => Ok(report),
        Err(RecvTimeoutError::Timeout) => Err(started.elapsed()),
        Err(RecvTimeoutError::Disconnected) => Ok(RecycleReport {
            result: Err(RecycleError::Spawn(
                "worker thread panicked before reporting a result".to_string(),
            )),
            init_hr: None,
            init_ms: 0.0,
            worker_ms: ms(started.elapsed()),
        }),
    }
}

fn run_operation(path: &Path, method: Method) -> Result<RecycleSuccess, RecycleError> {
    match method {
        Method::IfileOperation => run_ifile_operation(path),
        Method::ShFileOperation => run_shfile_operation(path),
    }
}

#[derive(Default)]
struct DeleteSinkState {
    post_delete_hr: Option<HRESULT>,
    finish_hr: Option<HRESULT>,
}

/// Minimal `IFileOperationProgressSink`: with `FOF_NOERRORUI` the top-level IFileOperation calls
/// only report "aborted" as a boolean, so the per-item HRESULT is captured from PostDeleteItem
/// (and FinishOperations) to map a locked file to a concrete, readable error code.
#[windows::core::implement(IFileOperationProgressSink)]
struct DeleteSink {
    state: Arc<Mutex<DeleteSinkState>>,
}

impl IFileOperationProgressSink_Impl for DeleteSink_Impl {
    fn StartOperations(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn FinishOperations(&self, hrresult: HRESULT) -> windows::core::Result<()> {
        if let Ok(mut state) = self.state.lock() {
            state.finish_hr = Some(hrresult);
        }
        Ok(())
    }

    fn PreRenameItem(
        &self,
        _dwflags: u32,
        _psiitem: Ref<IShellItem>,
        _psznewname: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PostRenameItem(
        &self,
        _dwflags: u32,
        _psiitem: Ref<IShellItem>,
        _psznewname: &PCWSTR,
        _hrrename: HRESULT,
        _psinewlycreated: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PreMoveItem(
        &self,
        _dwflags: u32,
        _psiitem: Ref<IShellItem>,
        _psidestinationfolder: Ref<IShellItem>,
        _psznewname: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PostMoveItem(
        &self,
        _dwflags: u32,
        _psiitem: Ref<IShellItem>,
        _psidestinationfolder: Ref<IShellItem>,
        _psznewname: &PCWSTR,
        _hrmove: HRESULT,
        _psinewlycreated: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PreCopyItem(
        &self,
        _dwflags: u32,
        _psiitem: Ref<IShellItem>,
        _psidestinationfolder: Ref<IShellItem>,
        _psznewname: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PostCopyItem(
        &self,
        _dwflags: u32,
        _psiitem: Ref<IShellItem>,
        _psidestinationfolder: Ref<IShellItem>,
        _psznewname: &PCWSTR,
        _hrcopy: HRESULT,
        _psinewlycreated: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PreDeleteItem(&self, _dwflags: u32, _psiitem: Ref<IShellItem>) -> windows::core::Result<()> {
        Ok(())
    }

    fn PostDeleteItem(
        &self,
        _dwflags: u32,
        _psiitem: Ref<IShellItem>,
        hrdelete: HRESULT,
        _psinewlycreated: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        if let Ok(mut state) = self.state.lock() {
            state.post_delete_hr = Some(hrdelete);
        }
        Ok(())
    }

    fn PreNewItem(
        &self,
        _dwflags: u32,
        _psidestinationfolder: Ref<IShellItem>,
        _psznewname: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PostNewItem(
        &self,
        _dwflags: u32,
        _psidestinationfolder: Ref<IShellItem>,
        _psznewname: &PCWSTR,
        _psztemplatename: &PCWSTR,
        _dwfileattributes: u32,
        _hrnew: HRESULT,
        _psinewitem: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn UpdateProgress(&self, _iworktotal: u32, _iworksofar: u32) -> windows::core::Result<()> {
        Ok(())
    }

    fn ResetTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn PauseTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn ResumeTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
}

fn run_ifile_operation(path: &Path) -> Result<RecycleSuccess, RecycleError> {
    let started = Instant::now();
    let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT;

    unsafe {
        let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)
            .map_err(|error| RecycleError::HResult {
                stage: "CoCreateInstance(CLSID_FileOperation)",
                hr: error.code(),
            })?;

        operation
            .SetOperationFlags(flags)
            .map_err(|error| RecycleError::HResult {
                stage: "IFileOperation::SetOperationFlags",
                hr: error.code(),
            })?;

        let wpath = wide_os(path.as_os_str());
        // For a missing path this returns HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND) before any
        // operation is queued, which gives a clear "path does not exist" error.
        let item: IShellItem =
            SHCreateItemFromParsingName(PCWSTR(wpath.as_ptr()), None::<&IBindCtx>).map_err(
                |error| RecycleError::HResult {
                    stage: "SHCreateItemFromParsingName(IShellItem)",
                    hr: error.code(),
                },
            )?;

        let sink_state = Arc::new(Mutex::new(DeleteSinkState::default()));
        let sink: IFileOperationProgressSink = DeleteSink {
            state: Arc::clone(&sink_state),
        }
        .into();

        operation
            .DeleteItem(&item, &sink)
            .map_err(|error| RecycleError::HResult {
                stage: "IFileOperation::DeleteItem",
                hr: error.code(),
            })?;

        // PerformOperations is synchronous and blocks this thread until the Shell finishes
        // queueing/moving the item(s) into the Recycle Bin.
        operation
            .PerformOperations()
            .map_err(|error| RecycleError::HResult {
                stage: "IFileOperation::PerformOperations",
                hr: error.code(),
            })?;

        let aborted = operation
            .GetAnyOperationsAborted()
            .map_err(|error| RecycleError::HResult {
                stage: "IFileOperation::GetAnyOperationsAborted",
                hr: error.code(),
            })?
            .as_bool();

        if aborted {
            // Top-level API only says "aborted"; prefer the per-item HRESULT from the sink.
            let (post_delete_hr, finish_hr) = {
                let state = sink_state.lock().expect("sink state poisoned");
                (state.post_delete_hr, state.finish_hr)
            };
            if let Some(hr) = post_delete_hr.filter(|hr| hr.is_err()) {
                return Err(RecycleError::HResult {
                    stage: "IFileOperation::PostDeleteItem(hrStatus)",
                    hr,
                });
            }
            if let Some(hr) = finish_hr.filter(|hr| hr.is_err()) {
                return Err(RecycleError::HResult {
                    stage: "IFileOperation::FinishOperations(hrResult)",
                    hr,
                });
            }
            return Err(RecycleError::Aborted {
                stage: "IFileOperation::GetAnyOperationsAborted",
            });
        }
    }

    Ok(RecycleSuccess {
        op_ms: ms(started.elapsed()),
    })
}

fn run_shfile_operation(path: &Path) -> Result<RecycleSuccess, RecycleError> {
    let started = Instant::now();

    // pFrom must be a double-NUL-terminated list of paths.
    let mut from = wide_os(path.as_os_str());
    from.push(0);
    from.push(0);

    let mut info = SHFILEOPSTRUCTW {
        hwnd: windows::Win32::Foundation::HWND(std::ptr::null_mut()),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: flags_value(Method::ShFileOperation) as u16,
        ..Default::default()
    };

    let code = unsafe { SHFileOperationW(&mut info) };
    let aborted = info.fAnyOperationsAborted.as_bool();
    if code != 0 {
        return Err(RecycleError::ShFileOp {
            stage: "SHFileOperationW(FO_DELETE)",
            code,
            aborted,
        });
    }
    if aborted {
        return Err(RecycleError::Aborted {
            stage: "SHFILEOPSTRUCTW::fAnyOperationsAborted",
        });
    }

    Ok(RecycleSuccess {
        op_ms: ms(started.elapsed()),
    })
}

// ---------------------------------------------------------------------------
// Error formatting
// ---------------------------------------------------------------------------

fn format_hresult(hr: HRESULT) -> String {
    let code = hr.0 as u32;
    let mut text = format!("0x{code:08X}");
    if let Some(name) = known_hresult_name(code) {
        text.push_str(&format!(" {name}"));
    }
    if code & 0xFFFF_0000 == 0x8007_0000 {
        text.push_str(&format!(" (HRESULT_FROM_WIN32({}))", code & 0xFFFF));
    }
    let message = windows::core::Error::from_hresult(hr).message();
    if !message.is_empty() {
        text.push_str(": ");
        text.push_str(message.trim());
    }
    text
}

fn format_win32_code(code: i32) -> String {
    let unsigned = code as u32;
    let mut text = format!("{unsigned}");
    if let Some(name) = known_win32_name(unsigned) {
        text.push_str(&format!(" ({name})"));
    }
    // System message from FormatMessageW via HRESULT_FROM_WIN32.
    let hr = HRESULT(0x8007_0000u32.wrapping_add(unsigned) as i32);
    let message = windows::core::Error::from_hresult(hr).message();
    if !message.is_empty() {
        text.push_str(": ");
        text.push_str(message.trim());
    }
    text
}

fn known_win32_name(code: u32) -> Option<&'static str> {
    Some(match code {
        2 => "ERROR_FILE_NOT_FOUND",
        3 => "ERROR_PATH_NOT_FOUND",
        5 => "ERROR_ACCESS_DENIED",
        32 => "ERROR_SHARING_VIOLATION",
        33 => "ERROR_LOCK_VIOLATION",
        123 => "ERROR_INVALID_NAME",
        161 => "ERROR_BAD_PATHNAME",
        1223 => "ERROR_CANCELLED",
        _ => return None,
    })
}

fn known_hresult_name(code: u32) -> Option<&'static str> {
    Some(match code {
        0x00000000 => "S_OK",
        0x80004001 => "E_NOTIMPL",
        0x80004003 => "E_POINTER",
        0x80004005 => "E_FAIL",
        0x800401F0 => "CO_E_NOTINITIALIZED",
        0x80010106 => "RPC_E_CHANGED_MODE",
        0x80070002 => "ERROR_FILE_NOT_FOUND",
        0x80070003 => "ERROR_PATH_NOT_FOUND",
        0x80070005 => "ERROR_ACCESS_DENIED",
        0x80070020 => "ERROR_SHARING_VIOLATION",
        0x80070057 => "E_INVALIDARG",
        // Shell copy-engine errors from the Windows SDK header sherrors.h.
        0x80270020 => "COPYENGINE_E_ROOT_DIR_DEST",
        0x80270021 => "COPYENGINE_E_ACCESS_DENIED_SRC",
        0x80270022 => "COPYENGINE_E_ACCESS_DENIED_DEST",
        0x80270023 => "COPYENGINE_E_PATH_NOT_FOUND_SRC",
        0x80270024 => "COPYENGINE_E_PATH_NOT_FOUND_DEST",
        0x80270027 => "COPYENGINE_E_SHARING_VIOLATION_SRC",
        0x80270028 => "COPYENGINE_E_SHARING_VIOLATION_DEST",
        _ => return None,
    })
}

/// Human-readable explanation of an error, including the stage that produced it and the
/// mapping from HRESULT / Win32 code to a readable reason.
fn describe_error(error: &RecycleError) -> Vec<String> {
    match error {
        RecycleError::Spawn(message) => vec![format!("thread spawn failed: {message}")],
        RecycleError::ComInit { hr } => vec![
            format!("stage: CoInitializeEx"),
            format!("code: {}", format_hresult(*hr)),
            "hint: the worker thread could not enter a COM apartment".to_string(),
        ],
        RecycleError::HResult { stage, hr } => {
            let code = hr.0 as u32;
            let reason = if matches!(code, 0x80070002 | 0x80070003 | 0x80270023 | 0x80270024) {
                "the path does not exist or is not reachable (missing file/directory)"
            } else if matches!(code, 0x80070020 | 0x80270027 | 0x80270028) {
                "the file is in use by another process (sharing violation)"
            } else if matches!(code, 0x80070005 | 0x80270021 | 0x80270022) {
                "access denied"
            } else if code == 0x800401F0 {
                "COM is not initialized on this thread (CO_E_NOTINITIALIZED)"
            } else if code == 0x80010106 {
                "the thread is already in a different COM apartment (RPC_E_CHANGED_MODE)"
            } else {
                "Shell reported an error"
            };
            vec![
                format!("stage: {stage}"),
                format!("code: {}", format_hresult(*hr)),
                format!("reason: {reason}"),
            ]
        }
        RecycleError::Aborted { stage } => vec![
            format!("stage: {stage}"),
            "reason: Shell reported the operation was aborted (no HRESULT; see GetAnyOperationsAborted / fAnyOperationsAborted)".to_string(),
        ],
        RecycleError::ShFileOp {
            stage,
            code,
            aborted,
        } => {
            let reason = match *code {
                2 | 3 => "the path does not exist or is not reachable (missing file/directory)",
                32 | 33 => "the file is in use by another process (sharing violation)",
                5 => "access denied",
                1223 => "the operation was cancelled",
                _ => "SHFileOperationW reported an error",
            };
            vec![
                format!("stage: {stage}"),
                format!("code: {}", format_win32_code(*code)),
                format!("fAnyOperationsAborted: {aborted}"),
                format!("reason: {reason}"),
            ]
        }
    }
}

fn print_report_details(report: &RecycleReport) {
    let init = match report.init_hr {
        Some(hr) => format!("init_hr={}", format_hresult(hr)),
        None => "init_hr=none".to_string(),
    };
    let (op_ms, worker_ms) = match &report.result {
        Ok(success) => (success.op_ms, report.worker_ms),
        Err(_) => (-1.0, report.worker_ms),
    };
    println!(
        "timings_ms: com_init={:.3} op={:.3} worker_total={:.3} ({init})",
        report.init_ms, op_ms, worker_ms
    );
}

// ---------------------------------------------------------------------------
// Self-test
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CaseKind {
    File,
    Dir,
    Missing,
    Locked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expect {
    /// The operation succeeds and the original path no longer exists.
    Recycled,
    /// The operation fails and the file is still at its original path (e.g. locked file).
    FailedFileKept,
    /// The path did not exist; the operation fails and nothing appears.
    FailedMissing,
}

struct Case {
    label: &'static str,
    kind: CaseKind,
    method: Method,
    apartment: Apartment,
    expectation: Option<Expect>,
}

fn self_test_command(args: &[String]) -> Result<i32, String> {
    let mut positional: Vec<String> = Vec::new();
    let mut timeout_ms: u64 = 30_000;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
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
    run_self_test(Path::new(&positional[0]), Duration::from_millis(timeout_ms))
}

fn under_temp_dir(dir: &Path) -> Result<bool, String> {
    let temp_root = std::env::temp_dir()
        .canonicalize()
        .map_err(|e| format!("cannot canonicalize temp dir: {e}"))?;
    let candidate = dir
        .canonicalize()
        .map_err(|e| format!("cannot canonicalize {}: {e}", dir.display()))?;
    Ok(candidate
        .to_string_lossy()
        .to_lowercase()
        .starts_with(&temp_root.to_string_lossy().to_lowercase()))
}

fn run_self_test(dir: &Path, timeout: Duration) -> Result<i32, String> {
    if !under_temp_dir(dir)? {
        return Err(format!(
            "refusing to run self-test: {} is not under %TEMP% ({})",
            dir.display(),
            std::env::temp_dir().display()
        ));
    }

    let work = dir.join(format!("recycle-bin-selftest-{}", std::process::id()));
    if work.exists() {
        fs::remove_dir_all(&work).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    println!("work_dir: {}", work.display());
    println!("timeout_ms: {}", timeout.as_millis());

    let cases = [
        Case {
            label: "file_ifileoperation",
            kind: CaseKind::File,
            method: Method::IfileOperation,
            apartment: Apartment::Sta,
            expectation: Some(Expect::Recycled),
        },
        Case {
            label: "dir_ifileoperation",
            kind: CaseKind::Dir,
            method: Method::IfileOperation,
            apartment: Apartment::Sta,
            expectation: Some(Expect::Recycled),
        },
        Case {
            label: "file_shfileoperation",
            kind: CaseKind::File,
            method: Method::ShFileOperation,
            apartment: Apartment::Sta,
            expectation: Some(Expect::Recycled),
        },
        Case {
            label: "dir_shfileoperation",
            kind: CaseKind::Dir,
            method: Method::ShFileOperation,
            apartment: Apartment::Sta,
            expectation: Some(Expect::Recycled),
        },
        Case {
            label: "missing_ifileoperation",
            kind: CaseKind::Missing,
            method: Method::IfileOperation,
            apartment: Apartment::Sta,
            expectation: Some(Expect::FailedMissing),
        },
        Case {
            label: "missing_shfileoperation",
            kind: CaseKind::Missing,
            method: Method::ShFileOperation,
            apartment: Apartment::Sta,
            expectation: Some(Expect::FailedMissing),
        },
        Case {
            label: "locked_ifileoperation",
            kind: CaseKind::Locked,
            method: Method::IfileOperation,
            apartment: Apartment::Sta,
            expectation: Some(Expect::FailedFileKept),
        },
        Case {
            label: "locked_shfileoperation",
            kind: CaseKind::Locked,
            method: Method::ShFileOperation,
            apartment: Apartment::Sta,
            expectation: Some(Expect::FailedFileKept),
        },
        Case {
            label: "observe_mta_ifileoperation",
            kind: CaseKind::File,
            method: Method::IfileOperation,
            apartment: Apartment::Mta,
            expectation: None,
        },
        Case {
            label: "observe_none_ifileoperation",
            kind: CaseKind::File,
            method: Method::IfileOperation,
            apartment: Apartment::None,
            expectation: None,
        },
        Case {
            label: "observe_none_shfileoperation",
            kind: CaseKind::File,
            method: Method::ShFileOperation,
            apartment: Apartment::None,
            expectation: None,
        },
    ];

    let mut passed = 0usize;
    let mut failed = 0usize;

    for case in &cases {
        let path = match case.kind {
            CaseKind::File | CaseKind::Locked => work.join(format!("{}.txt", case.label)),
            CaseKind::Dir => work.join(format!("{}-tree", case.label)),
            CaseKind::Missing => work.join(format!("{}-does-not-exist.txt", case.label)),
        };

        // Each case uses a fresh path; make sure a previous interrupted run left nothing behind.
        if path.exists() {
            let _ = fs::remove_dir_all(&path);
            let _ = fs::remove_file(&path);
        }

        let mut lock_handle: Option<fs::File> = None;
        match case.kind {
            CaseKind::File | CaseKind::Locked => {
                fs::write(&path, b"FrameShelf recycle-bin spike payload")
                    .map_err(|e| e.to_string())?;
            }
            CaseKind::Dir => {
                let nested = path.join("nested");
                fs::create_dir_all(&nested).map_err(|e| e.to_string())?;
                fs::write(nested.join("payload.txt"), b"nested payload")
                    .map_err(|e| e.to_string())?;
            }
            CaseKind::Missing => {}
        }
        if case.kind == CaseKind::Locked {
            // Open with share_mode(0): no other opener (including the Shell) can read/write/delete
            // the file while this handle is alive, simulating a file held exclusively by another app.
            let handle = OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&path)
                .map_err(|e| format!("failed to lock {}: {e}", path.display()))?;
            lock_handle = Some(handle);
        }

        let existed_before = path.exists();
        let report = recycle_on_worker(&path, case.method, case.apartment, timeout);
        drop(lock_handle);
        let exists_after = path.exists();

        println!();
        println!("case: {}", case.label);
        println!("  path: {}", path.display());
        println!(
            "  method: {} apartment: {} flags: 0x{:04X}",
            case.method.as_str(),
            case.apartment.as_str(),
            flags_value(case.method)
        );
        println!("  exists_before: {existed_before}");

        let (result_ok, verdict, outcome_line) = match &report {
            Err(elapsed) => (
                false,
                Some(false),
                format!("timeout after {:.1} ms", elapsed.as_secs_f64() * 1000.0),
            ),
            Ok(report) => {
                let ok = report.result.is_ok();
                let mut outcome = format!(
                    "{} com_init_ms={:.3} worker_ms={:.3}",
                    if ok { "ok" } else { "failed" },
                    report.init_ms,
                    report.worker_ms
                );
                if let Ok(success) = &report.result {
                    outcome.push_str(&format!(" op_ms={:.3}", success.op_ms));
                }
                let verdict = case.expectation.map(|expectation| match expectation {
                    Expect::Recycled => ok && !exists_after,
                    Expect::FailedFileKept => !ok && exists_after,
                    Expect::FailedMissing => !ok && !existed_before && !exists_after,
                });
                (ok, verdict, outcome)
            }
        };

        println!("  result: {outcome_line}");
        if let Ok(report) = &report {
            if let Err(error) = &report.result {
                for line in describe_error(error) {
                    println!("  error: {line}");
                }
            }
        }
        println!("  exists_after: {exists_after}");
        match verdict {
            Some(true) => {
                passed += 1;
                println!("  verdict: PASS");
            }
            Some(false) => {
                failed += 1;
                println!("  verdict: FAIL");
            }
            None => {
                println!("  verdict: OBSERVE (no expectation; result_ok={result_ok})");
            }
        }
    }

    println!();
    println!(
        "summary: passed={passed} failed={failed} observed={}",
        cases.len() - passed - failed
    );
    Ok(if failed == 0 { EXIT_OK } else { EXIT_FAILURE })
}
