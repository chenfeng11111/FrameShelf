//! FrameShelf 客户端更新系统：清单检查、下载校验、解压暂存与更新助手。
//!
//! 版本号采用三段式（`major.minor.patch`，如 `1.0.0`），与 Cargo 版本和
//! `v<version>` tag 保持一致。

pub mod apply;
pub mod http;
pub mod incremental;
pub mod manifest;
pub mod package;
pub mod verify;
pub mod version;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use frameshelf_core::version::Version;
pub use frameshelf_core::version::{current_version, current_version_text};

use crate::manifest::{UpdateAsset, UpdateFile, UpdateManifest, WINDOWS_TARGET};
use crate::package::{APP_EXE_NAME, FILES_MANIFEST_NAME};

pub const GITHUB_REPO: &str = "chenfeng11111/FrameShelf";
pub const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/chenfeng11111/FrameShelf/releases/latest/download/latest.json";
/// Ed25519 public key (hex) used to verify `latest.json.sig`.
pub const UPDATE_PUBLIC_KEY_HEX: &str =
    "454591700e68c76152f53bed13fddc4b5e7bdb5afdf44a7da1c54efd4ba1fa3f";

/// Cancellation message returned by update operations; compare with [`is_cancelled_error`].
pub const CANCELLED_ERROR: &str = "已取消";

/// Create the cancellation error message.
pub fn cancelled_error() -> String {
    CANCELLED_ERROR.to_string()
}

/// Whether `error` represents user cancellation rather than a real failure.
///
/// Keeping this check in one place prevents wrapped/fallback error strings from
/// being mistaken for a cancellation (which previously triggered a full re-download).
pub fn is_cancelled_error(error: &str) -> bool {
    error == CANCELLED_ERROR
}

pub const MANIFEST_MAX_BYTES: usize = 1024 * 1024;
pub const SIGNATURE_MAX_BYTES: usize = 8 * 1024;
/// 更新包大小上限（2 GiB）。清单声明的大小超过它时视为无效清单。
pub const MAX_PACKAGE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct UpdateConfig {
    /// `latest.json` 的 URL 或本地路径。
    pub manifest_source: String,
    /// GitHub 下载镜像前缀（例如 `https://gh-proxy.com/`），可空。
    pub mirror_prefix: Option<String>,
    /// 用于验证清单签名的 Ed25519 公钥（十六进制）。
    pub public_key_hex: String,
    /// 更新包目标平台标识。
    pub target: String,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            manifest_source: DEFAULT_MANIFEST_URL.to_string(),
            mirror_prefix: env_mirror_prefix(),
            public_key_hex: UPDATE_PUBLIC_KEY_HEX.to_string(),
            target: WINDOWS_TARGET.to_string(),
        }
    }
}

impl UpdateConfig {
    /// Build config honoring `FRAMESHELF_UPDATE_MANIFEST` / `FRAMESHELF_GITHUB_MIRROR`.
    pub fn from_environment(manifest_override: Option<String>) -> Self {
        let mut config = Self::default();
        if let Some(source) = manifest_override.filter(|value| !value.trim().is_empty()) {
            config.manifest_source = source;
        } else if let Some(source) = std::env::var("FRAMESHELF_UPDATE_MANIFEST")
            .ok()
            .filter(|value| !value.trim().is_empty())
        {
            config.manifest_source = source;
        }
        config
    }
}

pub fn env_mirror_prefix() -> Option<String> {
    std::env::var("FRAMESHELF_GITHUB_MIRROR")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: Version,
    pub notes: String,
    pub pub_date: String,
    pub urls: Vec<String>,
    pub size: u64,
    pub sha256: String,
    /// Optional complete target file list for incremental updates.
    pub files: Vec<UpdateFile>,
    /// Raw signed manifest JSON (kept so the update helper can re-verify it).
    pub manifest_text: String,
    /// Hex Ed25519 signature over `manifest_text`.
    pub manifest_signature: String,
}

/// High-level stage reported while downloading and preparing an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdatePhase {
    /// Checking local files / locating changed entries in the package.
    #[default]
    Preparing,
    /// Transferring update data.
    Downloading,
    /// Verifying checksums of the downloaded package.
    Verifying,
    /// Extracting or assembling the staged installation directory.
    Staging,
}

/// Detailed progress event emitted by the updater.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UpdateProgress {
    pub phase: UpdatePhase,
    pub downloaded: u64,
    pub total: u64,
    /// True when only changed files are being fetched from the update package.
    pub incremental: bool,
    /// Files checked/processed for the current phase.
    pub files_done: usize,
    /// Total files relevant to the current phase.
    pub files_total: usize,
    pub current_file: Option<String>,
    /// Unchanged local files reused by an incremental update.
    pub reused_files: usize,
    /// Files that must be downloaded by an incremental update.
    pub changed_files: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    UpToDate { latest: Version },
    Available(UpdateInfo),
}

