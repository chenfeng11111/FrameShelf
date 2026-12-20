//! 更新助手（`--apply-update`）：等待旧进程退出、原子替换安装目录并重启。
//!
//! 该模块不依赖 UI，可在进程启动早期独立运行。

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

use crate::package::APP_EXE_NAME;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 258;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyArgs {
    pub wait_pid: u32,
    pub source: PathBuf,
    pub target: PathBuf,
    pub restart: PathBuf,
    pub restart_args: Vec<String>,
}

/// Parse `--apply-update ...` arguments. Returns `None` when the flag is absent.
pub fn parse_apply_args(args: &[String]) -> Option<ApplyArgs> {
    if !args
        .iter()
        .any(|arg| arg.eq_ignore_ascii_case("--apply-update"))
    {
        return None;
    }
    let mut wait_pid = 0u32;
    let mut source: Option<PathBuf> = None;
    let mut target: Option<PathBuf> = None;
    let mut restart: Option<PathBuf> = None;
    let mut restart_args = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let (flag, inline_value) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_string())),
            None => (arg.as_str(), None),
        };
        let take_value = |index: &mut usize| -> Option<String> {
            if let Some(value) = inline_value.clone() {
                return Some(value);
            }
            *index += 1;
            args.get(*index).cloned()
        };
        if flag.eq_ignore_ascii_case("--wait-pid") {
            if let Some(value) = take_value(&mut index) {
                wait_pid = value.parse::<u32>().unwrap_or(0);
            }
        } else if flag.eq_ignore_ascii_case("--source") {
            if let Some(value) = take_value(&mut index) {
                source = Some(PathBuf::from(value));
            }
        } else if flag.eq_ignore_ascii_case("--target") {
            if let Some(value) = take_value(&mut index) {
                target = Some(PathBuf::from(value));
            }
        } else if flag.eq_ignore_ascii_case("--restart") {
            if let Some(value) = take_value(&mut index) {
                restart = Some(PathBuf::from(value));
            }
        } else if flag.eq_ignore_ascii_case("--restart-arg") {
            if let Some(value) = take_value(&mut index) {
                restart_args.push(value);
            }
        }
        index += 1;
    }
    Some(ApplyArgs {
        wait_pid,
        source: source?,
        target: target?,
        restart: restart?,
        restart_args,
    })
}

pub fn app_data_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("FrameShelf");
    }
    std::env::temp_dir().join("FrameShelf")
}

pub fn updates_root() -> PathBuf {
    app_data_dir().join("updates")
}

fn apply_log_path() -> PathBuf {
    updates_root().join("apply.log")
}

pub fn append_log(message: &str) {
    let path = apply_log_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{message}");
    }
}

/// Wait until `pid` exits or the timeout expires. Returns `Ok(true)` on exit.
pub fn wait_for_process_exit(pid: u32, timeout_ms: u32) -> Result<bool, String> {
    if pid == 0 {
        return Ok(true);
    }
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

fn unique_timestamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn rename_with_retry(from: &Path, to: &Path, attempts: u32) -> Result<(), String> {
    let mut last_error = None;
    for attempt in 0..attempts {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last_error = Some(error);
                if attempt + 1 < attempts {
                    thread::sleep(Duration::from_millis(250));
                }
            }
        }
    }
    Err(format!(
        "重命名失败 {} -> {}：{}",
        from.display(),
        to.display(),
        last_error
            .map(|error| error.to_string())
            .unwrap_or_default()
    ))
}

fn copy_dir_recursive(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| format!("无法创建目录 {}：{error}", to.display()))?;
    for entry in
        fs::read_dir(from).map_err(|error| format!("无法读取目录 {}：{error}", from.display()))?
    {
        let entry = entry.map_err(|error| format!("读取目录失败：{error}"))?;
        let path = entry.path();
        let dest = to.join(entry.file_name());
        if path.is_dir() {
            copy_dir_recursive(&path, &dest)?;
        } else {
            fs::copy(&path, &dest)
                .map_err(|error| format!("无法复制文件 {}：{error}", path.display()))?;
        }
    }
    Ok(())
}

