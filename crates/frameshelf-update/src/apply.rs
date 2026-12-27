//! 更新助手（`--apply-update`）：等待旧进程退出、准备并切换安装目录、启动新版并在失败时回滚。
//!
//! 该模块不依赖 UI，可在进程启动早期独立运行。
//!
//! # 安全性约定
//!
//! - **目标目录不来自命令行。** 安装目录与暂存目录由主程序写入
//!   `%LOCALAPPDATA%\FrameShelf\updates\apply-request.json`，助手用一次性令牌核对后读取；
//!   任何本机进程都无法再让助手替换或删除任意可写目录。
//! - **载荷之外的内容一律保留。** 新目录先在安装目录旁完整准备
//!   （`FrameShelf.new-<时间戳>`：载荷副本 + 安装目录中载荷之外内容的副本），因此卸载程序、
//!   `sources/`、用户自建文件都不会被删除。
//! - **先准备、后切换。** 全部复制与校验完成后才做“安装目录 → 临时 `.old-<时间戳>`、
//!   新目录 → 安装目录”两次改名，再把旧版本目录移入安装目录内保存；每次改名与回滚都检查
//!   结果，失败时保留旧版本目录。
//! - **重启成功后不保留备份。** 新版本重启通过健康检查后立即删除旧版本目录；若删除失败
//!   或助手中断，启动清理也会在安装目录完整时补删。仅当备份包含未能合并进新版本的内容
//!   （链接、与载荷同名的旧文件等）时标记 `preserve=1`，这类备份永不自动清理。
//! - **中断可恢复。** 启动时若发现安装目录缺失而存在 `.old-*`，自动把旧版本改回原位。

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, WaitForSingleObject,
};