#[derive(Debug, Clone)]
pub struct StagedUpdate {
    pub version: Version,
    pub work_dir: PathBuf,
    pub root_dir: PathBuf,
    pub zip_path: PathBuf,
    /// Signed manifest text carried to the update helper for re-verification.
    pub manifest_text: String,
    /// Hex Ed25519 signature over `manifest_text`.
    pub manifest_signature: String,
}

/// Rewrite GitHub release URLs through an optional mirror prefix, matching
/// `scripts/package-sources.ps1`'s mirror behavior.
pub fn apply_mirror(url: &str, mirror_prefix: Option<&str>) -> String {
    let Some(prefix) = mirror_prefix
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return url.to_string();
    };
    if url.starts_with("https://github.com/")
        || url.starts_with("http://github.com/")
        || url.starts_with("https://codeload.github.com/")
    {
        format!("{}/{}", prefix.trim_end_matches('/'), url)
    } else {
        url.to_string()
    }
}

fn signature_source(manifest_source: &str) -> String {
    format!("{manifest_source}.sig")
}

/// Fetch and verify the manifest, then compare with `current`.
pub fn check_for_update(config: &UpdateConfig, current: Version) -> Result<CheckOutcome, String> {
    let manifest_source = config.manifest_source.trim();
    if manifest_source.is_empty() {
        return Err("未配置更新清单地址".to_string());
    }
    let manifest_bytes = http::fetch_bytes(manifest_source, MANIFEST_MAX_BYTES)?;
    let signature_text = fetch_signature(&signature_source(manifest_source))?;
    verify::verify_ed25519_hex(&manifest_bytes, &signature_text, &config.public_key_hex)
        .map_err(|error| format!("{error}（更新清单可能被篡改或签名密钥不匹配）"))?;
    let manifest = UpdateManifest::parse(&manifest_bytes)?;
    let latest = manifest.version()?;
    let asset = manifest
        .asset_for(&config.target)
        .cloned()
        .ok_or_else(|| format!("更新清单中没有适用于 {} 的安装包", config.target))?;
    let urls = asset_urls(&asset, config.mirror_prefix.as_deref());
    if urls.is_empty() {
        return Err("更新清单中的下载地址为空".to_string());
    }
    if latest > current {
        validate_asset(&asset)?;
        let files = normalize_manifest_files(&asset.files)?;
        let manifest_text = String::from_utf8(manifest_bytes)
            .map_err(|_| "更新清单不是有效的 UTF-8 文本".to_string())?;
        Ok(CheckOutcome::Available(UpdateInfo {
            version: latest,
            notes: manifest.notes,
            pub_date: manifest.pub_date,
            urls,
            size: asset.size,
            sha256: asset.sha256.trim().to_ascii_lowercase(),
            files,
            manifest_text,
            manifest_signature: signature_text.trim().to_string(),
        }))
    } else {
        Ok(CheckOutcome::UpToDate { latest })
    }
}

fn fetch_signature(source: &str) -> Result<String, String> {
    let bytes = http::fetch_bytes(source, SIGNATURE_MAX_BYTES)
        .map_err(|error| format!("无法获取更新清单签名：{error}"))?;
    String::from_utf8(bytes).map_err(|_| "更新清单签名不是有效的文本".to_string())
}

fn validate_asset(asset: &UpdateAsset) -> Result<(), String> {
    let sha = asset.sha256.trim().to_ascii_lowercase();
    if sha.len() != 64 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("更新清单中的 sha256 无效".to_string());
    }
    // 下载大小以清单声明为准做硬上限，声明缺失或明显不合理时直接拒绝，
    // 避免被劫持的镜像无限写入磁盘。
    if asset.size == 0 {
        return Err("更新清单中的包大小无效".to_string());
    }
    if asset.size > MAX_PACKAGE_BYTES {
        return Err(format!(
            "更新清单中的包大小超出上限（{} 字节）",
            MAX_PACKAGE_BYTES
        ));
    }
    Ok(())
}