fn move_dir_into_place(from: &Path, to: &Path) -> Result<(), String> {
    match rename_with_retry(from, to, 5) {
        Ok(()) => Ok(()),
        Err(rename_error) => {
            // Most likely cross-volume move; fall back to copy + delete.
            copy_dir_recursive(from, to).map_err(|copy_error| {
                let _ = fs::remove_dir_all(to);
                format!("{rename_error}；复制回退也失败：{copy_error}")
            })?;
            let _ = fs::remove_dir_all(from);
            Ok(())
        }
    }
}

/// Swap `target` with `source`, keeping the previous target as a backup directory.
/// Returns the backup path. On failure the original target is restored.
pub fn swap_directory(source: &Path, target: &Path) -> Result<PathBuf, String> {
    if !source.is_dir() {
        return Err(format!("更新暂存目录不存在：{}", source.display()));
    }
    if !target.is_dir() {
        return Err(format!("安装目录不存在：{}", target.display()));
    }
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "安装目录名称无效".to_string())?;
    let backup = target.with_file_name(format!("{name}.old-{}", unique_timestamp()));
    rename_with_retry(target, &backup, 8)?;
    if let Err(error) = move_dir_into_place(source, target) {
        let _ = fs::rename(&backup, target);
        return Err(format!("替换安装目录失败，已回滚：{error}"));
    }
    Ok(backup)
}