use crate::manifest::{UpdateManifest, WINDOWS_TARGET};
use crate::package::{
    APP_DIR_NAME, APP_EXE_NAME, FILES_MANIFEST_NAME, verify_staged_against_files,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 258;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

/// 新版本启动后观察其是否立即退出的时长。
const HEALTH_CHECK_WINDOW: Duration = Duration::from_secs(30);

/// 标记旧版本备份目录的标记文件（`has_owned_marker` 据此识别助手创建的备份）。
const BACKUP_MARKER_NAME: &str = ".frameshelf-backup";

/// 标记更新助手创建的临时目录（`.new-*` / `.failed-*`）；清理只处理带此标记的目录。
const UPDATE_MARKER_NAME: &str = ".frameshelf-update";

/// 记录更新请求（目标目录、暂存目录、令牌）的文件名。
const APPLY_REQUEST_NAME: &str = "apply-request.json";

/// 记录正在运行的更新助手进程号的文件名。
const APPLY_LOCK_NAME: &str = "apply.lock";

/// 助手完成请求校验后写入的握手文件；主程序确认后才允许自身退出，避免校验时
/// 发起更新的进程已经结束而无法安装目录。
const APPLY_READY_NAME: &str = "apply-ready";

/// 注册表 RunOnce 值名：两次目录改名之间进程消失后，下次登录由助手恢复旧版本。
const RECOVERY_RUNONCE_NAME: &str = "FrameShelfUpdateRecover";
const RECOVERY_FLAG: &str = "--recover-install";

/// 更新助手从命令行接收的参数（目录路径全部来自请求文件，而不是命令行）。
///
/// `Legacy` 仅用于兼容旧版本客户端通过 `--source/--target/--restart` 启动新助手的协议。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyMode {
    Signed {
        /// 一次性令牌，必须与请求文件中的令牌一致。
        token: String,
    },
    Legacy {
        source: PathBuf,
        target: PathBuf,
        restart: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyArgs {
    pub wait_pid: u32,
    pub mode: ApplyMode,
    pub restart_args: Vec<String>,
}

/// 主程序写给更新助手的请求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ApplyRequest {
    token: String,
    target: String,
    source: String,
    version: String,
    /// 已签名更新清单原文；助手用内置公钥重新验签并核对暂存文件哈希。
    manifest: String,
    /// 清单的十六进制 Ed25519 签名。
    signature: String,
}

/// 解析 `--apply-update ...` 参数。
///
/// - 未出现 `--apply-update` 时返回 `None`（正常启动流程）；
/// - 出现但参数缺失、重复或非法时返回 `Some(Err(..))`，调用方必须报错退出，
///   而不是悄悄进入正常 UI 启动流程。
pub fn parse_apply_args(args: &[String]) -> Option<Result<ApplyArgs, String>> {
    if !args
        .iter()
        .any(|arg| arg.eq_ignore_ascii_case("--apply-update"))
    {
        return None;
    }

    let mut wait_pid: Option<u32> = None;
    let mut token: Option<String> = None;
    let mut legacy_source: Option<PathBuf> = None;
    let mut legacy_target: Option<PathBuf> = None;
    let mut legacy_restart: Option<PathBuf> = None;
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

        if flag.eq_ignore_ascii_case("--apply-update") {
            if inline_value.is_some() {
                return Some(Err("--apply-update 不接受取值".to_string()));
            }
        } else if flag.eq_ignore_ascii_case("--wait-pid") {
            if wait_pid.is_some() {
                return Some(Err("--wait-pid 重复出现".to_string()));
            }
            let Some(value) = take_value(&mut index) else {
                return Some(Err("--wait-pid 缺少取值".to_string()));
            };
            match value.parse::<u32>() {
                Ok(parsed) => wait_pid = Some(parsed),
                Err(_) => {
                    return Some(Err(format!("--wait-pid 的取值无效：{value}")));
                }
            }
        } else if flag.eq_ignore_ascii_case("--token") {
            if token.is_some() {
                return Some(Err("--token 重复出现".to_string()));
            }
            match take_value(&mut index) {
                Some(value) if !value.is_empty() => token = Some(value),
                _ => return Some(Err("--token 缺少取值".to_string())),
            }
        } else if flag.eq_ignore_ascii_case("--restart-arg") {
            match take_value(&mut index) {
                Some(value) => restart_args.push(value),
                None => return Some(Err("--restart-arg 缺少取值".to_string())),
            }
        } else if flag.eq_ignore_ascii_case("--source") {
            if legacy_source.is_some() {
                return Some(Err("--source 重复出现".to_string()));
            }
            match take_value(&mut index) {
                Some(value) if !value.is_empty() => legacy_source = Some(PathBuf::from(value)),
                _ => return Some(Err("--source 缺少取值".to_string())),
            }
        } else if flag.eq_ignore_ascii_case("--target") {
            if legacy_target.is_some() {
                return Some(Err("--target 重复出现".to_string()));
            }
            match take_value(&mut index) {
                Some(value) if !value.is_empty() => legacy_target = Some(PathBuf::from(value)),
                _ => return Some(Err("--target 缺少取值".to_string())),
            }
        } else if flag.eq_ignore_ascii_case("--restart") {
            if legacy_restart.is_some() {
                return Some(Err("--restart 重复出现".to_string()));
            }
            match take_value(&mut index) {
                Some(value) if !value.is_empty() => legacy_restart = Some(PathBuf::from(value)),
                _ => return Some(Err("--restart 缺少取值".to_string())),
            }
        } else {
            return Some(Err(format!("未知的更新助手参数：{arg}")));
        }

        index += 1;
    }

    let mode = match (token, legacy_source, legacy_target, legacy_restart) {
        (Some(token), None, None, None) => ApplyMode::Signed { token },
        (None, Some(source), Some(target), Some(restart)) => {
            if wait_pid.is_none() {
                return Some(Err("旧协议参数缺少 --wait-pid".to_string()));
            }
            ApplyMode::Legacy {
                source,
                target,
                restart,
            }
        }
        (None, None, None, None) => return Some(Err("缺少 --token".to_string())),
        _ => return Some(Err("更新助手新旧协议参数不能混用或不完整".to_string())),
    };

    Some(Ok(ApplyArgs {
        wait_pid: wait_pid.unwrap_or(0),
        mode,
        restart_args,
    }))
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

pub fn append_log(message: &str) {
    append_log_to(&updates_root(), message);
}

/// 读取可执行文件的 Windows 版本资源（major.minor.patch）。
fn read_executable_version(path: &Path) -> Result<frameshelf_core::version::Version, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut handle = 0u32;
    // SAFETY: `wide` 是以 NUL 结尾的路径；`handle` 是有效的可选输出指针。
    let size = unsafe { GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle) };
    if size == 0 {
        return Err(format!(
            "无法读取 {} 的版本资源：{}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    let mut data = vec![0u8; size as usize];
    // SAFETY: `data` 容量为 `size` 字节；路径与缓冲区在调用期间有效。
    let loaded = unsafe {
        GetFileVersionInfoW(
            wide.as_ptr(),
            0,
            size,
            data.as_mut_ptr().cast::<std::ffi::c_void>(),
        )
    };
    if loaded == 0 {
        return Err(format!(
            "读取 {} 的版本资源失败：{}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    let query: Vec<u16> = "\\".encode_utf16().chain(std::iter::once(0)).collect();
    let mut value: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut value_len = 0u32;
    // SAFETY: `data` 是有效的版本资源块；`query` 以 NUL 结尾；输出指针有效。
    let found = unsafe {
        VerQueryValueW(
            data.as_ptr().cast::<std::ffi::c_void>(),
            query.as_ptr(),
            &mut value,
            &mut value_len,
        )
    };
    if found == 0 || value.is_null() || value_len < 16 {
        return Err(format!("{} 的版本资源缺少固定文件信息", path.display()));
    }
    // VS_FIXEDFILEINFO：dwFileVersionMS 位于第 3 个 u32，dwFileVersionLS 位于第 4 个 u32。
    // SAFETY: 上面确认缓冲区至少包含 16 字节，指针对齐由系统版本 API 返回。
    let words = unsafe { std::slice::from_raw_parts(value.cast::<u32>(), 4) };
    let ms = words[2];
    let ls = words[3];
    Ok(frameshelf_core::version::Version::new(
        u64::from(ms >> 16),
        u64::from(ms & 0xFFFF),
        u64::from(ls >> 16),
    ))
}

fn append_log_to(directory: &Path, message: &str) {
    let path = directory.join("apply.log");
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{message}");
    }
}

/// 生成 256 位随机令牌（系统首选随机数生成器）。
pub fn generate_token() -> Result<String, String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };

    let mut bytes = [0u8; 32];
    // SAFETY: `bytes` 是有效的可写缓冲区，长度与 `cbbuffer` 一致；算法句柄为空时必须配合
    // `BCRYPT_USE_SYSTEM_PREFERRED_RNG` 使用。
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(format!("无法生成更新令牌（NTSTATUS {status:#x}）"));
    }
    Ok(crate::verify::hex_encode(&bytes))
}

/// 在 RunOnce 中登记恢复命令：若助手在两次改名之间崩溃/断电导致安装目录缺失，
/// 下次登录时助手会把临时 `.old-*` 改回原位并启动旧版本。
fn register_recovery_runonce(target: &Path) -> Result<(), String> {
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

fn clear_recovery_runonce() {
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

/// 把更新请求写入受控更新目录；助手只能按其中的目标目录工作。
pub fn write_apply_request(
    control_dir: &Path,
    token: &str,
    target: &Path,
    source: &Path,
    version: &str,
    manifest: &str,
    signature: &str,
) -> Result<(), String> {
    let request = ApplyRequest {
        token: token.to_string(),
        target: target.to_string_lossy().into_owned(),
        source: source.to_string_lossy().into_owned(),
        version: version.to_string(),
        manifest: manifest.to_string(),
        signature: signature.to_string(),
    };
    let bytes =
        serde_json::to_vec(&request).map_err(|error| format!("无法序列化更新请求：{error}"))?;
    fs::create_dir_all(control_dir)
        .map_err(|error| format!("无法创建更新目录 {}：{error}", control_dir.display()))?;
    crate::verify::write_atomic(&control_dir.join(APPLY_REQUEST_NAME), &bytes)
}

fn read_apply_request(control_dir: &Path, token: &str) -> Result<ApplyRequest, String> {
    let path = control_dir.join(APPLY_REQUEST_NAME);
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("缺少更新请求（{}）：{error}", path.display()))?;
    let request: ApplyRequest =
        serde_json::from_str(&text).map_err(|error| format!("更新请求无效：{error}"))?;
    if request.token != token {
        return Err("更新请求令牌不匹配".to_string());
    }
    Ok(request)
}

fn remove_apply_request(control_dir: &Path) {
    let _ = fs::remove_file(control_dir.join(APPLY_REQUEST_NAME));
}

pub(crate) fn apply_ready_path(control_dir: &Path) -> PathBuf {
    control_dir.join(APPLY_READY_NAME)
}

fn mark_apply_ready(control_dir: &Path, token: &str) -> Result<(), String> {
    crate::verify::write_atomic(&apply_ready_path(control_dir), token.as_bytes())
}

/// 经路径校验与签名校验后的更新请求。
#[derive(Debug)]
struct ValidatedRequest {
    source: PathBuf,
    target: PathBuf,
    expected_files: BTreeMap<String, String>,
    /// 旧清单（无文件列表）需要由助手重新解压到临时目录时产生的清理路径。
    cleanup_dir: Option<PathBuf>,
}

/// 校验请求中的路径：暂存目录必须位于受控更新目录内，安装目录必须与发起更新的
/// 进程（`frameshelf.exe`）所在目录一致，避免本机任意进程借助手替换任意可写目录。
fn validate_request(
    control_dir: &Path,
    request: &ApplyRequest,
    expected_install_dir: &Path,
    installed_version: &frameshelf_core::version::Version,
) -> Result<ValidatedRequest, String> {
    validate_request_with_key_and_version(
        control_dir,
        request,
        expected_install_dir,
        crate::UPDATE_PUBLIC_KEY_HEX,
        Some(installed_version),
    )
}

#[cfg(test)]
fn validate_request_with_key(
    control_dir: &Path,
    request: &ApplyRequest,
    expected_install_dir: &Path,
    public_key_hex: &str,
) -> Result<ValidatedRequest, String> {
    validate_request_with_key_and_version(
        control_dir,
        request,
        expected_install_dir,
        public_key_hex,
        None,
    )
}

fn validate_request_with_key_and_version(
    control_dir: &Path,
    request: &ApplyRequest,
    expected_install_dir: &Path,
    public_key_hex: &str,
    installed_version: Option<&frameshelf_core::version::Version>,
) -> Result<ValidatedRequest, String> {
    let root = fs::canonicalize(control_dir)
        .map_err(|error| format!("更新目录不可用（{}）：{error}", control_dir.display()))?;
    let source = fs::canonicalize(&request.source)
        .map_err(|error| format!("更新暂存目录不可用（{}）：{error}", request.source))?;
    if !source.starts_with(&root) {
        return Err(format!(
            "更新暂存目录不在受控更新目录内：{}",
            source.display()
        ));
    }
    if source.file_name().and_then(|name| name.to_str()) != Some(crate::package::APP_DIR_NAME)
        || source
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str())
            != Some("stage")
    {
        return Err(format!(
            "更新暂存目录结构无效（应为 <更新目录>/.../stage/{}/）：{}",
            crate::package::APP_DIR_NAME,
            source.display()
        ));
    }
    let target = PathBuf::from(&request.target);
    if !target.is_absolute() {
        return Err(format!("安装目录必须是绝对路径：{}", target.display()));
    }
    let canonical_target = fs::canonicalize(&target)
        .map_err(|error| format!("安装目录不可用（{}）：{error}", target.display()))?;
    let canonical_expected = fs::canonicalize(expected_install_dir).map_err(|error| {
        format!(
            "无法确认发起更新的安装目录（{}）：{error}",
            expected_install_dir.display()
        )
    })?;
    if canonical_target != canonical_expected {
        return Err(format!(
            "拒绝更新安装目录之外的路径：{}（发起更新的安装目录为 {}）",
            canonical_target.display(),
            canonical_expected.display()
        ));
    }

    // 用客户端内置公钥重新验证清单签名：同用户进程即使能写受控更新目录，
    // 也无法伪造被签名的最新版本清单和文件哈希。
    if request.manifest.trim().is_empty() || request.signature.trim().is_empty() {
        return Err("更新请求缺少已签名更新清单，拒绝安装".to_string());
    }
    crate::verify::verify_ed25519_hex(
        request.manifest.as_bytes(),
        request.signature.trim(),
        public_key_hex,
    )
    .map_err(|error| format!("更新清单签名校验失败：{error}"))?;
    let manifest = UpdateManifest::parse(request.manifest.as_bytes())
        .map_err(|error| format!("更新清单无效：{error}"))?;
    let manifest_version = manifest.version()?;
    if manifest_version.to_string() != request.version {
        return Err(format!(
            "更新清单版本（{manifest_version}）与请求版本（{}）不一致",
            request.version
        ));
    }
    if let Some(installed) = installed_version
        && manifest_version <= *installed
    {
        return Err(format!(
            "拒绝降级或重复安装：目标版本 {manifest_version} 不高于当前安装版本 {installed}"
        ));
    }
    let asset = manifest
        .asset_for(WINDOWS_TARGET)
        .ok_or_else(|| format!("更新清单中没有适用于 {WINDOWS_TARGET} 的安装包"))?;
    let asset_sha = asset.sha256.trim().to_ascii_lowercase();
    if asset_sha.len() != 64 || !asset_sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("更新清单中的包 sha256 无效".to_string());
    }

    if !asset.files.is_empty() {
        let normalized = crate::normalize_manifest_files(&asset.files)?;
        let expected: BTreeMap<String, String> = normalized
            .into_iter()
            .map(|file| (file.path, file.sha256))
            .collect();
        verify_staged_against_files(&source, &expected)?;
        return Ok(ValidatedRequest {
            source,
            target: canonical_target,
            expected_files: expected,
            cleanup_dir: None,
        });
    }

    // 兼容旧清单：只签了更新包整体 sha256。核对 zip 哈希后由助手自己重新解压，
    // 不信任暂存目录里的文件。
    let zip_path = source
        .parent()
        .and_then(Path::parent)
        .map(|work_dir| work_dir.join("update.zip"))
        .ok_or_else(|| "无法定位更新包".to_string())?;
    let verified_zip = control_dir.join(format!("verified-zip-{}.zip", unique_timestamp()));
    let zip_sha = match hash_file_to_copy(&zip_path, &verified_zip) {
        Ok(sha) => sha,
        Err(error) => {
            let _ = fs::remove_file(&verified_zip);
            return Err(error);
        }
    };
    if zip_sha != asset_sha {
        let _ = fs::remove_file(&verified_zip);
        return Err("更新包 SHA-256 校验失败".to_string());
    }
    let verify_root = control_dir.join(format!("verified-{}", unique_timestamp()));
    let extracted = match crate::package::verify_and_extract(&verified_zip, &verify_root) {
        Ok(extracted) => extracted,
        Err(error) => {
            let _ = fs::remove_file(&verified_zip);
            let _ = fs::remove_dir_all(&verify_root);
            return Err(error);
        }
    };
    let _ = fs::remove_file(&verified_zip);
    let manifest_text = fs::read_to_string(extracted.join(FILES_MANIFEST_NAME))
        .map_err(|error| format!("无法读取已验证更新包的 {FILES_MANIFEST_NAME}：{error}"))?;
    let expected = crate::package::parse_files_manifest(&manifest_text)?;
    verify_staged_against_files(&extracted, &expected)?;
    Ok(ValidatedRequest {
        source: extracted,
        target: canonical_target,
        expected_files: expected,
        cleanup_dir: Some(verify_root),
    })
}

