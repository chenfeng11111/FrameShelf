use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::process::process_is_alive;

/// 记录更新请求（目标目录、暂存目录、令牌）的文件名。
pub(super) const APPLY_REQUEST_NAME: &str = "apply-request.json";

/// 记录正在运行的更新助手进程号的文件名。
pub(super) const APPLY_LOCK_NAME: &str = "apply.lock";

/// 助手完成请求校验后写入的握手文件；主程序确认后才允许自身退出，避免校验时
/// 发起更新的进程已经结束而无法安装目录。
const APPLY_READY_NAME: &str = "apply-ready";

/// 主程序写给更新助手的请求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ApplyRequest {
    pub(super) token: String,
    pub(super) target: String,
    pub(super) source: String,
    pub(super) version: String,
    /// 已签名更新清单原文；助手用内置公钥重新验签并核对暂存文件哈希。
    pub(super) manifest: String,
    /// 清单的十六进制 Ed25519 签名。
    pub(super) signature: String,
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

pub(super) fn append_log_to(directory: &Path, message: &str) {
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

pub(super) fn read_apply_request(control_dir: &Path, token: &str) -> Result<ApplyRequest, String> {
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

pub(super) fn remove_apply_request(control_dir: &Path) {
    let _ = fs::remove_file(control_dir.join(APPLY_REQUEST_NAME));
}

pub(crate) fn apply_ready_path(control_dir: &Path) -> PathBuf {
    control_dir.join(APPLY_READY_NAME)
}

pub(super) fn mark_apply_ready(control_dir: &Path, token: &str) -> Result<(), String> {
    crate::verify::write_atomic(&apply_ready_path(control_dir), token.as_bytes())
}

/// 标记更新助手正在运行的锁；助手退出（含 panic 展开）时删除。
pub(super) struct ApplyLock {
    path: PathBuf,
}

impl ApplyLock {
    pub(super) fn acquire(control_dir: &Path) -> Result<Self, String> {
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
pub(super) fn helper_in_progress(control_dir: &Path) -> bool {
    fs::read_to_string(control_dir.join(APPLY_LOCK_NAME))
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
        .is_some_and(process_is_alive)
}
