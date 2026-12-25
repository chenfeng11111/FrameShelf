//! 把文件或目录移入 Windows 回收站（`IFileOperation`）。
//!
//! # 线程模型与 COM 初始化
//!
//! `IFileOperation` 必须在单线程单元（STA）中创建和使用，而 `PerformOperations` 是同步阻塞调用，
//! 可能因 Shell 扩展、云占位文件或被占用文件耗时数百毫秒甚至更久。因此每次 [`RecycleBin`] 调用
//! 都会启动一个专用的后台 STA 线程（`FrameShelf.RecycleBin.Worker`）：
//!
//! 1. 工作线程先调用 `CoInitializeEx(None, COINIT_APARTMENTTHREADED)`；`S_OK` / `S_FALSE` 都表示
//!    线程已进入 STA，结束时在 `CoUninitialize` 中配对清理。
//! 2. 在线程内创建 `CLSID_FileOperation`、设置操作标志、创建 Shell 项、挂接进度回调 sink、
//!    调用 `DeleteItem` 与 `PerformOperations`。
//! 3. 调用方线程不接触 COM 对象，只通过通道等待结果并轮询 [`CancelToken`]。
//!
//! # 标志与真实错误码
//!
//! 操作标志为 `FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING`：
//! 前四个保证送入回收站且不弹常规确认/错误/进度对话框（Phase 0 spike 结论，避免 GUI 进程弹窗）；
//! `FOF_WANTNUKEWARNING` 保证一旦 Shell 仍决定**永久删除**（而不是回收），用户会看到警告并可以
//! 拒绝。这些标志下 `PerformOperations` 对「文件被占用」之类的失败仍返回 `S_OK`，仅在
//! `GetAnyOperationsAborted` 中报告已中止；因此本实现挂接 [`IFileOperationProgressSink`]，从
//! `PostDeleteItem(hrStatus)`（以及 `FinishOperations(hrResult)`）捕获逐项失败的原始 HRESULT，
//! 再映射为带中文原因、十六进制码、符号名与系统消息的错误（路径不存在映射为 [`Error::NotFound`]）。
//!
//! # 回收站可用性预检
//!
//! 网络/UNC 路径等没有回收站的位置上，Shell 会退化为永久删除。执行前先用
//! `SHQueryRecycleBinW` 确认该卷支持回收站，不支持时直接拒绝并返回明确错误，**不删除任何
//! 东西**。回收站已满或内容过大放不下时，Shell API 无法提前查询上限，因此由
//! `FOF_WANTNUKEWARNING` 保证用户会看到“永久删除”警告并可以拒绝——永久删除只会在用户
//! 明确确认后发生。
//!
//! # 取消
//!
//! 取消是协作式的：进入操作前会检查令牌；进度回调 `PreDeleteItem` 发现已取消时返回 `E_ABORT`
//! 中止 Shell 操作。调用方不会在取消后提前返回，而是一直等待工作线程的真实结果：
//! 已经成功送入回收站的项目返回 `Ok(())`（即使期间请求过取消），没有删除才返回
//! [`Error::Cancelled`]。已经进入 Shell 删除阶段的单个操作无法强制中断（与旧版一致，属尽力而为）。

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::traits::{DeleteOutcome, RecycleBin};
use frameshelf_core::{Error, Result};

use windows::Win32::Foundation::E_ABORT;
use windows::Win32::Storage::FileSystem::GetVolumePathNameW;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    IBindCtx,
};
use windows::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl,
    IShellItem, SHCreateItemFromParsingName, SHQUERYRBINFO, SHQueryRecycleBinW,
};
use windows::core::{HRESULT, PCWSTR, Ref};

/// 操作标志：进入回收站、不确认、不显示错误 UI、不显示进度 UI，永久删除前警告。
const OPERATION_FLAGS: windows::Win32::UI::Shell::FILEOPERATION_FLAGS =
    windows::Win32::UI::Shell::FILEOPERATION_FLAGS(
        FOF_ALLOWUNDO.0
            | FOF_NOCONFIRMATION.0
            | FOF_NOERRORUI.0
            | FOF_SILENT.0
            | FOF_WANTNUKEWARNING.0,
    );

/// 等待工作线程时轮询取消令牌的间隔。
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(20);
/// 取消后额外等待工作线程返回真实结果的最长时间；Shell 卡死时避免无限阻塞。
const CANCEL_GRACE_PERIOD: Duration = Duration::from_secs(30);

/// 基于 `IFileOperation` 的回收站实现。
///
/// 无状态、`Send + Sync`，每次调用都会在独立的后台 STA 线程上执行。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowsRecycleBin;