/// 复制更新包到受控临时文件，同时计算源内容的 SHA-256（只读取一次源文件，消除
/// 先哈希后按路径重新打开之间的 TOCTOU）。
fn hash_file_to_copy(source: &Path, destination: &Path) -> Result<String, String> {
    let mut input = File::open(source)
        .map_err(|error| format!("无法打开更新包 {}：{error}", source.display()))?;
    let mut output = File::create(destination)
        .map_err(|error| format!("无法创建验证副本 {}：{error}", destination.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let read = input
            .read(&mut buffer)
            .map_err(|error| format!("读取更新包失败：{error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        output
            .write_all(&buffer[..read])
            .map_err(|error| format!("写入验证副本失败：{error}"))?;
    }
    output
        .sync_all()
        .map_err(|error| format!("落盘验证副本失败：{error}"))?;
    Ok(crate::verify::hex_encode(&hasher.finalize()))
}

/// 标记更新助手正在运行的锁；助手退出（含 panic 展开）时删除。
struct ApplyLock {
    path: PathBuf,
}

impl ApplyLock {
    fn acquire(control_dir: &Path) -> Result<Self, String> {
        let path = control_dir.join(APPLY_LOCK_NAME);
        if let Ok(text) = fs::read_to_string(&path)
            && process_is_alive(text.trim().parse::<u32>().unwrap_or(0))
        {
            return Err("另一个更新助手正在运行".to_string());
        }
        fs::create_dir_all(control_dir)
            .map_err(|error| format!("无法创建更新目录 {}：{error}", control_dir.display()))?;
        fs::write(&path, std::process::id().to_string())
            .map_err(|error| format!("无法写入 {}：{error}", path.display()))?;
        Ok(Self { path })
    }
}

impl Drop for ApplyLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// 是否有更新助手仍在运行（锁文件中的进程是否存活）。
fn helper_in_progress(control_dir: &Path) -> bool {
    fs::read_to_string(control_dir.join(APPLY_LOCK_NAME))
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
        .is_some_and(process_is_alive)
}

fn process_is_alive(pid: u32) -> bool {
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
fn process_image_path(pid: u32) -> Result<PathBuf, String> {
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

fn unique_timestamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

/// 安装目录旁的同级目录：`<名称>.<suffix>-<时间戳>`。
fn sibling_with_suffix(target: &Path, suffix: &str) -> Result<PathBuf, String> {
    Ok(target.with_file_name(named_with_suffix(target, suffix)?))
}

/// `<名称>.<suffix>-<时间戳>`，用于安装目录内的备份目录与同级临时目录。
fn named_with_suffix(target: &Path, suffix: &str) -> Result<String, String> {
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "安装目录名称无效".to_string())?;
    Ok(format!("{name}.{suffix}-{}", unique_timestamp()))
}

/// 安装目录内旧版本备份的名称前缀：`<名称>.old-`。
fn backup_prefix(target: &Path) -> Result<String, String> {
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "安装目录名称无效".to_string())?;
    Ok(format!("{name}.old-"))
}

/// 是否是由更新助手创建、可识别为旧版本备份的目录。
fn is_owned_backup(path: &Path, prefix: &str) -> bool {
    path.is_dir()
        && !is_reparse_point(path)
        && has_owned_marker(path, BACKUP_MARKER_NAME)
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(prefix))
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

fn is_reparse_point(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    fs::symlink_metadata(path).map_or(true, |metadata| {
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    })
}

/// 递归复制目录。目录联接与符号链接不会被跟随（其目标可能位于目录之外），
/// 只在日志中记录；调用方据此决定是否继续。
fn copy_dir_recursive(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|error| format!("无法创建目录 {}：{error}", to.display()))?;
    for entry in
        fs::read_dir(from).map_err(|error| format!("无法读取目录 {}：{error}", from.display()))?
    {
        let entry = entry.map_err(|error| format!("读取目录失败：{error}"))?;
        let path = entry.path();
        let dest = to.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|error| format!("无法读取 {}：{error}", path.display()))?;

        if is_reparse_point(&path) {
            append_log(&format!("复制时跳过目录联接/符号链接：{}", path.display()));
            continue;
        }

        if file_type.is_dir() {
            copy_dir_recursive(&path, &dest)?;
        } else if file_type.is_file() {
            fs::copy(&path, &dest)
                .map_err(|error| format!("无法复制文件 {}：{error}", path.display()))?;
        }
    }
    Ok(())
}

/// 把 `old_dir` 中不在载荷里的内容复制到 `new_dir`。
///
/// - 载荷中已有同名文件：保留载荷版本，旧文件保留在 `.old-*` 备份中并要求永不自动清理；
/// - 载荷中已有同名目录：逐项合并，载荷之外的文件仍然保留；
/// - 载荷中没有的条目（卸载程序、`sources/`、用户文件等）：整项复制；
/// - 无法复制的链接或与载荷冲突的条目同样标记为需要保留备份。
///
/// 返回 `true` 表示安装目录中有无法完全复制进新目录的内容，旧版本备份不得自动清理。
fn preserve_extra_entries(old_dir: &Path, new_dir: &Path) -> Result<bool, String> {
    let mut preserve_backup = false;
    for entry in fs::read_dir(old_dir)
        .map_err(|error| format!("无法读取目录 {}：{error}", old_dir.display()))?
    {
        let entry = entry.map_err(|error| format!("读取目录失败：{error}"))?;
        let old_path = entry.path();
        let new_path = new_dir.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|error| format!("无法读取 {}：{error}", old_path.display()))?;

        if is_reparse_point(&old_path) {
            // 链接指向的数据不在安装目录内，不会被本次更新触碰；链接本身无法在不跟随的
            // 前提下可靠复制，因此保留在 `.old-*` 备份中并禁止自动清理。
            preserve_backup = true;
            append_log(&format!(
                "保留内容时跳过目录联接/符号链接（旧版本备份将保留，不自动清理）：{}",
                old_path.display()
            ));
            continue;
        }

        if file_type.is_dir()
            && has_owned_marker(&old_path, BACKUP_MARKER_NAME)
            && old_path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".old-"))
        {
            // 安装目录内已有的旧版本备份不复制进新版本，避免备份嵌套或被重复携带。
            append_log(&format!(
                "跳过旧版本备份目录（保留在原安装目录备份中）：{}",
                old_path.display()
            ));
            continue;
        }

        if file_type.is_dir() {
            if new_path.is_dir() {
                preserve_backup |= preserve_extra_entries(&old_path, &new_path)?;
            } else if !new_path.exists() {
                copy_dir_recursive(&old_path, &new_path)?;
            } else {
                preserve_backup = true;
                append_log(&format!(
                    "旧目录与载荷同名条目类型冲突，旧内容保留在旧版本备份中：{}",
                    old_path.display()
                ));
            }
        } else if file_type.is_file() {
            if !new_path.exists() {
                fs::copy(&old_path, &new_path)
                    .map_err(|error| format!("无法复制文件 {}：{error}", old_path.display()))?;
            } else {
                preserve_backup = true;
                append_log(&format!(
                    "旧文件与载荷同名，旧文件保留在旧版本备份中：{}",
                    old_path.display()
                ));
            }
        }
    }
    Ok(preserve_backup)
}

