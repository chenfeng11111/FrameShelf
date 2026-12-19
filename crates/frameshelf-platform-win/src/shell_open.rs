//! 默认程序打开文件与资源管理器定位。
//!
//! 两个入口都通过 `ShellExecuteW` 交给 Windows Shell 处理：
//! - [`open_path`] 用默认关联程序打开文件（对应旧版 `Process.Start(... UseShellExecute = true)`）；
//! - [`reveal_path`] 启动 `explorer.exe /select,"<path>"`，在资源管理器中定位并选中目标。
//!
//! `ShellExecuteW` 本身不要求在特定 COM 单元中调用；本文不保存任何状态。调用前会先检查路径
//! 是否存在，缺失时返回 [`Error::NotFound`] 且不会触发任何 Shell 操作，因此失败路径没有副作用。
//!
//! 返回值映射：`ShellExecuteW` 成功时返回大于 32 的伪句柄，小于等于 32 时是错误码（见
//! <https://learn.microsoft.com/windows/win32/api/shellapi/nf-shellapi-shellexecutew>）；
//! 这里把它映射为中文原因并附上原始返回码。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use frameshelf_core::{Error, Result};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

/// 用系统默认关联程序打开 `path`。
///
/// 路径不存在时返回 [`Error::NotFound`]；路径包含 NUL 时返回 [`Error::Invalid`]；
/// Shell 拒绝启动（例如没有关联程序、拒绝访问）时返回 [`Error::Other`]，消息中包含中文原因与
/// `ShellExecuteW` 返回码。
pub fn open_path(path: impl AsRef<Path>) -> Result<()> {
    let path = path.as_ref();
    if !path.exists() {
        return Err(Error::NotFound(format!("路径不存在：{}", path.display())));
    }

    let file = wide_os_null(path.as_os_str())?;
    // SAFETY: `file` 是以 NUL 结尾的 UTF-16 缓冲区且在调用期间存活；其余参数字面量或空指针
    // 都符合 `ShellExecuteW` 的约定。该调用只启动 Shell 动词，不返回需要释放的资源。
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    check_shell_execute(result, "打开", path)
}

/// 在资源管理器中显示 `path` 所在的文件夹并选中该项。
///
/// 通过 `ShellExecuteW` 以 `explorer.exe /select,"<path>"` 启动资源管理器，避免依赖额外的 Shell
/// 接口。路径不存在时返回 [`Error::NotFound`]；路径包含 NUL 时返回 [`Error::Invalid`]；
/// Shell 拒绝启动时返回 [`Error::Other`]。
pub fn reveal_path(path: impl AsRef<Path>) -> Result<()> {
    let path = path.as_ref();
    if !path.exists() {
        return Err(Error::NotFound(format!("路径不存在：{}", path.display())));
    }

    let explorer = wide_os_null(OsStr::new("explorer.exe"))?;
    let mut parameters: Vec<u16> = "/select,\"".encode_utf16().collect();
    for unit in path.as_os_str().encode_wide() {
        if unit == 0 {
            return Err(Error::Invalid("路径包含 NUL 字符".to_string()));
        }
        parameters.push(unit);
    }
    parameters.push(u16::from(b'"'));
    parameters.push(0);

    // SAFETY: `explorer` 与 `parameters` 都是以 NUL 结尾的 UTF-16 缓冲区且在调用期间存活；
    // `ShellExecuteW` 只读取它们，不保留指针。
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(explorer.as_ptr()),
            PCWSTR(parameters.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    check_shell_execute(result, "在资源管理器中定位", path)
}

/// 把 `OsStr` 编码为以 NUL 结尾的 UTF-16 缓冲区；中间出现 NUL 时拒绝（Shell 会把路径截断）。
fn wide_os_null(value: &OsStr) -> Result<Vec<u16>> {
    let mut wide: Vec<u16> = value.encode_wide().collect();
    if wide.contains(&0) {
        return Err(Error::Invalid("路径包含 NUL 字符".to_string()));
    }
    wide.push(0);
    Ok(wide)
}

/// 检查 `ShellExecuteW` 的返回值并映射为可读错误。
fn check_shell_execute(
    result: windows::Win32::Foundation::HINSTANCE,
    action: &str,
    path: &Path,
) -> Result<()> {
    let code = result.0 as isize;
    if code > 32 {
        return Ok(());
    }

    let reason = match code {
        0 | 8 => "内存不足",
        2 => "找不到文件",
        3 => "找不到路径",
        5 => "拒绝访问",
        26 => "共享冲突",
        27 | 32 => "文件名关联不完整或找不到所需的 DLL",
        28 => "DDE 事务超时",
        29 => "DDE 事务失败",
        30 => "DDE 事务忙",
        31 => "没有关联的应用程序",
        _ => "Shell 执行失败",
    };

    Err(Error::Other(format!(
        "无法{action}“{}”：{reason}（ShellExecuteW 返回码 {code}）",
        path.display()
    )))
}

#[cfg(test)]
mod tests {
    use super::{open_path, reveal_path};
    use frameshelf_core::Error;
    use std::path::PathBuf;

    /// 返回一个确定不存在的临时路径（不创建任何文件）。
    fn missing_path(label: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "frameshelf-shell-open-missing-{}-{label}",
            std::process::id()
        ));
        path
    }

    #[test]
    fn open_missing_path_fails_without_side_effects() {
        let path = missing_path("open");
        assert!(!path.exists());

        let error = open_path(&path).expect_err("打开不存在的路径应当失败");
        assert!(
            matches!(error, Error::NotFound(_)),
            "unexpected error: {error}"
        );
        assert!(
            error.to_string().contains("不存在"),
            "unreadable error: {error}"
        );
        assert!(!path.exists());
    }

    #[test]
    fn reveal_missing_path_fails_without_side_effects() {
        let path = missing_path("reveal");
        assert!(!path.exists());

        let error = reveal_path(&path).expect_err("定位不存在的路径应当失败");
        assert!(
            matches!(error, Error::NotFound(_)),
            "unexpected error: {error}"
        );
        assert!(
            error.to_string().contains("不存在"),
            "unreadable error: {error}"
        );
        assert!(!path.exists());
    }

    #[test]
    fn paths_with_nul_are_rejected_before_calling_shell() {
        // 仅构造含 NUL 的字符串路径，不触碰文件系统。
        let path = PathBuf::from("frameshelf\0invalid");
        let error = open_path(&path).expect_err("含 NUL 的路径应当失败");
        assert!(matches!(error, Error::NotFound(_) | Error::Invalid(_)));
        let error = reveal_path(&path).expect_err("含 NUL 的路径应当失败");
        assert!(matches!(error, Error::NotFound(_) | Error::Invalid(_)));
    }
}