impl WindowsRecycleBin {
    /// 创建一个回收站实现；它不保存任何状态。
    pub const fn new() -> Self {
        Self
    }
}

impl RecycleBin for WindowsRecycleBin {
    fn send_to_recycle_bin(&self, path: &Path, cancel: &CancelToken) -> Result<DeleteOutcome> {
        // 已取消时根本不启动工作线程。
        cancel.check()?;

        let (sender, receiver) = mpsc::channel();
        let path = path.to_path_buf();
        let worker_cancel = cancel.clone();

        let worker = thread::Builder::new()
            .name("FrameShelf.RecycleBin.Worker".to_string())
            .spawn(move || {
                let result = recycle_on_sta_thread(&path, &worker_cancel);
                let _ = sender.send(result);
            })
            .map_err(|error| Error::Other(format!("无法启动回收站工作线程：{error}")))?;

        // 等待工作线程的真实结果；取消后给 Shell 有限收尾时间，卡死时不再无限阻塞调用方。
        // 未完成的删除由 core 保留恢复日志，在下次打开资源库时按磁盘状态补齐。
        let mut cancel_deadline: Option<Instant> = None;
        let result = loop {
            match receiver.recv_timeout(CANCEL_POLL_INTERVAL) {
                Ok(result) => break result,
                Err(RecvTimeoutError::Timeout) => {
                    if cancel.is_cancelled() {
                        let deadline = *cancel_deadline
                            .get_or_insert_with(|| Instant::now() + CANCEL_GRACE_PERIOD);
                        if Instant::now() >= deadline {
                            return Err(Error::Cancelled);
                        }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let _ = worker.join();
                    return Err(Error::Other(
                        "回收站工作线程在返回结果前异常退出".to_string(),
                    ));
                }
            }
        };
        let _ = worker.join();
        result
    }
}

/// 工作线程体：初始化 STA，执行操作，并确保配对调用 `CoUninitialize`。
fn recycle_on_sta_thread(path: &Path, cancel: &CancelToken) -> Result<DeleteOutcome> {
    // SAFETY: 当前是专用工作线程，尚未初始化 COM；传入空保留参数与 STA 标志是
    // `CoInitializeEx` 的标准用法。
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let initialized = init.is_ok();

    let result = if initialized {
        recycle_on_sta(path, cancel)
    } else {
        Err(Error::Other(format!(
            "移入回收站失败：无法初始化 COM STA（{}）",
            format_hresult(init)
        )))
    };

    if initialized {
        // SAFETY: 与上面成功的 `CoInitializeEx`（包括 S_FALSE）配对；仍在同一个工作线程中。
        unsafe { CoUninitialize() };
    }

    result
}

/// 在已初始化 STA 的线程上创建并执行 `IFileOperation`。
fn recycle_on_sta(path: &Path, cancel: &CancelToken) -> Result<DeleteOutcome> {
    cancel.check()?;

    let wide_path = to_wide_path(path)?;

    // SAFETY: 当前线程已处于 STA；`FileOperation` 是标准 COM 类，`CoCreateInstance` 返回的
    // 接口指针在 `operation` 生命周期内有效，且只在本线程使用。
    unsafe {
        let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)
            .map_err(|error| map_hresult("创建 IFileOperation", error.code()))?;

        operation
            .SetOperationFlags(OPERATION_FLAGS)
            .map_err(|error| map_hresult("设置操作标志", error.code()))?;

        // 对不存在的路径，这里会返回 HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND) 一类的明确错误。
        let item: IShellItem =
            SHCreateItemFromParsingName(PCWSTR(wide_path.as_ptr()), None::<&IBindCtx>)
                .map_err(|error| map_hresult("解析 Shell 项", error.code()))?;

        // 确认该位置真的可以把内容放进回收站；否则拒绝，而不是让 Shell 退化为永久删除。
        let before_items = ensure_recyclable(path)?;

        let sink_state = Arc::new(Mutex::new(SinkState::default()));
        let sink: IFileOperationProgressSink = DeleteSink {
            state: Arc::clone(&sink_state),
            cancel: cancel.clone(),
        }
        .into();

        operation
            .DeleteItem(&item, &sink)
            .map_err(|error| map_hresult("加入删除队列", error.code()))?;

        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }

        // 同步阻塞调用：Shell 在这里真正把项目移入回收站。失败时顶层通常仍返回 S_OK，
        // 真实 HRESULT 记录在进度回调的 PostDeleteItem / FinishOperations 中。
        let perform_result = operation.PerformOperations();
        let aborted = operation.GetAnyOperationsAborted();