/// 在安装目录旁准备替换用的新目录：载荷副本 + 载荷之外内容的副本。
///
/// 返回准备好的暂存目录以及“旧版本备份不得自动清理”的标记。
fn prepare_replacement_inner(
    source: &Path,
    target: &Path,
    verify: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(PathBuf, bool), String> {
    if !source.is_dir() {
        return Err(format!("更新暂存目录不存在：{}", source.display()));
    }
    if !target.is_dir() {
        return Err(format!("安装目录不存在：{}", target.display()));
    }

    let staging = sibling_with_suffix(target, "new")?;
    if staging.exists() {
        fs::remove_dir_all(&staging)
            .map_err(|error| format!("无法清理 {}：{error}", staging.display()))?;
    }

    let mut preserve_backup = false;
    let prepared = copy_dir_recursive(source, &staging)
        .and_then(|()| verify(&staging))
        .and_then(|()| {
            preserve_backup = preserve_extra_entries(target, &staging)?;
            Ok(())
        });

    if let Err(error) = prepared {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    if let Err(error) = write_update_marker(&staging, "staging") {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    Ok((staging, preserve_backup))
}

fn write_update_marker(directory: &Path, kind: &str) -> Result<(), String> {
    let marker = format!("created={}\nkind={kind}\n", unique_timestamp());
    fs::write(directory.join(UPDATE_MARKER_NAME), marker).map_err(|error| {
        format!(
            "无法写入更新目录标记 {}：{error}",
            directory.join(UPDATE_MARKER_NAME).display()
        )
    })
}

/// 目录是否由更新助手创建（带有效标记）；外部同名目录绝不据此删除或恢复。
fn has_owned_marker(directory: &Path, marker_name: &str) -> bool {
    fs::read_to_string(directory.join(marker_name))
        .is_ok_and(|text| text.lines().any(|line| line.trim().starts_with("created=")))
}

fn remove_update_marker(directory: &Path) {
    let path = directory.join(UPDATE_MARKER_NAME);
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => append_log(&format!(
            "failed to remove update marker {}: {error}",
            path.display()
        )),
    }
}

/// 在安装目录旁准备替换用的新目录：载荷副本（校验 `files.sha256`）+ 载荷之外内容的副本。
///
/// 任何一步失败都会删除准备中的目录并返回错误；安装目录保持原样。
pub fn prepare_replacement(source: &Path, target: &Path) -> Result<PathBuf, String> {
    prepare_replacement_inner(source, target, crate::package::verify_staged_directory)
        .map(|(staging, _)| staging)
}

fn prepare_replacement_signed(
    source: &Path,
    target: &Path,
    expected: &BTreeMap<String, String>,
) -> Result<(PathBuf, bool), String> {
    prepare_replacement_inner(source, target, |staging| {
        verify_staged_against_files(staging, expected)
    })
}

/// 切换安装目录：`target` → 同级临时 `.old-<时间戳>`，然后 `staging` → `target`，
/// 最后把旧版本目录移入 `target` 内保存（`target/<名称>.old-<时间戳>`）。
///
/// 返回备份目录路径。第二次改名失败时会改回旧目录并检查结果；回滚也失败时旧版本
/// 保留在临时备份路径，错误信息中包含该路径。旧安装目录内已有的备份会先移入新安装
/// 目录，避免嵌套进新的旧版本备份。
pub fn switch_directories(staging: &Path, target: &Path) -> Result<PathBuf, String> {
    switch_directories_with_preserve(staging, target, false)
}

fn switch_directories_with_preserve(
    staging: &Path,
    target: &Path,
    preserve_backup: bool,
) -> Result<PathBuf, String> {
    let backup_name = named_with_suffix(target, "old")?;
    let temp_backup = target.with_file_name(&backup_name);
    rename_with_retry(target, &temp_backup, 8)?;
    let marker = if preserve_backup {
        format!("created={}\npreserve=1\n", unique_timestamp())
    } else {
        format!("created={}\n", unique_timestamp())
    };
    if let Err(error) = fs::write(temp_backup.join(BACKUP_MARKER_NAME), &marker) {
        append_log(&format!(
            "failed to write backup marker in {}: {error}",
            temp_backup.display()
        ));
    }
    if let Err(error) = rename_with_retry(staging, target, 8) {
        let _ = fs::remove_file(temp_backup.join(BACKUP_MARKER_NAME));
        return Err(match rename_with_retry(&temp_backup, target, 8) {
            Ok(()) => format!("替换安装目录失败，已回滚：{error}"),
            Err(rollback_error) => format!(
                "替换安装目录失败：{error}；回滚也失败：{rollback_error}。旧版本保留在 {}",
                temp_backup.display()
            ),
        });
    }

    // 把旧安装目录里已经存在的旧版本备份移到新安装目录的顶层，随后再把本次旧版本目录
    // 整体移入安装目录；拿不到旧备份时给本次备份标记 preserve=1，避免连带删除旧备份。
    let prefix = backup_prefix(target)?;
    let mut has_nested_backups = false;
    if let Ok(entries) = fs::read_dir(&temp_backup) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !is_owned_backup(&path, &prefix) {
                continue;
            }
            let dest = target.join(entry.file_name());
            if dest.exists() {
                has_nested_backups = true;
                append_log(&format!(
                    "旧版本备份目标已存在，保留嵌套备份：{}",
                    dest.display()
                ));
                continue;
            }
            if let Err(error) = rename_with_retry(&path, &dest, 8) {
                has_nested_backups = true;
                append_log(&format!("移出旧版本备份失败：{error}"));
            }
        }
    }
    if preserve_backup || has_nested_backups {
        let marker = format!("created={}\npreserve=1\n", unique_timestamp());
        if let Err(error) = fs::write(temp_backup.join(BACKUP_MARKER_NAME), marker) {
            append_log(&format!(
                "failed to update backup marker in {}: {error}",
                temp_backup.display()
            ));
        }
    }
    remove_update_marker(target);

    let final_backup = target.join(&backup_name);
    match rename_with_retry(&temp_backup, &final_backup, 8) {
        Ok(()) => Ok(final_backup),
        Err(error) => {
            // 新版本已就位；保留同级临时备份作为回退，不因归档位置失败而破坏本次更新。
            append_log(&format!(
                "failed to move backup into install directory: {error}；旧版本备份保留在 {}",
                temp_backup.display()
            ));
            Ok(temp_backup)
        }
    }
}

