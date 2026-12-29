use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::control::ApplyRequest;
use super::fs_ops::unique_timestamp;
use crate::manifest::{UpdateManifest, WINDOWS_TARGET};
use crate::package::{FILES_MANIFEST_NAME, verify_staged_against_files};

/// 经路径校验与签名校验后的更新请求。
#[derive(Debug)]
pub(super) struct ValidatedRequest {
    pub(super) source: PathBuf,
    pub(super) target: PathBuf,
    pub(super) expected_files: BTreeMap<String, String>,
    /// 旧清单（无文件列表）需要由助手重新解压到临时目录时产生的清理路径。
    pub(super) cleanup_dir: Option<PathBuf>,
}

/// 校验请求中的路径：暂存目录必须位于受控更新目录内，安装目录必须与发起更新的
/// 进程（`frameshelf.exe`）所在目录一致，避免本机任意进程借助手替换任意可写目录。
pub(super) fn validate_request(
    control_dir: &Path,
    request: &ApplyRequest,
    expected_install_dir: &Path,
    installed_version: &frameshelf_version::Version,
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
pub(super) fn validate_request_with_key(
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
    installed_version: Option<&frameshelf_version::Version>,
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