        let (post_delete_hr, finish_hr, sink_cancelled) = match sink_state.lock() {
            Ok(state) => (state.post_delete_hr, state.finish_hr, state.cancelled),
            Err(poisoned) => {
                let state = poisoned.into_inner();
                (state.post_delete_hr, state.finish_hr, state.cancelled)
            }
        };

        drop(sink);

        // 先按 Shell 的真实结果判定，再考虑取消：已经成功回收的项目一律返回 Ok，
        // 否则调用方会把“已删除、记录保留”误报为“已取消”。
        let perform_error = perform_result.err().map(|error| error.code());
        // `GetAnyOperationsAborted` 只是辅助信息（逐项结果与文件是否还在原位置才是准绳）。
        let aborted = aborted.map(|value| value.as_bool()).unwrap_or(false);
        let item_error = post_delete_hr
            .filter(|hr| hr.is_err())
            .or(finish_hr.filter(|hr| hr.is_err()));
        let deleted = matches!(
            std::fs::symlink_metadata(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound
        );

        // 文件已不在原位置且 Shell 没有报告任何错误/中止 → 已成功删除。通过回收站项目数
        // 是否增加区分“送入回收站”与“用户确认后永久删除”，不再静默混为一谈。
        if deleted && item_error.is_none() && perform_error.is_none() && !aborted {
            let after_items = query_recycle_bin_info(path)?.i64NumItems;
            return Ok(if after_items > before_items {
                DeleteOutcome::Recycled
            } else {
                DeleteOutcome::PermanentlyDeleted
            });
        }

        if cancel.is_cancelled() || sink_cancelled {
            return Err(Error::Cancelled);
        }
        if let Some(hr) = perform_error {
            return Err(map_hresult("执行文件操作", hr));
        }
        if let Some(hr) = item_error {
            return Err(map_hresult("删除项目", hr));
        }
        if aborted {
            return Err(Error::Other(
                "移入回收站操作被 Shell 中止，但未返回具体错误码".to_string(),
            ));
        }
        Err(Error::Other(
            "移入回收站失败：操作已结束，但文件仍留在原位置。".to_string(),
        ))
    }
}

/// 取出路径所在卷的根目录（如 `C:\` 或 `\\server\share\`）。
fn volume_root(path: &Path) -> Result<Vec<u16>> {
    let wide_path = to_wide_path(path)?;
    let mut buffer = vec![0u16; 1024];
    // SAFETY: `wide_path` 以 NUL 结尾；`buffer` 是足够大的可写缓冲区。
    unsafe { GetVolumePathNameW(PCWSTR(wide_path.as_ptr()), &mut buffer) }.map_err(|error| {
        Error::Other(format!(
            "移入回收站失败：无法确定 {} 所在的卷（{}）。",
            path.display(),
            format_hresult(error.code())
        ))
    })?;
    let len = buffer
        .iter()
        .position(|&ch| ch == 0)
        .unwrap_or(buffer.len());
    buffer.truncate(len);
    buffer.push(0);
    Ok(buffer)
}

/// 确认目标位置支持回收站，并返回操作前回收站中的项目数。
///
/// 网络盘、没有回收站的卷等会让 `SHQueryRecycleBinW` 失败；这类位置上 Shell 会把删除
/// 退化为永久删除，因此这里直接拒绝并返回明确错误。回收站已满或内容过大无法回收时，
/// Shell 无法提前查询上限，由 `FOF_WANTNUKEWARNING` 保证用户会看到“永久删除”警告并可以拒绝。
/// 无法确定所在卷时同样拒绝（不再跳过预检），避免悄悄永久删除。
fn ensure_recyclable(path: &Path) -> Result<i64> {
    let info = query_recycle_bin_info(path)?;
    Ok(info.i64NumItems)
}

fn query_recycle_bin_info(path: &Path) -> Result<SHQUERYRBINFO> {
    let root = volume_root(path)?;
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    // SAFETY: `root` 以 NUL 结尾；`info` 的 `cbSize` 已按结构体大小填写。
    if let Err(error) = unsafe { SHQueryRecycleBinW(PCWSTR(root.as_ptr()), &mut info) } {
        return Err(Error::Other(format!(
            "移入回收站失败：该位置不支持回收站（{}，{}）。文件未被删除。",
            String::from_utf16_lossy(&root[..root.len().saturating_sub(1)]),
            format_hresult(error.code())
        )));
    }
    Ok(info)
}

/// 进度回调捕获的状态。
#[derive(Default)]
struct SinkState {
    /// `PostDeleteItem(hrDelete)`：逐项删除结果。
    post_delete_hr: Option<HRESULT>,
    /// `FinishOperations(hrResult)`：整次操作结果。
    finish_hr: Option<HRESULT>,
    /// 是否因为取消而在进度回调中主动中止。
    cancelled: bool,
}