/// Prepare and switch in one step, keeping the previous target as a backup directory.
/// Returns the backup path. On failure the original target is left in place.
pub fn swap_directory(source: &Path, target: &Path) -> Result<PathBuf, String> {
    let staging = prepare_replacement(source, target)?;
    switch_directories(&staging, target)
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

/// 观察新版本进程：窗口内以成功状态退出或一直存活视为正常，否则返回失败原因。
fn watch_new_process(child: &mut std::process::Child) -> Option<String> {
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
fn restart_old_version(target: &Path, restart_args: &[String]) -> Result<(), String> {
    let old_exe = target.join(APP_EXE_NAME);
    spawn_detached(&old_exe, restart_args, Some(target)).map(|_| ())
}

fn relocate_backups_into(
    target: &Path,
    entries: &[(PathBuf, String)],
    skip: Option<&str>,
    notes: &mut Vec<String>,
) {
    for (path, name) in entries {
        if skip == Some(name.as_str()) || !path.exists() {
            continue;
        }
        let dest = target.join(name);
        if dest.exists() {
            notes.push(format!("旧版本备份目标已存在，保留在 {}", path.display()));
            continue;
        }
        if let Err(error) = rename_with_retry(path, &dest, 8) {
            notes.push(format!(
                "无法把旧版本备份移回安装目录（保留在 {}）：{error}",
                path.display()
            ));
        }
    }
}

/// 新版本无法启动时把旧版本改回原位；每一步都检查结果，失败时保留所有目录。
fn rollback_to_backup(
    backup: &Path,
    target: &Path,
    reason: &str,
    restart_args: &[String],
) -> String {
    let mut notes = vec![reason.to_string()];
    let failed = match sibling_with_suffix(target, "failed") {
        Ok(path) => path,
        Err(error) => {
            notes.push(format!("{error}；旧版本保留在 {}", backup.display()));
            return notes.join("；");
        }
    };

    // 备份现在位于安装目录内，回滚前先把安装目录内的所有备份移到同级临时位置，
    // 这样既能把旧版本改回原位，也不会在清理失败的新版本时连带删除历史备份。
    let mut moved_backups: Vec<(PathBuf, String)> = Vec::new();
    let mut evacuation_failed = false;
    if let Ok(prefix) = backup_prefix(target)
        && let Ok(entries) = fs::read_dir(target)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if !is_owned_backup(&path, &prefix) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let dest = target.with_file_name(&name);
            if dest.exists() {
                evacuation_failed = true;
                notes.push(format!(
                    "无法移出旧版本备份（目标已存在）：{}",
                    path.display()
                ));
                continue;
            }
            match rename_with_retry(&path, &dest, 8) {
                Ok(()) => moved_backups.push((dest, name)),
                Err(error) => {
                    evacuation_failed = true;
                    notes.push(format!("无法移出旧版本备份：{error}"));
                }
            }
        }
    }

    let restore_backup = if backup.starts_with(target) && backup != target {
        let name = backup
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        let restored = name.as_deref().and_then(|name| {
            moved_backups
                .iter()
                .find(|(_, moved_name)| moved_name == name)
                .map(|(path, _)| path.clone())
        });
        match restored {
            Some(path) => path,
            None => {
                notes.push(format!("回滚失败：无法移出旧版本备份 {}", backup.display()));
                relocate_backups_into(target, &moved_backups, None, &mut notes);
                return notes.join("；");
            }
        }
    } else {
        backup.to_path_buf()
    };
    let restore_name = restore_backup
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());

    match rename_with_retry(target, &failed, 8) {
        Ok(()) => {
            if let Err(error) = write_update_marker(&failed, "failed") {
                notes.push(format!(
                    "无法标记失败的新版本目录 {}：{error}",
                    failed.display()
                ));
            }
            match rename_with_retry(&restore_backup, target, 8) {
                Ok(()) => {
                    notes.push("已恢复旧版本".to_string());
                    relocate_backups_into(
                        target,
                        &moved_backups,
                        restore_name.as_deref(),
                        &mut notes,
                    );
                    if let Err(error) = restart_old_version(target, restart_args) {
                        notes.push(error);
                    }
                    // 失败的新版本目录只是副本；只有确认没有遗留历史备份时才删除。
                    if evacuation_failed {
                        notes.push(format!(
                            "失败的新版本目录保留在 {}（其中可能包含未能移出的旧版本备份）",
                            failed.display()
                        ));
                    } else if let Err(error) = fs::remove_dir_all(&failed) {
                        notes.push(format!("无法清理 {}：{error}", failed.display()));
                    }
                }
                Err(error) => {
                    notes.push(format!("回滚失败：{error}"));
                    if rename_with_retry(&failed, target, 8).is_ok() {
                        relocate_backups_into(target, &moved_backups, None, &mut notes);
                        notes.push(format!("旧版本保留在 {}", restore_backup.display()));
                    } else {
                        notes.push(format!(
                            "安装目录现在缺失；旧版本保留在 {}，新版本保留在 {}",
                            restore_backup.display(),
                            failed.display()
                        ));
                    }
                }
            }
        }
        Err(error) => {
            notes.push(format!("无法移开失败的新版本目录：{error}"));
            relocate_backups_into(target, &moved_backups, None, &mut notes);
            notes.push(format!("旧版本保留在 {}", restore_backup.display()));
        }
    }

    notes.join("；")
}

