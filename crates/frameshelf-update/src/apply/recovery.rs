use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::cleanup::recover_interrupted_install;
use super::control::append_log;
use super::process::{CREATE_NO_WINDOW, spawn_detached};
use crate::package::APP_EXE_NAME;

/// 注册表 RunOnce 值名：两次目录改名之间进程消失后，下次登录由助手恢复旧版本。
const RECOVERY_RUNONCE_NAME: &str = "FrameShelfUpdateRecover";
const RECOVERY_FLAG: &str = "--recover-install";

/// 在 RunOnce 中登记恢复命令：若助手在两次改名之间崩溃/断电导致安装目录缺失，
/// 下次登录时助手会把临时 `.old-*` 改回原位并启动旧版本。
pub(super) fn register_recovery_runonce(target: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let helper =
        std::env::current_exe().map_err(|error| format!("无法确定更新助手路径：{error}"))?;
    let command = format!(
        "\"{}\" {} \"{}\"",
        helper.display(),
        RECOVERY_FLAG,
        target.display()
    );
    let status = Command::new("reg.exe")
        .args([
            "add",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce",
            "/v",
            RECOVERY_RUNONCE_NAME,
            "/t",
            "REG_SZ",
            "/d",
            &command,
            "/f",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|error| format!("无法登记更新恢复命令：{error}"))?;
    if !status.success() {
        return Err("登记更新恢复命令失败".to_string());
    }
    Ok(())
}

pub(super) fn clear_recovery_runonce() {
    use std::os::windows::process::CommandExt;
    let _ = Command::new("reg.exe")
        .args([
            "delete",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce",
            "/v",
            RECOVERY_RUNONCE_NAME,
            "/f",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

/// 解析恢复模式参数 `--recover-install <安装目录>`。
pub fn parse_recovery_args(args: &[String]) -> Option<PathBuf> {
    let index = args
        .iter()
        .position(|arg| arg.eq_ignore_ascii_case(RECOVERY_FLAG))?;
    args.get(index + 1).map(PathBuf::from)
}

/// 下次登录时执行的恢复入口：把切换中断留下的同级 `.old-*` 改回原位并启动旧版本。
pub fn run_recovery_install(install_dir: &Path) {
    let recovered = recover_interrupted_install(install_dir);
    let exe = install_dir.join(APP_EXE_NAME);
    if exe.is_file() {
        if let Err(error) = spawn_detached(&exe, &[], Some(install_dir)) {
            append_log(&format!("recovery spawn failed: {error}"));
        }
        append_log(&format!(
            "recovery run for {}: recovered={recovered}",
            install_dir.display()
        ));
        clear_recovery_runonce();
    } else {
        // 恢复失败时保留 RunOnce，下次登录继续重试；不要清掉唯一的自动恢复入口。
        append_log(&format!(
            "recovery run for {} failed: recovered={recovered}，将保留恢复命令",
            install_dir.display()
        ));
    }
}