/// 最小化的 `IFileOperationProgressSink`：只关注删除结果与取消检查。
#[windows::core::implement(IFileOperationProgressSink)]
struct DeleteSink {
    state: Arc<Mutex<SinkState>>,
    cancel: CancelToken,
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
        if self.cancel.is_cancelled() {
            if let Ok(mut state) = self.state.lock() {
                state.cancelled = true;
            }
            // 在进度回调中返回失败会中止 Shell 的复制引擎操作。
            return Err(windows::core::Error::from_hresult(E_ABORT));
        }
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

/// 把路径编码为以 NUL 结尾的 UTF-16；路径中包含 NUL 时拒绝。
fn to_wide_path(path: &Path) -> Result<Vec<u16>> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(Error::Invalid("路径包含 NUL 字符".to_string()));
    }
    wide.push(0);
    Ok(wide)
}

/// 把 HRESULT 映射为带中文原因的错误；路径不存在映射为 [`Error::NotFound`]。
fn map_hresult(stage: &str, hr: HRESULT) -> Error {
    let code = hr.0 as u32;
    let reason = match code {
        // ERROR_FILE_NOT_FOUND / ERROR_PATH_NOT_FOUND / COPYENGINE_E_PATH_NOT_FOUND_*
        0x8007_0002 | 0x8007_0003 | 0x8027_0023 | 0x8027_0024 => "路径不存在或无法访问",
        // ERROR_SHARING_VIOLATION / ERROR_LOCK_VIOLATION / COPYENGINE_E_SHARING_VIOLATION_*
        0x8007_0020 | 0x8007_0021 | 0x8027_0027 | 0x8027_0028 => "文件正被其他进程占用（共享冲突）",
        // ERROR_ACCESS_DENIED / COPYENGINE_E_ACCESS_DENIED_*
        0x8007_0005 | 0x8027_0021 | 0x8027_0022 => "拒绝访问",
        0x8004_01F0 => "COM 未在当前线程初始化",
        0x8001_0106 => "线程已处于其他 COM 单元",
        0x8000_4004 => "操作已中止",
        _ => "Shell 报告错误",
    };
    let message = format!(
        "移入回收站失败：{reason}（{stage}，{}）",
        format_hresult(hr)
    );
    match code {
        // 文件在检查与删除之间消失：调用方应把它视为“已不在磁盘上”。
        0x8007_0002 | 0x8007_0003 | 0x8027_0023 | 0x8027_0024 => Error::NotFound(message),
        _ => Error::Other(message),
    }
}

/// 把 HRESULT 格式化为 `0xXXXXXXXX 符号名 (HRESULT_FROM_WIN32(n)): 系统消息`。
fn format_hresult(hr: HRESULT) -> String {
    let code = hr.0 as u32;
    let mut text = format!("0x{code:08X}");
    if let Some(name) = known_hresult_name(code) {
        text.push(' ');
        text.push_str(name);
    }
    if code & 0xFFFF_0000 == 0x8007_0000 {
        text.push_str(&format!(" (HRESULT_FROM_WIN32({}))", code & 0xFFFF));
    }
    let message = windows::core::Error::from_hresult(hr).message();
    let trimmed = message.trim();
    if !trimmed.is_empty() {
        text.push_str(": ");
        text.push_str(trimmed);
    }
    text
}

