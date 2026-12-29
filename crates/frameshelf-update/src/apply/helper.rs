use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use super::args::{ApplyArgs, ApplyMode};
use super::backup::{discard_backup_after_restart, rollback_to_backup};
use super::cleanup::{cleanup_stage, recover_interrupted_install};
use super::control::{
    ApplyLock, append_log_to, apply_ready_path, mark_apply_ready, read_apply_request,
    remove_apply_request, updates_root,
};
use super::process::{
    process_image_path, restart_old_version, spawn_detached, wait_for_process_exit,
    watch_new_process,
};
use super::recovery::{clear_recovery_runonce, register_recovery_runonce};
use super::staging::prepare_replacement_signed;
use super::swap::switch_directories_with_preserve;
use super::validate::validate_request;
use super::version::read_executable_version;
use crate::package::{APP_DIR_NAME, APP_EXE_NAME, FILES_MANIFEST_NAME};

/// Entry point for `frameshelf.exe --apply-update`.
pub fn run_apply_update(args: &ApplyArgs) -> Result<(), String> {
    run_apply_update_in(args, &updates_root())
}

/// [`run_apply_update`] 的可测试版本：受控更新目录由调用方指定。
pub fn run_apply_update_in(args: &ApplyArgs, control_dir: &Path) -> Result<(), String> {
    // Never hold a working-directory handle inside the install directory we are
    // about to rename (Windows rejects directory renames while a process cwd is inside).
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let _ = std::env::set_current_dir(dir);
    }

    // 拿不到锁说明另一个助手正在处理它自己的请求：不能动它的请求文件。
    let lock = ApplyLock::acquire(control_dir)?;

    let result = match &args.mode {
        ApplyMode::Signed { token } => apply_locked(args, control_dir, token),
        ApplyMode::Legacy {
            source,
            target,
            restart,
        } => apply_locked_legacy(args, control_dir, source, target, restart),
    };
    match &result {
        Ok(()) => append_log_to(control_dir, "apply done"),
        Err(error) => append_log_to(control_dir, &format!("apply abort: {error}")),
    }
    remove_apply_request(control_dir);
    let _ = fs::remove_file(apply_ready_path(control_dir));
    drop(lock);
    result
}

fn apply_locked(args: &ApplyArgs, control_dir: &Path, token: &str) -> Result<(), String> {
    let request = read_apply_request(control_dir, token)?;
    let old_exe = process_image_path(args.wait_pid)?;
    if !old_exe
        .file_name()
        .map(|name| name.to_string_lossy().eq_ignore_ascii_case(APP_EXE_NAME))
        .unwrap_or(false)
    {
        return Err(format!(
            "发起更新的进程不是 {APP_EXE_NAME}：{}",
            old_exe.display()
        ));
    }
    let expected_install_dir = old_exe
        .parent()
        .ok_or_else(|| format!("无法确定发起更新的安装目录：{}", old_exe.display()))?;
    let installed_version = read_executable_version(&old_exe)
        .map_err(|error| format!("无法确认当前安装版本，拒绝更新：{error}"))?;
    let validated = validate_request(
        control_dir,
        &request,
        expected_install_dir,
        &installed_version,
    )?;
    let source = validated.source;
    let target = validated.target;
    let cleanup_dir = validated.cleanup_dir.clone();
    mark_apply_ready(control_dir, token)?;
    append_log_to(
        control_dir,
        &format!(
            "apply start pid={} version={} source={} target={}",
            args.wait_pid,
            request.version,
            source.display(),
            target.display()
        ),
    );

    // 上一次助手可能在两次改名之间中断；先把旧版本放回原位。
    recover_interrupted_install(&target);

    let result = apply_switch(
        args,
        control_dir,
        &source,
        &target,
        &validated.expected_files,
    );
    if let Some(directory) = cleanup_dir {
        let _ = fs::remove_dir_all(directory);
    }
    result
}

