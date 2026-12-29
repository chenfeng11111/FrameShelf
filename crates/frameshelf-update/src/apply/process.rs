use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, WaitForSingleObject,
};

use crate::package::APP_EXE_NAME;

pub(super) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 258;

/// 新版本启动后观察其是否立即退出的时长。
const HEALTH_CHECK_WINDOW: Duration = Duration::from_secs(30);

pub(super) fn process_is_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: 仅查询进程同步状态；句柄为空时直接返回，关闭前不跨线程共享。
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return false;
        }
        let wait = WaitForSingleObject(handle as HANDLE, 0);
        CloseHandle(handle as HANDLE);
        wait == WAIT_TIMEOUT
    }
}

/// 查询指定进程可执行文件路径；用于确认更新目标就是发起更新的那个安装目录。
pub(super) fn process_image_path(pid: u32) -> Result<PathBuf, String> {
    if pid == 0 {
        return Err("缺少发起更新的进程号".to_string());
    }
    // SAFETY: 只请求进程路径查询权限；返回句柄在下方的所有路径中都会关闭。
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return Err(format!(
            "无法查询发起更新的进程（PID {pid}）：{}",
            std::io::Error::last_os_error()
        ));
    }
    let mut buffer = vec![0u16; 32_768];
    let mut length = buffer.len() as u32;
    // SAFETY: `handle` 有效，`buffer` 是可写切片且 `length` 为缓冲区容量。
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut length) };
    let last_error = std::io::Error::last_os_error();
    // SAFETY: 句柄不在后续代码中使用，只关闭一次。
    unsafe { CloseHandle(handle) };
    if ok == 0 {
        return Err(format!(
            "无法读取发起更新进程的可执行文件路径（PID {pid}）：{last_error}"
        ));
    }
    if length == 0 {
        return Err(format!("发起更新进程的可执行文件路径为空（PID {pid}）"));
    }
    Ok(PathBuf::from(String::from_utf16_lossy(
        &buffer[..length as usize],
    )))
}

/// Wait until `pid` exits or the timeout expires. Returns `Ok(true)` on exit.
pub fn wait_for_process_exit(pid: u32, timeout_ms: u32) -> Result<bool, String> {
    if pid == 0 {
        return Ok(true);
    }
    // SAFETY: 只等待目标进程退出；句柄为空或等待结束后都不再使用。
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            // Process already gone (or inaccessible); assume it exited.
            return Ok(true);
        }
        let wait = WaitForSingleObject(handle as HANDLE, timeout_ms);
        CloseHandle(handle as HANDLE);
        match wait {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Ok(true),
        }
    }
}

pub(super) fn spawn_detached(
    exe: &Path,
    args: &[String],
    workdir: Option<&Path>,
) -> Result<std::process::Child, String> {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new(exe);
    command.args(args);
    if let Some(workdir) = workdir {
        command.current_dir(workdir);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    command
        .spawn()
        .map_err(|error| format!("无法启动 {}：{error}", exe.display()))
}

/// 观察新版本进程：窗口内以成功状态退出或一直存活视为正常，否则返回失败原因。
pub(super) fn watch_new_process(child: &mut std::process::Child) -> Option<String> {
    let deadline = Instant::now() + HEALTH_CHECK_WINDOW;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return None,
            Ok(Some(status)) => return Some(format!("新版本启动后立即退出（{status}）")),
            Ok(None) => {
                if Instant::now() >= deadline {
                    return None;
                }
                thread::sleep(Duration::from_millis(100));
            }
            Err(error) => return Some(format!("无法确认新版本状态：{error}")),
        }
    }
}

/// 尽力重新启动旧版本（更新中止或回滚成功后）。
pub(super) fn restart_old_version(target: &Path, restart_args: &[String]) -> Result<(), String> {
    let old_exe = target.join(APP_EXE_NAME);
    spawn_detached(&old_exe, restart_args, Some(target)).map(|_| ())
}