fn known_hresult_name(code: u32) -> Option<&'static str> {
    Some(match code {
        0x0000_0000 => "S_OK",
        0x8000_4001 => "E_NOTIMPL",
        0x8000_4003 => "E_POINTER",
        0x8000_4004 => "E_ABORT",
        0x8000_4005 => "E_FAIL",
        0x8004_01F0 => "CO_E_NOTINITIALIZED",
        0x8001_0106 => "RPC_E_CHANGED_MODE",
        0x8007_0002 => "ERROR_FILE_NOT_FOUND",
        0x8007_0003 => "ERROR_PATH_NOT_FOUND",
        0x8007_0005 => "ERROR_ACCESS_DENIED",
        0x8007_0020 => "ERROR_SHARING_VIOLATION",
        0x8007_0021 => "ERROR_LOCK_VIOLATION",
        0x8007_0057 => "E_INVALIDARG",
        // Windows SDK sherrors.h 中的复制引擎错误。
        0x8027_0020 => "COPYENGINE_E_ROOT_DIR_DEST",
        0x8027_0021 => "COPYENGINE_E_ACCESS_DENIED_SRC",
        0x8027_0022 => "COPYENGINE_E_ACCESS_DENIED_DEST",
        0x8027_0023 => "COPYENGINE_E_PATH_NOT_FOUND_SRC",
        0x8027_0024 => "COPYENGINE_E_PATH_NOT_FOUND_DEST",
        0x8027_0027 => "COPYENGINE_E_SHARING_VIOLATION_SRC",
        0x8027_0028 => "COPYENGINE_E_SHARING_VIOLATION_DEST",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::WindowsRecycleBin;
    use frameshelf_core::Error;
    use frameshelf_core::cancel::CancelToken;
    use frameshelf_core::traits::{DeleteOutcome, RecycleBin};
    use std::fs::{self, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn recycles_temporary_file() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("recycle-me.txt");
        fs::write(&path, b"temporary payload").expect("write temp file");

        let recycle_bin = WindowsRecycleBin::new();
        let cancel = CancelToken::new();
        let outcome = recycle_bin
            .send_to_recycle_bin(&path, &cancel)
            .expect("recycling a temporary file should succeed");

        assert_eq!(outcome, DeleteOutcome::Recycled);
        assert!(!path.exists(), "file should have been moved to recycle bin");
    }

    #[test]
    fn recycles_directory_tree() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let target = dir.path().join("recycle-dir-tree");
        let nested = target.join("nested");
        fs::create_dir_all(&nested).expect("create nested dirs");
        fs::write(nested.join("payload.txt"), b"nested payload").expect("write nested file");

        let recycle_bin = WindowsRecycleBin::new();
        let cancel = CancelToken::new();
        recycle_bin
            .send_to_recycle_bin(&target, &cancel)
            .expect("recycling a directory tree should succeed");

        assert!(
            !target.exists(),
            "directory should have been moved to recycle bin"
        );
    }

    #[test]
    fn recycles_non_ascii_path() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("回收站 测试 文件.txt");
        fs::write(&path, b"non-ascii path").expect("write temp file");

        let recycle_bin = WindowsRecycleBin::new();
        let cancel = CancelToken::new();
        recycle_bin
            .send_to_recycle_bin(&path, &cancel)
            .expect("recycling a non-ASCII path should succeed");

        assert!(!path.exists(), "non-ASCII file should have been recycled");
    }

    #[test]
    fn missing_path_returns_readable_error() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("definitely-missing.txt");
        assert!(!path.exists());

        let recycle_bin = WindowsRecycleBin::new();
        let cancel = CancelToken::new();
        let error = recycle_bin
            .send_to_recycle_bin(&path, &cancel)
            .expect_err("missing path should fail");

        let message = error.to_string();
        assert!(
            message.contains("不存在") || message.contains("80070002"),
            "error should mention missing path: {message}"
        );
    }

    #[test]
    fn locked_file_fails_with_readable_sharing_error_and_is_kept() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("locked.txt");
        fs::write(&path, b"locked payload").expect("write temp file");

        // 独占打开（share_mode(0)）模拟被其他程序占用的文件。
        let handle = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&path)
            .expect("lock temp file");

        let recycle_bin = WindowsRecycleBin::new();
        let cancel = CancelToken::new();
        let error = recycle_bin
            .send_to_recycle_bin(&path, &cancel)
            .expect_err("locked file should fail to recycle");

        let message = error.to_string();
        assert!(
            message.contains("占用")
                || message.contains("共享冲突")
                || message.contains("80270027"),
            "error should describe sharing violation: {message}"
        );
        assert!(
            path.exists(),
            "locked file must remain at its original path"
        );
        drop(handle);
    }

    #[test]
    fn cancelled_token_aborts_without_touching_file() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("keep-me.txt");
        fs::write(&path, b"keep me").expect("write temp file");

        let recycle_bin = WindowsRecycleBin::new();
        let cancel = CancelToken::new();
        cancel.cancel();

        let error = recycle_bin
            .send_to_recycle_bin(&path, &cancel)
            .expect_err("cancelled operation should fail");

        assert!(
            matches!(error, Error::Cancelled),
            "unexpected error: {error}"
        );
        assert!(
            path.exists(),
            "cancelled operation must not delete the file"
        );
    }

    #[test]
    fn cancelled_token_is_checked_before_worker_starts() {
        let recycle_bin = WindowsRecycleBin::new();
        let cancel = CancelToken::new();
        cancel.cancel();
        let error = recycle_bin
            .send_to_recycle_bin(std::path::Path::new("unused-missing-path"), &cancel)
            .expect_err("cancelled operation should fail");
        assert!(matches!(error, Error::Cancelled));
    }
}