/// 清理暂存目录与下载包（只处理受控更新目录内的 `stage` 目录）。
fn cleanup_stage(control_dir: &Path, source: &Path) {
    let Ok(root) = fs::canonicalize(control_dir) else {
        return;
    };
    let Some(stage_dir) = source.parent() else {
        return;
    };
    if stage_dir.file_name().and_then(|name| name.to_str()) != Some("stage")
        || !stage_dir.starts_with(&root)
    {
        return;
    }
    let _ = fs::remove_dir_all(stage_dir);

    if let Some(work_dir) = stage_dir.parent()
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
}

/// 安装目录缺失而存在同级 `.old-*` 时（上次助手在两次改名之间中断），把旧版本改回原位。
pub fn recover_interrupted_install(install_dir: &Path) -> bool {
    if install_dir.is_dir() {
        return false;
    }
    let Some(parent) = install_dir.parent() else {
        return false;
    };
    let Some(name) = install_dir.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let prefix = format!("{name}.old-");

    let entries = match fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(error) => {
            append_log(&format!(
                "failed to scan install parent {}: {error}",
                parent.display()
            ));
            return false;
        }
    };
    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && !is_reparse_point(path)
                && has_owned_marker(path, BACKUP_MARKER_NAME)
                && path.join(APP_EXE_NAME).is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&prefix))
        })
        .collect();
    candidates.sort();

    let Some(newest) = candidates.pop() else {
        return false;
    };
    match rename_with_retry(&newest, install_dir, 8) {
        Ok(()) => {
            append_log(&format!(
                "recovered interrupted install: {} -> {}",
                newest.display(),
                install_dir.display()
            ));
            true
        }
        Err(error) => {
            append_log(&format!("recover interrupted install failed: {error}"));
            false
        }
    }
}

fn remove_stale_dir(path: &Path) {
    if let Err(error) = fs::remove_dir_all(path) {
        append_log(&format!(
            "failed to remove stale update directory {}: {error}",
            path.display()
        ));
    }
}

/// 备份是否标记为 `preserve=1`（含链接/同名冲突等未能合并进新版本的内容）。
fn backup_preserved(backup: &Path) -> bool {
    fs::read_to_string(backup.join(BACKUP_MARKER_NAME))
        .is_ok_and(|marker| marker.lines().any(|line| line.trim() == "preserve=1"))
}

/// 重启成功后删除旧版本备份；`preserve=1` 的备份保留不删。
fn discard_backup_after_restart(backup: &Path) -> Result<bool, String> {
    if backup_preserved(backup) {
        return Ok(false);
    }
    fs::remove_dir_all(backup)
        .map_err(|error| format!("无法清理 {}：{error}", backup.display()))?;
    Ok(true)
}