pub(crate) fn normalize_manifest_files(files: &[UpdateFile]) -> Result<Vec<UpdateFile>, String> {
    let mut normalized = Vec::with_capacity(files.len());
    let mut seen = std::collections::BTreeSet::new();
    for file in files {
        let path = package::normalize_relative_path(&file.path)?;
        if path == FILES_MANIFEST_NAME {
            return Err(format!("更新清单的文件列表不能包含 {FILES_MANIFEST_NAME}"));
        }
        let sha = file.sha256.trim().to_ascii_lowercase();
        if sha.len() != 64 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!("更新清单中文件 {path} 的 sha256 无效"));
        }
        if !seen.insert(path.clone()) {
            return Err(format!("更新清单的文件列表包含重复路径：{path}"));
        }
        normalized.push(UpdateFile {
            path,
            size: file.size,
            sha256: sha,
        });
    }
    if !normalized.is_empty() && !normalized.iter().any(|file| file.path == APP_EXE_NAME) {
        return Err(format!("更新清单的文件列表缺少 {APP_EXE_NAME}"));
    }
    Ok(normalized)
}

fn asset_urls(asset: &UpdateAsset, mirror_prefix: Option<&str>) -> Vec<String> {
    let mut urls = Vec::new();
    for original in asset.candidate_urls() {
        let mirrored = apply_mirror(&original, mirror_prefix);
        if mirrored != original && !urls.contains(&mirrored) {
            urls.push(mirrored);
        }
        if !urls.contains(&original) {
            urls.push(original);
        }
    }
    urls
}