fn spawn_detached(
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

/// Entry point for `frameshelf.exe --apply-update`.
pub fn run_apply_update(args: &ApplyArgs) -> Result<(), String> {
    // Never hold a working-directory handle inside the install directory we are
    // about to rename (Windows rejects directory renames while a process cwd is inside).
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let _ = std::env::set_current_dir(dir);
    }
    append_log(&format!(
        "apply start pid={} source={} target={} restart={}",
        args.wait_pid,
        args.source.display(),
        args.target.display(),
        args.restart.display()
    ));
    if !wait_for_process_exit(args.wait_pid, 60_000)? {
        let message = "等待旧版本退出超时，已取消更新".to_string();
        append_log(&format!("apply abort: {message}"));
        return Err(message);
    }
    if !args.source.is_dir() {
        let message = format!("更新暂存目录不存在：{}", args.source.display());
        append_log(&format!("apply abort: {message}"));
        return Err(message);
    }
    if !args.target.is_dir() {
        let message = format!("安装目录不存在：{}", args.target.display());
        append_log(&format!("apply abort: {message}"));
        return Err(message);
    }
    let backup = match swap_directory(&args.source, &args.target) {
        Ok(path) => path,
        Err(error) => {
            append_log(&format!("apply abort: {error}"));
            return Err(error);
        }
    };
    append_log(&format!("swapped, backup={}", backup.display()));

    let target_exe = args.target.join(APP_EXE_NAME);
    match spawn_detached(&target_exe, &args.restart_args, Some(&args.target)) {
        Ok(mut child) => {
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut failed: Option<String> = None;
            while Instant::now() < deadline {
                match child.try_wait() {
                    Ok(Some(status)) if status.success() => break,
                    Ok(Some(status)) => {
                        failed = Some(format!("新版本启动后立即退出（{status}）"));
                        break;
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(100)),
                    Err(error) => {
                        failed = Some(format!("无法确认新版本状态：{error}"));
                        break;
                    }
                }
            }
            if let Some(message) = failed {
                append_log(&format!("apply rollback: {message}"));
                let failed_dir = args
                    .target
                    .with_file_name(format!("FrameShelf.failed-{}", unique_timestamp()));
                let _ = fs::rename(&args.target, &failed_dir);
                let _ = fs::rename(&backup, &args.target);
                let old_exe = args.target.join(APP_EXE_NAME);
                let _ = spawn_detached(&old_exe, &args.restart_args, Some(&args.target));
                let _ = fs::remove_dir_all(&failed_dir);
                return Err(message);
            }
        }
        Err(error) => {
            append_log(&format!("apply rollback: {error}"));
            let failed_dir = args
                .target
                .with_file_name(format!("FrameShelf.failed-{}", unique_timestamp()));
            let _ = fs::rename(&args.target, &failed_dir);
            let _ = fs::rename(&backup, &args.target);
            let old_exe = args.target.join(APP_EXE_NAME);
            let _ = spawn_detached(&old_exe, &args.restart_args, Some(&args.target));
            let _ = fs::remove_dir_all(&failed_dir);
            return Err(error);
        }
    }

    let _ = fs::remove_dir_all(&backup);
    // Remove the extracted stage and downloaded archive left next to the helper
    // (the helper executable itself stays locked until this process exits).
    if let Some(stage_dir) = args.source.parent() {
        let _ = fs::remove_dir_all(stage_dir);
    }
    if let Some(work_dir) = args.source.parent().and_then(|path| path.parent())
        && let Ok(entries) = fs::read_dir(work_dir)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.ends_with(".zip") || name.ends_with(".part") {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
    append_log("apply done");
    Ok(())
}

/// Best-effort cleanup of leftover backup/update directories on startup.
pub fn cleanup_stale_artifacts(install_dir: &Path, current_version: &str) {
    if let Some(name) = install_dir.file_name().and_then(|name| name.to_str()) {
        let prefix = format!("{name}.old-");
        let failed_prefix = format!("{name}.failed-");
        if let Some(parent) = install_dir.parent()
            && let Ok(entries) = fs::read_dir(parent)
        {
            for entry in entries.flatten() {
                let file_name = entry.file_name();
                let file_name = file_name.to_string_lossy();
                if (file_name.starts_with(&prefix) || file_name.starts_with(&failed_prefix))
                    && entry.path().is_dir()
                {
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
        }
    }
    let root = updates_root();
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                // Updates are only staged while the app is running; at startup
                // every leftover version directory is stale (including the
                // helper's temporary copy from a completed update).
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
    let _ = current_version;
}

/// Quick writability probe for the installation directory before downloading.
pub fn target_dir_writable(install_dir: &Path) -> bool {
    let probe = install_dir.join(format!(".frameshelf-write-test-{}", std::process::id()));
    match File::create(&probe) {
        Ok(mut file) => {
            let _ = file.write_all(b"ok");
            drop(file);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_apply_arguments() {
        let args: Vec<String> = [
            "--apply-update",
            "--wait-pid",
            "1234",
            "--source",
            r"C:\stage\FrameShelf",
            "--target",
            r"C:\Apps\FrameShelf",
            "--restart",
            r"C:\Apps\FrameShelf\frameshelf.exe",
        ]
        .iter()
        .map(|value| value.to_string())
        .collect();
        let parsed = parse_apply_args(&args).unwrap();
        assert_eq!(parsed.wait_pid, 1234);
        assert_eq!(parsed.source, PathBuf::from(r"C:\stage\FrameShelf"));
        assert_eq!(parsed.target, PathBuf::from(r"C:\Apps\FrameShelf"));
        assert_eq!(
            parsed.restart,
            PathBuf::from(r"C:\Apps\FrameShelf\frameshelf.exe")
        );
        assert!(parse_apply_args(&["--version".to_string()]).is_none());
    }

    #[test]
    fn swaps_directories_and_keeps_backup() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("FrameShelf");
        let source = dir.path().join("stage").join("FrameShelf");
        fs::create_dir_all(&target).unwrap();
        fs::create_dir_all(&source).unwrap();
        fs::write(target.join("frameshelf.exe"), b"old").unwrap();
        fs::write(target.join("old-only.txt"), b"old").unwrap();
        fs::write(source.join("frameshelf.exe"), b"new").unwrap();

        let backup = swap_directory(&source, &target).unwrap();
        assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"new");
        assert!(!target.join("old-only.txt").exists());
        assert_eq!(fs::read(backup.join("frameshelf.exe")).unwrap(), b"old");
        assert!(backup.is_dir());
        fs::remove_dir_all(&backup).unwrap();
    }

    #[test]
    fn swap_rolls_back_when_source_missing() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("FrameShelf");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("frameshelf.exe"), b"old").unwrap();
        let error = swap_directory(&dir.path().join("missing"), &target).unwrap_err();
        assert!(error.contains("不存在"));
        assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"old");
    }
}