/// Best-effort cleanup of leftover update directories on startup.
///
/// - 安装目录缺失时先尝试从带标记的 `.old-*` 恢复；恢复不了就什么都不删；
/// - 只删除带更新标记的 `.new-*` / `.failed-*`（都只是副本）；
/// - 安装目录内（以及兼容旧布局时安装目录同级）的 `.old-*` 只在带备份标记、未标记
///   `preserve=1`、且当前安装目录完好时才删除（重启成功后无需保留备份，过期与否都会清理）；
/// - 更新助手仍在运行时不动受控更新目录。
pub fn cleanup_stale_artifacts(install_dir: &Path) {
    let root = updates_root();
    // 助手正在运行时不触碰任何目录、请求或锁文件，避免与更新过程互相干扰。
    if helper_in_progress(&root) {
        return;
    }
    let recovered = recover_interrupted_install(install_dir);

    let (Some(parent), Some(name)) = (
        install_dir.parent(),
        install_dir.file_name().and_then(|name| name.to_str()),
    ) else {
        return;
    };
    if !recovered && !install_dir.is_dir() {
        // 没有可恢复的安装目录：不做任何删除，避免毁掉唯一的副本。
        return;
    }

    let old_prefix = format!("{name}.old-");
    let new_prefix = format!("{name}.new-");
    let failed_prefix = format!("{name}.failed-");
    // 只有安装目录完整且其中文件仍与清单哈希一致时才认为健康，避免 exe 存在但已损坏时删掉备份。
    let install_healthy = crate::package::verify_staged_directory(install_dir).is_ok();

    // 旧版本备份现在保存在安装目录内。重启成功后不再需要保留备份；启动清理在安装目录
    // 完整时补删助手未及清理的备份。
    if install_healthy && let Ok(entries) = fs::read_dir(install_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if is_owned_backup(&path, &old_prefix) && !backup_preserved(&path) {
                remove_stale_dir(&path);
            }
        }
    }

    if let Ok(entries) = fs::read_dir(parent) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || is_reparse_point(&path) {
                continue;
            }
            let file_name = entry.file_name();
            let file_name = file_name.to_string_lossy();
            if file_name.starts_with(&new_prefix) && has_owned_marker(&path, UPDATE_MARKER_NAME) {
                // 上次助手在切换前中断留下的副本；原件仍在安装目录（或已恢复的旧版本）中。
                remove_stale_dir(&path);
            } else if file_name.starts_with(&failed_prefix)
                && has_owned_marker(&path, UPDATE_MARKER_NAME)
            {
                // 启动失败的新版本副本；旧版本已改回原位，原件都在旧版本里。
                remove_stale_dir(&path);
            } else if file_name.starts_with(&old_prefix)
                && is_owned_backup(&path, &old_prefix)
                && install_healthy
                && !backup_preserved(&path)
            {
                // 兼容旧布局（备份位于安装目录同级）或归档移入安装目录失败时的残留。
                remove_stale_dir(&path);
            }
        }
    }

    let _ = fs::remove_file(root.join(APPLY_LOCK_NAME));
    let _ = fs::remove_file(root.join(APPLY_REQUEST_NAME));
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && !is_reparse_point(&path) {
                // Updates are only staged while the app is running; at startup
                // every leftover version directory is stale (including the
                // helper's temporary copy from a completed update).
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::build_files_manifest;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    fn write_staged_payload(source: &Path) {
        fs::create_dir_all(source).unwrap();
        fs::write(source.join("frameshelf.exe"), b"new").unwrap();
        let manifest = build_files_manifest(source).unwrap();
        fs::write(source.join("files.sha256"), manifest).unwrap();
    }

    fn signed_request(source: &Path, target: &Path, version: &str) -> (ApplyRequest, String) {
        use ed25519_dalek::{Signer, SigningKey};

        let manifest_text = build_files_manifest(source).unwrap();
        let files: Vec<serde_json::Value> = manifest_text
            .lines()
            .filter_map(|line| line.split_once("  "))
            .map(|(hash, path)| {
                serde_json::json!({
                    "path": path,
                    "size": 0,
                    "sha256": hash,
                })
            })
            .collect();
        let manifest = serde_json::json!({
            "schema": 1,
            "version": version,
            "assets": [{
                "target": WINDOWS_TARGET,
                "size": 1,
                "sha256": "0".repeat(64),
                "files": files,
            }],
        });
        let manifest = serde_json::to_string(&manifest).unwrap();
        let signing = SigningKey::from_bytes(&[9u8; 32]);
        let public_key = crate::verify::hex_encode(signing.verifying_key().as_bytes());
        let signature = crate::verify::hex_encode(&signing.sign(manifest.as_bytes()).to_bytes());
        let request = ApplyRequest {
            token: "t".to_string(),
            target: target.to_string_lossy().into_owned(),
            source: source.to_string_lossy().into_owned(),
            version: version.to_string(),
            manifest,
            signature,
        };
        (request, public_key)
    }

    #[test]
    fn parses_apply_arguments() {
        let parsed = parse_apply_args(&strings(&[
            "--apply-update",
            "--wait-pid",
            "1234",
            "--token",
            "abc",
            "--restart-arg",
            "--library",
            "--restart-arg",
            r"C:\Lib",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(parsed.wait_pid, 1234);
        assert_eq!(
            parsed.mode,
            ApplyMode::Signed {
                token: "abc".to_string()
            }
        );
        assert_eq!(parsed.restart_args, vec!["--library", r"C:\Lib"]);
        assert!(parse_apply_args(&["--version".to_string()]).is_none());
    }

    #[test]
    fn parses_legacy_apply_arguments() {
        let parsed = parse_apply_args(&strings(&[
            "--apply-update",
            "--wait-pid",
            "1234",
            "--source",
            r"C:\updates\1.0.1\stage\FrameShelf",
            "--target",
            r"C:\Apps\FrameShelf",
            "--restart",
            r"C:\Apps\FrameShelf\frameshelf.exe",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(
            parsed.mode,
            ApplyMode::Legacy {
                source: PathBuf::from(r"C:\updates\1.0.1\stage\FrameShelf"),
                target: PathBuf::from(r"C:\Apps\FrameShelf"),
                restart: PathBuf::from(r"C:\Apps\FrameShelf\frameshelf.exe"),
            }
        );
    }

    #[test]
    fn malformed_apply_arguments_are_rejected() {
        for args in [
            vec!["--apply-update"],
            vec![
                "--apply-update",
                "--wait-pid",
                "not-a-pid",
                "--token",
                "abc",
            ],
            vec!["--apply-update", "--token"],
            vec!["--apply-update", "--token", "abc", "--restart-arg"],
            vec!["--apply-update", "--token", "abc", "--target", r"C:\Apps"],
        ] {
            assert!(
                parse_apply_args(&strings(&args)).unwrap().is_err(),
                "{args:?}"
            );
        }
    }

    #[test]
    fn swaps_directories_preserving_extras_and_keeps_backup() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("FrameShelf");
        let source = dir.path().join("stage").join("FrameShelf");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("frameshelf.exe"), b"old").unwrap();
        fs::write(target.join("old-only.txt"), b"old").unwrap();
        fs::write(target.join("unins000.exe"), b"uninstaller").unwrap();
        fs::create_dir_all(target.join("sources")).unwrap();
        fs::write(target.join("sources").join("README.md"), b"src").unwrap();
        fs::create_dir_all(target.join("licenses")).unwrap();
        fs::write(target.join("licenses").join("OLD.txt"), b"old-license").unwrap();
        write_staged_payload(&source);
        fs::create_dir_all(source.join("licenses")).unwrap();
        fs::write(source.join("licenses").join("NEW.txt"), b"new-license").unwrap();
        let manifest = build_files_manifest(&source).unwrap();
        fs::write(source.join("files.sha256"), manifest).unwrap();

        let backup = swap_directory(&source, &target).unwrap();

        // 载荷覆盖同名文件。
        assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"new");
        // 载荷之外的内容全部保留。
        assert_eq!(fs::read(target.join("old-only.txt")).unwrap(), b"old");
        assert_eq!(
            fs::read(target.join("unins000.exe")).unwrap(),
            b"uninstaller"
        );
        assert_eq!(
            fs::read(target.join("sources").join("README.md")).unwrap(),
            b"src"
        );
        // 同名目录逐项合并。
        assert_eq!(
            fs::read(target.join("licenses").join("OLD.txt")).unwrap(),
            b"old-license"
        );
        assert_eq!(
            fs::read(target.join("licenses").join("NEW.txt")).unwrap(),
            b"new-license"
        );
        // 旧版本目录原样保留在安装目录内。
        assert_eq!(fs::read(backup.join("frameshelf.exe")).unwrap(), b"old");
        assert!(backup.is_dir());
        assert_eq!(backup.parent(), Some(target.as_path()));
        let siblings: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !siblings.iter().any(|name| name.contains(".old-")),
            "{siblings:?}"
        );
        assert!(!dir.path().join("FrameShelf.new-0").exists());
        fs::remove_dir_all(&backup).unwrap();
    }

    #[test]
    fn consecutive_updates_keep_previous_backups_flat_inside_install() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("FrameShelf");
        let source1 = dir.path().join("stage1").join("FrameShelf");
        let source2 = dir.path().join("stage2").join("FrameShelf");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("frameshelf.exe"), b"old").unwrap();
        write_staged_payload(&source1);
        fs::write(source1.join("frameshelf.exe"), b"second").unwrap();
        let manifest = build_files_manifest(&source1).unwrap();
        fs::write(source1.join("files.sha256"), manifest).unwrap();
        fs::create_dir_all(&source2).unwrap();
        fs::write(source2.join("frameshelf.exe"), b"third").unwrap();
        let manifest = build_files_manifest(&source2).unwrap();
        fs::write(source2.join("files.sha256"), manifest).unwrap();

        let first_backup = swap_directory(&source1, &target).unwrap();
        assert_eq!(first_backup.parent(), Some(target.as_path()));
        assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"second");

        let second_backup = swap_directory(&source2, &target).unwrap();
        assert_eq!(second_backup.parent(), Some(target.as_path()));
        assert_ne!(first_backup, second_backup);
        assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"third");
        assert_eq!(
            fs::read(second_backup.join("frameshelf.exe")).unwrap(),
            b"second"
        );
        // 上一次备份仍是安装目录内的顶层目录，不能被嵌套或复制进新备份。
        assert_eq!(
            fs::read(first_backup.join("frameshelf.exe")).unwrap(),
            b"old"
        );
        assert!(
            !second_backup
                .join(first_backup.file_name().unwrap())
                .exists()
        );
    }

    #[test]
    fn rollback_restores_backup_and_keeps_other_backups() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("FrameShelf");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("frameshelf.exe"), b"broken").unwrap();
        let older = target.join("FrameShelf.old-older");
        fs::create_dir_all(&older).unwrap();
        fs::write(older.join("frameshelf.exe"), b"older").unwrap();
        fs::write(older.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();
        let backup = target.join("FrameShelf.old-current");
        fs::create_dir_all(&backup).unwrap();
        fs::write(backup.join("frameshelf.exe"), b"old").unwrap();
        fs::write(backup.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();

        let message = rollback_to_backup(&backup, &target, "启动失败", &[]);

        assert!(message.contains("已恢复旧版本"), "{message}");
        assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"old");
        assert_eq!(fs::read(older.join("frameshelf.exe")).unwrap(), b"older");
        assert!(!backup.exists());
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !leftovers
                .iter()
                .any(|name| name.contains(".failed-") || name.contains(".old-")),
            "{leftovers:?}"
        );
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

    #[test]
    fn prepare_rejects_tampered_staged_payload() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("FrameShelf");
        let source = dir.path().join("stage").join("FrameShelf");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("frameshelf.exe"), b"old").unwrap();
        write_staged_payload(&source);
        fs::write(source.join("frameshelf.exe"), b"tampered").unwrap();

        let error = prepare_replacement(&source, &target).unwrap_err();
        assert!(error.contains("校验失败"), "{error}");
        assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"old");
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !leftovers.iter().any(|name| name.contains(".new-")),
            "{leftovers:?}"
        );
    }

    #[test]
    fn recovers_interrupted_install_from_backup() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("FrameShelf");
        let backup = dir.path().join("FrameShelf.old-1");
        fs::create_dir_all(&backup).unwrap();
        fs::write(backup.join("frameshelf.exe"), b"old").unwrap();
        fs::write(backup.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();

        assert!(recover_interrupted_install(&target));
        assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"old");
        assert!(!backup.exists());
        // 安装目录存在时不做任何事。
        assert!(!recover_interrupted_install(&target));
    }

    #[test]
    fn recovery_ignores_unowned_sibling_directories() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("FrameShelf");
        let sibling = dir.path().join("FrameShelf.old-user-backup");
        fs::create_dir_all(&sibling).unwrap();
        fs::write(sibling.join("frameshelf.exe"), b"user").unwrap();

        assert!(!recover_interrupted_install(&target));
        assert!(sibling.is_dir());
    }

    #[test]
    fn cleanup_removes_backup_inside_install_after_restart_success() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("FrameShelf");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("frameshelf.exe"), b"new").unwrap();
        let manifest = build_files_manifest(&target).unwrap();
        fs::write(target.join("files.sha256"), manifest).unwrap();

        let backup = target.join("FrameShelf.old-1");
        fs::create_dir_all(&backup).unwrap();
        fs::write(backup.join("frameshelf.exe"), b"old").unwrap();
        fs::write(backup.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();

        cleanup_stale_artifacts(&target);
        assert!(!backup.exists(), "重启成功后不再保留备份");
    }

    #[test]
    fn cleanup_keeps_preserved_backup() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("FrameShelf");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("frameshelf.exe"), b"new").unwrap();
        let manifest = build_files_manifest(&target).unwrap();
        fs::write(target.join("files.sha256"), manifest).unwrap();

        let preserved = target.join("FrameShelf.old-preserve");
        fs::create_dir_all(&preserved).unwrap();
        fs::write(preserved.join("frameshelf.exe"), b"old").unwrap();
        fs::write(
            preserved.join(BACKUP_MARKER_NAME),
            "created=1\npreserve=1\n",
        )
        .unwrap();

        cleanup_stale_artifacts(&target);
        assert!(preserved.is_dir(), "preserve=1 的备份永不自动清理");
    }

    #[test]
    fn cleanup_keeps_backup_when_install_unhealthy() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("FrameShelf");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("frameshelf.exe"), b"new").unwrap();

        let backup = target.join("FrameShelf.old-1");
        fs::create_dir_all(&backup).unwrap();
        fs::write(backup.join("frameshelf.exe"), b"old").unwrap();
        fs::write(backup.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();

        cleanup_stale_artifacts(&target);
        assert!(backup.is_dir(), "安装目录不完整或不健康时保留备份");
    }

    #[test]
    fn discard_backup_after_restart_respects_preserve_marker() {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join("FrameShelf.old-1");
        fs::create_dir_all(&backup).unwrap();
        fs::write(backup.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();
        assert!(discard_backup_after_restart(&backup).unwrap());
        assert!(!backup.exists());

        let preserved = dir.path().join("FrameShelf.old-2");
        fs::create_dir_all(&preserved).unwrap();
        fs::write(
            preserved.join(BACKUP_MARKER_NAME),
            "created=1\npreserve=1\n",
        )
        .unwrap();
        assert!(!discard_backup_after_restart(&preserved).unwrap());
        assert!(preserved.is_dir());
    }

    #[test]
    fn cleanup_removes_backup_and_failed_and_new_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("FrameShelf");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("frameshelf.exe"), b"new").unwrap();
        let manifest = build_files_manifest(&target).unwrap();
        fs::write(target.join("files.sha256"), manifest).unwrap();

        let backup = target.join("FrameShelf.old-1");
        fs::create_dir_all(&backup).unwrap();
        fs::write(backup.join("frameshelf.exe"), b"old").unwrap();
        fs::write(backup.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();

        let failed = dir.path().join("FrameShelf.failed-1");
        fs::create_dir_all(&failed).unwrap();
        write_update_marker(&failed, "failed").unwrap();
        let staging = dir.path().join("FrameShelf.new-1");
        fs::create_dir_all(&staging).unwrap();
        write_update_marker(&staging, "staging").unwrap();

        let unowned_new = dir.path().join("FrameShelf.new-user");
        fs::create_dir_all(&unowned_new).unwrap();
        fs::write(unowned_new.join("keep.txt"), b"keep").unwrap();
        let unowned_failed = dir.path().join("FrameShelf.failed-user");
        fs::create_dir_all(&unowned_failed).unwrap();
        fs::write(unowned_failed.join("keep.txt"), b"keep").unwrap();

        cleanup_stale_artifacts(&target);

        assert!(!backup.exists());
        assert!(!failed.exists());
        assert!(!staging.exists());
        assert!(unowned_new.join("keep.txt").is_file());
        assert!(unowned_failed.join("keep.txt").is_file());
    }

    #[test]
    fn helper_rejects_request_outside_control_directory() {
        let dir = tempfile::tempdir().unwrap();
        let control = dir.path().join("updates");
        let source = dir.path().join("elsewhere").join("FrameShelf");
        write_staged_payload(&source);
        fs::create_dir_all(&control).unwrap();
        let request = ApplyRequest {
            token: "t".to_string(),
            target: dir.path().join("install").to_string_lossy().into_owned(),
            source: source.to_string_lossy().into_owned(),
            version: "9.9.9".to_string(),
            manifest: String::new(),
            signature: String::new(),
        };
        let expected = dir.path().join("install");
        let error = validate_request_with_key(&control, &request, &expected, "00").unwrap_err();
        assert!(error.contains("受控更新目录"), "{error}");
    }

    #[test]
    fn helper_rejects_target_outside_running_install_directory() {
        let dir = tempfile::tempdir().unwrap();
        let control = dir.path().join("updates");
        let install = dir.path().join("FrameShelf");
        let other = dir.path().join("Other");
        let source = dir.path().join("updates").join("stage").join("FrameShelf");
        fs::create_dir_all(&install).unwrap();
        fs::create_dir_all(&other).unwrap();
        write_staged_payload(&source);
        let request = signed_request(&source, &other, "9.9.9").0;
        let error = validate_request_with_key(&control, &request, &install, "00").unwrap_err();
        assert!(error.contains("拒绝更新"), "{error}");

        let (request, public_key) = signed_request(&source, &install, "9.9.9");
        let validated =
            validate_request_with_key(&control, &request, &install, &public_key).unwrap();
        assert_eq!(validated.target, fs::canonicalize(&install).unwrap());

        // 篡改暂存文件后签名清单校验必须失败。
        fs::write(source.join("frameshelf.exe"), b"evil").unwrap();
        let error =
            validate_request_with_key(&control, &request, &install, &public_key).unwrap_err();
        assert!(error.contains("校验失败"), "{error}");
    }

    #[test]
    fn helper_rejects_wrong_token() {
        let dir = tempfile::tempdir().unwrap();
        let control = dir.path().join("updates");
        write_apply_request(
            &control,
            "right",
            &dir.path().join("install"),
            &dir.path().join("updates").join("stage").join("FrameShelf"),
            "9.9.9",
            "{}",
            "sig",
        )
        .unwrap();
        let error = read_apply_request(&control, "wrong").unwrap_err();
        assert!(error.contains("令牌"), "{error}");
        assert!(read_apply_request(&control, "right").is_ok());
    }
}