/// Download the update zip (trying mirrors in order), verify size + SHA-256,
/// then extract and verify the staged package.
///
/// Uses the current executable's directory as the install directory for
/// incremental updates.
pub fn download_and_stage(
    info: &UpdateInfo,
    work_root: &Path,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<StagedUpdate, String> {
    let current_exe =
        std::env::current_exe().map_err(|error| format!("无法确定当前程序路径：{error}"))?;
    let install_dir = current_exe
        .parent()
        .ok_or_else(|| "无法确定安装目录".to_string())?
        .to_path_buf();
    download_and_stage_impl(
        info,
        work_root,
        Some(&install_dir),
        &|update: UpdateProgress| progress(update.downloaded, update.total),
        cancel,
    )
}

/// Like [`download_and_stage`], but with detailed progress events while
/// downloading and staging the update.
pub fn download_and_stage_with_progress(
    info: &UpdateInfo,
    work_root: &Path,
    progress: &(dyn Fn(UpdateProgress) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<StagedUpdate, String> {
    let current_exe =
        std::env::current_exe().map_err(|error| format!("无法确定当前程序路径：{error}"))?;
    let install_dir = current_exe
        .parent()
        .ok_or_else(|| "无法确定安装目录".to_string())?
        .to_path_buf();
    download_and_stage_impl(info, work_root, Some(&install_dir), progress, cancel)
}

/// Like [`download_and_stage`], but with an explicit install directory.
/// When the manifest carries a file list, unchanged local files are reused and
/// only changed entries are fetched from the update zip; any failure falls back
/// to the full download path.
pub fn download_and_stage_with_install_dir(
    info: &UpdateInfo,
    work_root: &Path,
    install_dir: Option<&Path>,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<StagedUpdate, String> {
    download_and_stage_impl(
        info,
        work_root,
        install_dir,
        &|update: UpdateProgress| progress(update.downloaded, update.total),
        cancel,
    )
}

/// Detailed-progress variant of [`download_and_stage_with_install_dir`].
pub fn download_and_stage_with_install_dir_and_progress(
    info: &UpdateInfo,
    work_root: &Path,
    install_dir: Option<&Path>,
    progress: &(dyn Fn(UpdateProgress) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<StagedUpdate, String> {
    download_and_stage_impl(info, work_root, install_dir, progress, cancel)
}

fn download_and_stage_impl(
    info: &UpdateInfo,
    work_root: &Path,
    install_dir: Option<&Path>,
    progress: &(dyn Fn(UpdateProgress) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<StagedUpdate, String> {
    let work_dir = work_root.join(info.version.to_string());
    fs::create_dir_all(&work_dir)
        .map_err(|error| format!("无法创建更新目录 {}：{error}", work_dir.display()))?;

    if !info.files.is_empty()
        && let Some(install_dir) = install_dir.filter(|dir| dir.is_dir())
    {
        match incremental::stage_incremental_with_progress(
            info,
            install_dir,
            &work_dir,
            progress,
            cancel,
        ) {
            Ok(root_dir) => {
                return Ok(StagedUpdate {
                    version: info.version,
                    zip_path: work_dir.join("update.zip"),
                    work_dir,
                    root_dir,
                    manifest_text: info.manifest_text.clone(),
                    manifest_signature: info.manifest_signature.clone(),
                });
            }
            Err(error) if crate::is_cancelled_error(&error) => {
                let _ = fs::remove_dir_all(work_dir.join("stage"));
                return Err(error);
            }
            Err(_) => {
                // Fall back to the full update zip below.
            }
        }
    }

    progress(UpdateProgress {
        phase: UpdatePhase::Preparing,
        downloaded: 0,
        total: info.size,
        incremental: false,
        ..UpdateProgress::default()
    });

    let part_path = work_dir.join("update.zip.part");
    let zip_path = work_dir.join("update.zip");

    let mut errors = Vec::new();
    let mut downloaded_ok = false;
    for url in &info.urls {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(crate::cancelled_error());
        }
        let _ = fs::remove_file(&part_path);
        let download_progress = |downloaded: u64, total: u64| {
            progress(UpdateProgress {
                phase: UpdatePhase::Downloading,
                downloaded,
                total,
                incremental: false,
                ..UpdateProgress::default()
            });
        };
        match http::download_to_file(url, &part_path, info.size, &download_progress, cancel) {
            Ok(bytes) => {
                if info.size > 0 && bytes != info.size {
                    errors.push(format!(
                        "{url}：大小不匹配（期望 {}，实际 {bytes}）",
                        info.size
                    ));
                    continue;
                }
                progress(UpdateProgress {
                    phase: UpdatePhase::Verifying,
                    downloaded: bytes,
                    total: info.size.max(bytes),
                    incremental: false,
                    ..UpdateProgress::default()
                });
                let actual = match verify::sha256_file(&part_path) {
                    Ok(hash) => hash,
                    Err(error) => {
                        errors.push(format!("{url}：{error}"));
                        continue;
                    }
                };
                if actual != info.sha256 {
                    errors.push(format!("{url}：SHA-256 校验失败"));
                    continue;
                }
                if let Err(error) = fs::rename(&part_path, &zip_path) {
                    return Err(format!("无法保存更新包：{error}"));
                }
                downloaded_ok = true;
                break;
            }
            Err(error) => {
                if crate::is_cancelled_error(&error) {
                    let _ = fs::remove_file(&part_path);
                    return Err(error);
                }
                errors.push(format!("{url}：{error}"));
            }
        }
    }
    if !downloaded_ok {
        let _ = fs::remove_file(&part_path);
        let detail = if errors.is_empty() {
            "没有可用的下载地址".to_string()
        } else {
            errors.join("；")
        };
        return Err(format!("下载更新包失败：{detail}"));
    }

    progress(UpdateProgress {
        phase: UpdatePhase::Staging,
        downloaded: info.size,
        total: info.size.max(1),
        incremental: false,
        ..UpdateProgress::default()
    });
    let root_dir = package::stage_update_package(&zip_path, &work_dir)?;
    Ok(StagedUpdate {
        version: info.version,
        work_dir,
        root_dir,
        zip_path,
        manifest_text: info.manifest_text.clone(),
        manifest_signature: info.manifest_signature.clone(),
    })
}

/// Filter original app arguments so they can be passed to the restarted app.
pub fn filter_restart_args(args: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg.eq_ignore_ascii_case("--update-auto") {
            index += 1;
            continue;
        }
        if arg.eq_ignore_ascii_case("--update-manifest") {
            index += 2;
            continue;
        }
        if arg.eq_ignore_ascii_case("--apply-update")
            || arg.eq_ignore_ascii_case("--version")
            || arg.to_ascii_lowercase().starts_with("--update-manifest=")
        {
            index += 1;
            continue;
        }
        result.push(arg.clone());
        index += 1;
    }
    result
}

/// Spawn the staged executable in helper mode and let it replace the running
/// installation after this process exits.
///
/// 目标目录与暂存目录不通过命令行传递，而是写入受控更新目录的请求文件；助手用一次性
/// 令牌读取请求，并在退出前核对“目标目录 == 发起更新的进程所在目录”后写入握手文件。
/// 主程序等到握手成功才返回并退出，因此任意本机进程无法再让助手替换或删除任意目录。
pub fn launch_apply_helper(staged: &StagedUpdate, restart_args: &[String]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let current_exe =
        std::env::current_exe().map_err(|error| format!("无法确定当前程序路径：{error}"))?;
    let install_dir = current_exe
        .parent()
        .ok_or_else(|| "无法确定安装目录".to_string())?
        .to_path_buf();
    let staged_exe = staged.root_dir.join(APP_EXE_NAME);
    if !staged_exe.is_file() {
        return Err(format!("暂存的程序不存在：{}", staged_exe.display()));
    }
    if !apply::target_dir_writable(&install_dir) {
        return Err(format!(
            "安装目录不可写：{}。请将 FrameShelf 移到可写目录，或以管理员身份运行。",
            install_dir.display()
        ));
    }
    let apply_dir = staged.work_dir.join("apply");
    fs::create_dir_all(&apply_dir).map_err(|error| format!("无法创建更新助手目录：{error}"))?;
    // 助手进程本身也依赖随包分发的原生 DLL（VC 运行库等），复制暂存目录顶层的全部文件，
    // 而不只是 frameshelf.exe，避免干净系统上助手因缺少 DLL 无法启动。
    let mut copied_exe = false;
    for entry in fs::read_dir(&staged.root_dir)
        .map_err(|error| format!("无法读取暂存目录 {}：{error}", staged.root_dir.display()))?
    {
        let entry = entry.map_err(|error| format!("读取暂存目录失败：{error}"))?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("读取暂存文件类型失败：{error}"))?;
        if !file_type.is_file() {
            continue;
        }
        let destination = apply_dir.join(entry.file_name());
        fs::copy(entry.path(), &destination)
            .map_err(|error| format!("无法复制更新助手文件 {}：{error}", entry.path().display()))?;
        if entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(APP_EXE_NAME)
        {
            copied_exe = true;
        }
    }
    if !copied_exe {
        return Err(format!("暂存的程序不存在：{}", staged_exe.display()));
    }
    let helper_exe = apply_dir.join(APP_EXE_NAME);

    let control_dir = apply::updates_root();
    let token = apply::generate_token()?;
    let ready_path = apply::apply_ready_path(&control_dir);
    let _ = fs::remove_file(&ready_path);
    apply::write_apply_request(
        &control_dir,
        &token,
        &install_dir,
        &staged.root_dir,
        &staged.version.to_string(),
        &staged.manifest_text,
        &staged.manifest_signature,
    )?;

    let mut command = std::process::Command::new(&helper_exe);
    command
        .arg("--apply-update")
        .arg("--wait-pid")
        .arg(std::process::id().to_string())
        .arg("--token")
        .arg(&token);
    for arg in restart_args {
        command.arg("--restart-arg").arg(arg);
    }
    command
        .current_dir(&apply_dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = fs::remove_file(control_dir.join("apply-request.json"));
            return Err(format!("无法启动更新助手：{error}"));
        }
    };

    // 等待助手确认请求（此时本进程仍存活，助手可核对目标目录确实是本进程所在目录）。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if let Ok(text) = fs::read_to_string(&ready_path)
            && text.trim() == token
        {
            break;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let _ = fs::remove_file(control_dir.join("apply-request.json"));
                let _ = fs::remove_file(&ready_path);
                return Err(format!(
                    "更新助手在确认更新请求前退出（{status}），请查看 apply.log"
                ));
            }
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_file(control_dir.join("apply-request.json"));
                let _ = fs::remove_file(&ready_path);
                return Err(format!("无法确认更新助手状态：{error}"));
            }
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(control_dir.join("apply-request.json"));
            let _ = fs::remove_file(&ready_path);
            return Err("等待更新助手确认请求超时".to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let _ = fs::remove_file(&ready_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use std::fs::File;
    use std::io::Write;
    use std::sync::atomic::Ordering;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    const KEY_SEED: [u8; 32] = [9u8; 32];

    fn pubkey_hex() -> String {
        verify::hex_encode(SigningKey::from_bytes(&KEY_SEED).verifying_key().as_bytes())
    }

    fn write_signed_manifest(dir: &Path, version: &str, zip_name: &str) -> (PathBuf, PathBuf) {
        let zip_path = dir.join(zip_name);
        let app_dir = dir.join("source").join("FrameShelf");
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(app_dir.join("frameshelf.exe"), b"new-exe").unwrap();
        let files_manifest = package::build_files_manifest(&app_dir).unwrap();
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = ZipWriter::new(file);
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            writer
                .start_file("FrameShelf/frameshelf.exe", options)
                .unwrap();
            writer.write_all(b"new-exe").unwrap();
            writer
                .start_file("FrameShelf/files.sha256", options)
                .unwrap();
            writer.write_all(files_manifest.as_bytes()).unwrap();
            writer.finish().unwrap();
        }
        let size = fs::metadata(&zip_path).unwrap().len();
        let sha = verify::sha256_file(&zip_path).unwrap();
        let url = zip_path.to_string_lossy().replace('\\', "/");
        let manifest = format!(
            "{{\"schema\":1,\"version\":\"{version}\",\"pubDate\":\"2026-12-20T08:00:00Z\",\"notes\":\"测试更新\",\"assets\":[{{\"target\":\"windows-x86_64\",\"url\":\"{url}\",\"size\":{size},\"sha256\":\"{sha}\"}}]}}"
        );
        let manifest_path = dir.join("latest.json");
        fs::write(&manifest_path, &manifest).unwrap();
        let signing = SigningKey::from_bytes(&KEY_SEED);
        let signature = signing.sign(manifest.as_bytes());
        fs::write(
            dir.join("latest.json.sig"),
            verify::hex_encode(&signature.to_bytes()),
        )
        .unwrap();
        (manifest_path, zip_path)
    }

    #[test]
    fn rewrite_mirror_only_touches_github_urls() {
        let mirror = Some("https://gh-proxy.com/");
        assert_eq!(
            apply_mirror("https://github.com/a/b.zip", mirror),
            "https://gh-proxy.com/https://github.com/a/b.zip"
        );
        assert_eq!(
            apply_mirror("https://example.com/a.zip", mirror),
            "https://example.com/a.zip"
        );
        assert_eq!(
            apply_mirror("https://github.com/a/b.zip", None),
            "https://github.com/a/b.zip"
        );
    }

    #[test]
    fn checks_local_signed_manifest_and_stages_update() {
        let dir = tempfile::tempdir().unwrap();
        let (manifest_path, _) = write_signed_manifest(dir.path(), "1.1.0", "update.zip");
        let config = UpdateConfig {
            manifest_source: manifest_path.to_string_lossy().into_owned(),
            mirror_prefix: None,
            public_key_hex: pubkey_hex(),
            target: WINDOWS_TARGET.to_string(),
        };
        assert_eq!(
            check_for_update(&config, Version::new(1, 1, 0)).unwrap(),
            CheckOutcome::UpToDate {
                latest: Version::new(1, 1, 0)
            }
        );
        let CheckOutcome::Available(info) =
            check_for_update(&config, Version::new(1, 0, 0)).unwrap()
        else {
            panic!("expected available update");
        };
        assert_eq!(info.version, Version::new(1, 1, 0));
        assert_eq!(info.notes, "测试更新");

        let cancel = AtomicBool::new(false);
        let last = std::sync::atomic::AtomicU64::new(0);
        let staged = download_and_stage(
            &info,
            &dir.path().join("updates"),
            &|downloaded, _total| {
                last.store(downloaded, Ordering::Relaxed);
            },
            &cancel,
        )
        .unwrap();
        assert!(last.load(Ordering::Relaxed) > 0);
        assert_eq!(staged.version, Version::new(1, 1, 0));
        assert_eq!(
            fs::read(staged.root_dir.join("frameshelf.exe")).unwrap(),
            b"new-exe"
        );
    }

    fn write_incremental_package(dir: &Path, version: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let zip_path = dir.join(format!("update-{version}.zip"));
        let app_dir = dir.join(format!("source-{version}")).join("FrameShelf");
        fs::create_dir_all(&app_dir).unwrap();
        for (relative, content) in files {
            let path = app_dir.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, content).unwrap();
        }
        let manifest_text = package::build_files_manifest(&app_dir).unwrap();
        let manifest_map = package::parse_files_manifest(&manifest_text).unwrap();
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = ZipWriter::new(file);
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            for (relative, content) in files {
                writer
                    .start_file(format!("FrameShelf\\{relative}"), options)
                    .unwrap();
                writer.write_all(content).unwrap();
            }
            writer
                .start_file("FrameShelf\\files.sha256", options)
                .unwrap();
            writer.write_all(manifest_text.as_bytes()).unwrap();
            writer.finish().unwrap();
        }
        let size = fs::metadata(&zip_path).unwrap().len();
        let sha = verify::sha256_file(&zip_path).unwrap();
        let url = zip_path.to_string_lossy().replace('\\', "/");
        let file_entries: Vec<_> = manifest_map
            .iter()
            .map(|(path, hash)| {
                let file_size = files
                    .iter()
                    .find(|(name, _)| *name == path)
                    .map(|(_, content)| content.len())
                    .unwrap_or(0);
                serde_json::json!({
                    "path": path,
                    "size": file_size,
                    "sha256": hash,
                })
            })
            .collect();
        let manifest = serde_json::json!({
            "schema": 1,
            "version": version,
            "pubDate": "2026-12-20T08:00:00Z",
            "notes": "测试更新",
            "assets": [{
                "target": "windows-x86_64",
                "url": url,
                "size": size,
                "sha256": sha,
                "files": file_entries,
            }]
        });
        let manifest_text = serde_json::to_string(&manifest).unwrap();
        let manifest_path = dir.join("latest.json");
        fs::write(&manifest_path, &manifest_text).unwrap();
        let signing = SigningKey::from_bytes(&KEY_SEED);
        let signature = signing.sign(manifest_text.as_bytes());
        fs::write(
            dir.join("latest.json.sig"),
            verify::hex_encode(&signature.to_bytes()),
        )
        .unwrap();
        manifest_path
    }

    fn test_config(manifest_path: &Path) -> UpdateConfig {
        UpdateConfig {
            manifest_source: manifest_path.to_string_lossy().into_owned(),
            mirror_prefix: None,
            public_key_hex: pubkey_hex(),
            target: WINDOWS_TARGET.to_string(),
        }
    }

    #[test]
    fn incremental_update_reuses_unchanged_files() {
        let dir = tempfile::tempdir().unwrap();
        let manifest_path = write_incremental_package(
            dir.path(),
            "1.2.0",
            &[
                ("frameshelf.exe", b"new-exe"),
                ("lib.dat", b"same-lib"),
                ("extra.txt", b"new-extra"),
            ],
        );
        let CheckOutcome::Available(info) =
            check_for_update(&test_config(&manifest_path), Version::new(1, 1, 0)).unwrap()
        else {
            panic!("expected available update");
        };
        assert_eq!(info.files.len(), 3);

        let install_dir = dir.path().join("install").join("FrameShelf");
        fs::create_dir_all(&install_dir).unwrap();
        fs::write(install_dir.join("frameshelf.exe"), b"old-exe").unwrap();
        fs::write(install_dir.join("lib.dat"), b"same-lib").unwrap();
        fs::write(install_dir.join("old-marker.txt"), b"old").unwrap();

        let cancel = AtomicBool::new(false);
        let last_total = std::sync::atomic::AtomicU64::new(0);
        let staged = download_and_stage_with_install_dir(
            &info,
            &dir.path().join("updates"),
            Some(&install_dir),
            &|_downloaded, total| {
                last_total.store(total, Ordering::Relaxed);
            },
            &cancel,
        )
        .unwrap();
        assert_eq!(
            fs::read(staged.root_dir.join("frameshelf.exe")).unwrap(),
            b"new-exe"
        );
        assert_eq!(
            fs::read(staged.root_dir.join("lib.dat")).unwrap(),
            b"same-lib"
        );
        assert_eq!(
            fs::read(staged.root_dir.join("extra.txt")).unwrap(),
            b"new-extra"
        );
        assert!(!staged.root_dir.join("old-marker.txt").exists());
        assert!(!staged.work_dir.join("update.zip").exists());
        assert!(last_total.load(Ordering::Relaxed) > 0);
        let files_manifest = fs::read_to_string(staged.root_dir.join("files.sha256")).unwrap();
        assert!(files_manifest.contains("  lib.dat\n"));
    }

    #[test]
    fn incremental_progress_reports_changed_files_and_total() {
        let dir = tempfile::tempdir().unwrap();
        let manifest_path = write_incremental_package(
            dir.path(),
            "1.2.0",
            &[
                ("frameshelf.exe", b"new-exe"),
                ("lib.dat", b"same-lib"),
                ("extra.txt", b"new-extra"),
            ],
        );
        let CheckOutcome::Available(info) =
            check_for_update(&test_config(&manifest_path), Version::new(1, 1, 0)).unwrap()
        else {
            panic!("expected available update");
        };

        let install_dir = dir.path().join("install").join("FrameShelf");
        fs::create_dir_all(&install_dir).unwrap();
        fs::write(install_dir.join("frameshelf.exe"), b"old-exe").unwrap();
        fs::write(install_dir.join("lib.dat"), b"same-lib").unwrap();

        let cancel = AtomicBool::new(false);
        let events = std::sync::Mutex::new(Vec::new());
        let staged = download_and_stage_with_install_dir_and_progress(
            &info,
            &dir.path().join("updates"),
            Some(&install_dir),
            &|update| {
                events.lock().unwrap().push(update);
            },
            &cancel,
        )
        .unwrap();
        assert!(staged.root_dir.join("frameshelf.exe").is_file());

        let events = events.into_inner().unwrap();
        assert!(events.iter().any(|event| {
            event.phase == UpdatePhase::Preparing && event.incremental && event.files_total == 3
        }));
        let downloading: Vec<_> = events
            .iter()
            .filter(|event| event.phase == UpdatePhase::Downloading)
            .collect();
        assert!(!downloading.is_empty());
        let last = downloading.last().unwrap();
        assert_eq!(last.total, 16);
        assert_eq!(last.downloaded, 16);
        assert_eq!(last.reused_files, 1);
        assert_eq!(last.changed_files, 2);
        assert_eq!(last.files_total, 2);
        assert_eq!(last.files_done, 2);
        assert!(last.incremental);
        assert!(
            events
                .iter()
                .any(|event| event.phase == UpdatePhase::Staging)
        );
    }

    #[test]
    fn cancelled_incremental_update_does_not_fall_back_to_full_download() {
        let dir = tempfile::tempdir().unwrap();
        let manifest_path = write_incremental_package(
            dir.path(),
            "1.2.0",
            &[
                ("frameshelf.exe", b"new-exe"),
                ("lib.dat", b"same-lib"),
                ("extra.txt", b"new-extra"),
            ],
        );
        let CheckOutcome::Available(info) =
            check_for_update(&test_config(&manifest_path), Version::new(1, 1, 0)).unwrap()
        else {
            panic!("expected available update");
        };

        let install_dir = dir.path().join("install").join("FrameShelf");
        fs::create_dir_all(&install_dir).unwrap();
        fs::write(install_dir.join("frameshelf.exe"), b"old-exe").unwrap();
        fs::write(install_dir.join("lib.dat"), b"same-lib").unwrap();

        let work_root = dir.path().join("updates");
        let cancel = AtomicBool::new(false);
        let result = download_and_stage_with_install_dir_and_progress(
            &info,
            &work_root,
            Some(&install_dir),
            &|update| {
                if update.phase == UpdatePhase::Downloading {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
            &cancel,
        );
        let error = result.expect_err("cancelled incremental update must fail with cancellation");
        assert!(is_cancelled_error(&error), "error={error}");
        // Cancellation must not trigger the full-package fallback.
        assert!(!work_root.join("1.2.0").join("update.zip").exists());
        assert!(!work_root.join("1.2.0").join("stage").exists());
    }

    #[test]
    fn incremental_failure_falls_back_to_full_package() {
        let dir = tempfile::tempdir().unwrap();
        let manifest_path = write_incremental_package(
            dir.path(),
            "1.2.0",
            &[
                ("frameshelf.exe", b"new-exe"),
                ("lib.dat", b"same-lib"),
                ("extra.txt", b"new-extra"),
            ],
        );
        let CheckOutcome::Available(mut info) =
            check_for_update(&test_config(&manifest_path), Version::new(1, 1, 0)).unwrap()
        else {
            panic!("expected available update");
        };
        let extra = info
            .files
            .iter_mut()
            .find(|file| file.path == "extra.txt")
            .unwrap();
        extra.sha256 = "0".repeat(64);

        let install_dir = dir.path().join("install").join("FrameShelf");
        fs::create_dir_all(&install_dir).unwrap();
        fs::write(install_dir.join("frameshelf.exe"), b"old-exe").unwrap();
        fs::write(install_dir.join("lib.dat"), b"same-lib").unwrap();

        let cancel = AtomicBool::new(false);
        let staged = download_and_stage_with_install_dir(
            &info,
            &dir.path().join("updates"),
            Some(&install_dir),
            &|_, _| {},
            &cancel,
        )
        .unwrap();
        assert_eq!(
            fs::read(staged.root_dir.join("extra.txt")).unwrap(),
            b"new-extra"
        );
        assert!(staged.work_dir.join("update.zip").is_file());
    }

    #[test]
    fn rejects_tampered_manifest_signature() {
        let dir = tempfile::tempdir().unwrap();
        let (manifest_path, _) = write_signed_manifest(dir.path(), "1.1.0", "update.zip");
        let mut text = fs::read_to_string(&manifest_path).unwrap();
        text.push(' ');
        fs::write(&manifest_path, text).unwrap();
        let config = UpdateConfig {
            manifest_source: manifest_path.to_string_lossy().into_owned(),
            mirror_prefix: None,
            public_key_hex: pubkey_hex(),
            target: WINDOWS_TARGET.to_string(),
        };
        let error = check_for_update(&config, Version::new(1, 0, 0)).unwrap_err();
        assert!(error.contains("签名校验失败"), "{error}");
    }

    #[test]
    fn canceled_download_stops() {
        let cancel = AtomicBool::new(true);
        cancel.store(true, Ordering::Relaxed);
        let info = UpdateInfo {
            version: Version::new(1, 1, 0),
            notes: String::new(),
            pub_date: String::new(),
            urls: vec!["http://127.0.0.1:1/never".to_string()],
            size: 1,
            sha256: "0".repeat(64),
            files: Vec::new(),
            manifest_text: String::new(),
            manifest_signature: String::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        let result = download_and_stage(&info, dir.path(), &|_, _| {}, &cancel);
        assert_eq!(result.unwrap_err(), "已取消");
    }

    #[test]
    fn filters_update_flags_from_restart_args() {
        let args: Vec<String> = [
            "--library",
            r"C:\Lib",
            "--update-auto",
            "--update-manifest",
            "C:\\latest.json",
            "--update-manifest=C:\\x.json",
        ]
        .iter()
        .map(|value| value.to_string())
        .collect();
        assert_eq!(
            filter_restart_args(&args),
            vec!["--library".to_string(), r"C:\Lib".to_string()]
        );
    }
}