/// 兼容旧版本客户端（v1.3.0 及之前）的 `--source/--target/--restart` 启动协议。
///
/// 仍然不信任命令行路径：目标目录必须正是发起更新进程所在安装目录，暂存目录必须位于受控
/// 更新目录的 stage/FrameShelf 结构内且通过自身 files.sha256 校验，重启路径必须是目标安装
/// 目录下的 frameshelf.exe。校验通过后复用新助手的准备/切换/回滚流程。
fn apply_locked_legacy(
    args: &ApplyArgs,
    control_dir: &Path,
    source: &Path,
    target: &Path,
    restart: &Path,
) -> Result<(), String> {
    let old_exe = process_image_path(args.wait_pid)?;
    if !old_exe
        .file_name()
        .map(|name| name.to_string_lossy().eq_ignore_ascii_case(APP_EXE_NAME))
        .unwrap_or(false)
    {
        return Err(format!(
            "发起更新的进程不是 {APP_EXE_NAME}：{}",
            old_exe.display()
        ));
    }
    let expected_install_dir = old_exe
        .parent()
        .ok_or_else(|| format!("无法确定发起更新的安装目录：{}", old_exe.display()))?;
    let root = fs::canonicalize(control_dir)
        .map_err(|error| format!("更新目录不可用（{}）：{error}", control_dir.display()))?;
    let source = fs::canonicalize(source)
        .map_err(|error| format!("更新暂存目录不可用（{}）：{error}", source.display()))?;
    if !source.starts_with(&root)
        || source.file_name().and_then(|name| name.to_str()) != Some(APP_DIR_NAME)
        || source
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str())
            != Some("stage")
    {
        return Err(format!(
            "旧协议更新暂存目录不在受控更新目录内或结构无效：{}",
            source.display()
        ));
    }
    let canonical_target = fs::canonicalize(target)
        .map_err(|error| format!("安装目录不可用（{}）：{error}", target.display()))?;
    let canonical_expected = fs::canonicalize(expected_install_dir).map_err(|error| {
        format!(
            "无法确认发起更新的安装目录（{}）：{error}",
            expected_install_dir.display()
        )
    })?;
    if canonical_target != canonical_expected {
        return Err(format!(
            "拒绝旧协议更新安装目录之外的路径：{}",
            canonical_target.display()
        ));
    }
    let canonical_restart = fs::canonicalize(restart)
        .map_err(|error| format!("重启程序路径不可用（{}）：{error}", restart.display()))?;
    let expected_restart = fs::canonicalize(canonical_target.join(APP_EXE_NAME))
        .map_err(|error| format!("安装目录中的程序不可用：{error}"))?;
    if canonical_restart != expected_restart {
        return Err(format!("旧协议重启路径无效：{}", restart.display()));
    }
    crate::package::verify_staged_directory(&source)?;
    let installed_version = read_executable_version(&old_exe)
        .map_err(|error| format!("无法确认当前安装版本，拒绝更新：{error}"))?;
    let staged_version = read_executable_version(&source.join(APP_EXE_NAME))
        .map_err(|error| format!("无法确认暂存新版本版本，拒绝更新：{error}"))?;
    if staged_version <= installed_version {
        return Err(format!(
            "拒绝降级或重复安装：暂存版本 {staged_version} 不高于当前安装版本 {installed_version}"
        ));
    }
    let manifest_text = fs::read_to_string(source.join(FILES_MANIFEST_NAME))
        .map_err(|error| format!("无法读取暂存文件的 {FILES_MANIFEST_NAME}：{error}"))?;
    let expected = crate::package::parse_files_manifest(&manifest_text)?;

    append_log_to(
        control_dir,
        &format!(
            "legacy apply start pid={} source={} target={}",
            args.wait_pid,
            source.display(),
            canonical_target.display()
        ),
    );
    recover_interrupted_install(&canonical_target);
    apply_switch(args, control_dir, &source, &canonical_target, &expected)
}

fn apply_switch(
    args: &ApplyArgs,
    control_dir: &Path,
    source: &Path,
    target: &Path,
    expected_files: &BTreeMap<String, String>,
) -> Result<(), String> {
    if !wait_for_process_exit(args.wait_pid, 60_000)? {
        return Err("等待旧版本退出超时，已取消更新".to_string());
    }
    if !source.is_dir() {
        let _ = restart_old_version(target, &args.restart_args);
        return Err(format!("更新暂存目录不存在：{}", source.display()));
    }
    if !target.is_dir() {
        return Err(format!("安装目录不存在：{}", target.display()));
    }

    let (staging, preserve_backup) =
        match prepare_replacement_signed(source, target, expected_files) {
            Ok(result) => result,
            Err(error) => {
                let _ = restart_old_version(target, &args.restart_args);
                return Err(error);
            }
        };
    if let Err(error) = register_recovery_runonce(target) {
        let _ = fs::remove_dir_all(&staging);
        if target.is_dir() {
            let _ = restart_old_version(target, &args.restart_args);
        }
        return Err(error);
    }
    let backup = match switch_directories_with_preserve(&staging, target, preserve_backup) {
        Ok(path) => path,
        Err(error) => {
            if target.is_dir() {
                clear_recovery_runonce();
                let _ = restart_old_version(target, &args.restart_args);
            }
            return Err(error);
        }
    };
    append_log_to(
        control_dir,
        &format!("switched, backup={}", backup.display()),
    );

    let target_exe = target.join(APP_EXE_NAME);
    let failure = match spawn_detached(&target_exe, &args.restart_args, Some(target)) {
        Ok(mut child) => watch_new_process(&mut child),
        Err(error) => Some(error),
    };

    if let Some(reason) = failure {
        let message = rollback_to_backup(&backup, target, &reason, &args.restart_args);
        if target.is_dir() {
            clear_recovery_runonce();
        }
        append_log_to(control_dir, &format!("apply rollback: {message}"));
        return Err(message);
    }

    clear_recovery_runonce();
    // 重启成功后不需要保留旧版本备份；仅 preserve=1（含未合并内容）继续保留。
    match discard_backup_after_restart(&backup) {
        Ok(true) => append_log_to(
            control_dir,
            &format!("backup removed at {}", backup.display()),
        ),
        Ok(false) => append_log_to(
            control_dir,
            &format!("backup retained (preserve=1) at {}", backup.display()),
        ),
        Err(error) => append_log_to(control_dir, &format!("failed to remove backup: {error}")),
    }
    cleanup_stage(control_dir, source);
    Ok(())
}
