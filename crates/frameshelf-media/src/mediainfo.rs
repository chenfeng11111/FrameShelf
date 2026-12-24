//! MediaInfo C API 动态绑定与元数据解析。
//!
//! [`MediaInfoReader`] 对应旧版 `Services/MediaInfoMetadataService.cs`：通过 `libloading`
//! 动态加载 `libmediainfo.dll`，读出分辨率、时长（毫秒）、视频 / 音频编码、整体码率与帧率。
//! 图片在 MediaInfo 没有给出宽高时回退到 Skia 只读编码头取得尺寸。
//!
//! # 动态库加载
//!
//! 构造时传入 DLL 路径，或使用 [`MediaInfoReader::from_env`] 读取环境变量
//! [`MEDIAINFO_DLL_ENV`]（`FRAMESHELF_MEDIAINFO_DLL`）。Windows 上必须带
//! `LOAD_WITH_ALTERED_SEARCH_PATH` 标志加载：`libmediainfo.dll` 同目录带有 `libcurl.dll`、
//! OpenSSL 等依赖，普通 `LoadLibraryExW` 不会去 DLL 所在目录搜索依赖。
//!
//! # 线程与取消
//!
//! 读取器可跨线程共享（`Send + Sync`）；每次 [`MetadataReader::extract`] 都创建并使用独立的
//! MediaInfo 句柄（`New → Option → Open → Get* → Close → Delete`），不共享解析状态。
//! MediaInfo 原生打开文件期间无法被中断，因此取消检查发生在调用前后：已取消时返回
//! [`Error::Cancelled`]，打开失败或没有任何可用字段时返回 `Ok(None)`。
//!
//! # 与旧版的字段语义
//!
//! - 时长取 `General.Duration`（毫秒）；写入 [`MediaMetadata::duration_ms`] 时按旧版
//!   `(long)duration.TotalMilliseconds` 截断为正整数毫秒。
//! - 码率是整体码率：`FileSize × 8 / 时长（秒）`，使用 IEEE 舍入到偶数（对应 .NET
//!   `Math.Round` 默认的银行家舍入），而不是视频流码率。
//! - 帧率优先 `FrameRate_Num / FrameRate_Den`，否则回退 `FrameRate`；丢弃非有限、`<= 0`
//!   或 `> 1000` 的值。
//! - `extracted_at` 留空，由上层服务或存储层在保存时填入当前 UTC 时间（与核心模型约定一致）。
//!
//! # 错误映射
//!
//! 动态库加载失败由构造函数返回 `Err(Error::Other / Error::Invalid)`；单个文件无法分析
//! （不存在、无法打开、没有字段）属于正常结果，返回 `Ok(None)`；取消返回
//! `Err(Error::Cancelled)`。

use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use frameshelf_core::models::{MediaKind, MediaMetadata};
use frameshelf_core::traits::MetadataReader;
use frameshelf_core::{CancelToken, Error, Result};
use libloading::Library;

use crate::image::read_image_dimensions;

/// 指定 `libmediainfo.dll` 路径的环境变量名。
pub const MEDIAINFO_DLL_ENV: &str = "FRAMESHELF_MEDIAINFO_DLL";

/// 高于该值的帧率不合常理，会被丢弃（旧版 `MaxFrameRate = 1000`）。
const MAX_FRAME_RATE: f64 = 1000.0;

// MediaInfo_stream_C
const STREAM_GENERAL: u32 = 0;
const STREAM_VIDEO: u32 = 1;
const STREAM_AUDIO: u32 = 2;

// MediaInfo_info_C
const INFO_TEXT: u32 = 1;
const INFO_NAME: u32 = 0;

type NewFn = unsafe extern "system" fn() -> *mut c_void;
type DeleteFn = unsafe extern "system" fn(*mut c_void);
type OpenFn = unsafe extern "system" fn(*mut c_void, *const u16) -> usize;
type CloseFn = unsafe extern "system" fn(*mut c_void);
type GetFn = unsafe extern "system" fn(*mut c_void, u32, usize, *const u16, u32, u32) -> *const u16;
type OptionFn = unsafe extern "system" fn(*mut c_void, *const u16, *const u16) -> *const u16;
type CountGetFn = unsafe extern "system" fn(*mut c_void, u32, usize) -> usize;

/// 把操作系统字符串编码为以 NUL 结尾的 UTF-16。
fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

/// 复制 MediaInfo 返回的以 NUL 结尾的 UTF-16 字符串。
///
/// # Safety
///
/// `ptr` 必须为 null，或指向一个在本次读取期间有效、以 NUL 结尾的 UTF-16 缓冲区
/// （通常是 MediaInfo 拥有的内部字符串，在下一次对同一句柄调用之前有效）。
unsafe fn from_wide_ptr(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }

    let mut len = 0usize;
    // SAFETY: 调用方保证指针指向可读的、以 NUL 结尾的宽字符串。
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

/// 已加载的 `libmediainfo.dll` 及其解析出的函数指针。
struct MediaInfoLib {
    /// 持有动态库句柄，确保函数指针在读取器存活期间有效；字段先于函数指针释放也可以，
    /// 因为所有句柄都在使用期间借用本结构。
    _library: Library,
    new: NewFn,
    delete: DeleteFn,
    open: OpenFn,
    close: CloseFn,
    get: GetFn,
    option: OptionFn,
    count_get: CountGetFn,
}

impl MediaInfoLib {
    /// 从 `path` 加载 `libmediainfo.dll` 并解析所需入口。
    ///
    /// # Safety
    ///
    /// 动态加载本机原生库并按其文档化的 C 签名调用函数；调用方需确保传入的 DLL 可信。
    fn load(path: &Path) -> Result<Self> {
        use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library as WindowsLibrary};

        // SAFETY: 加载用户/部署提供的原生库；LOAD_WITH_ALTERED_SEARCH_PATH 使 Windows
        // 在该 DLL 所在目录搜索 libcurl、OpenSSL 等同级依赖。
        let library: Library =
            unsafe { WindowsLibrary::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH) }
                .map_err(|error| {
                    Error::Other(format!(
                        "无法加载 MediaInfo 动态库 {}: {error}",
                        path.display()
                    ))
                })?
                .into();

        // SAFETY: 每个符号都按 MediaInfo C API（MediaInfoDLL.h）的签名解析；
        // 返回的指针在 `library` 存活期间有效。
        unsafe {
            let new = *library
                .get::<NewFn>(b"MediaInfo_New\0")
                .map_err(|error| Error::Other(format!("MediaInfo_New 缺失: {error}")))?;
            let delete = *library
                .get::<DeleteFn>(b"MediaInfo_Delete\0")
                .map_err(|error| Error::Other(format!("MediaInfo_Delete 缺失: {error}")))?;
            let open = *library
                .get::<OpenFn>(b"MediaInfo_Open\0")
                .map_err(|error| Error::Other(format!("MediaInfo_Open 缺失: {error}")))?;
            let close = *library
                .get::<CloseFn>(b"MediaInfo_Close\0")
                .map_err(|error| Error::Other(format!("MediaInfo_Close 缺失: {error}")))?;
            let get = *library
                .get::<GetFn>(b"MediaInfo_Get\0")
                .map_err(|error| Error::Other(format!("MediaInfo_Get 缺失: {error}")))?;
            let option = *library
                .get::<OptionFn>(b"MediaInfo_Option\0")
                .map_err(|error| Error::Other(format!("MediaInfo_Option 缺失: {error}")))?;
            let count_get = *library
                .get::<CountGetFn>(b"MediaInfo_Count_Get\0")
                .map_err(|error| Error::Other(format!("MediaInfo_Count_Get 缺失: {error}")))?;

            Ok(Self {
                _library: library,
                new,
                delete,
                open,
                close,
                get,
                option,
                count_get,
            })
        }
    }

    /// 创建新的 MediaInfo 句柄；句柄自带解析状态，不应跨线程共享。
    fn new_handle(&self) -> Option<MediaInfo<'_>> {
        // SAFETY: 无参构造函数。
        let handle = unsafe { (self.new)() };
        if handle.is_null() {
            return None;
        }
        Some(MediaInfo {
            lib: self,
            handle,
            opened: false,
        })
    }
}

/// 一个独立的 MediaInfo 句柄；在 `Drop` 时先关闭文件再删除句柄。
struct MediaInfo<'lib> {
    lib: &'lib MediaInfoLib,
    handle: *mut c_void,
    opened: bool,
}

impl MediaInfo<'_> {
    /// `MediaInfo_Open`：返回 `true` 表示文件可以打开。
    fn open(&mut self, path: &Path) -> bool {
        let path = wide(path.as_os_str());
        // SAFETY: 句柄存活；`path` 以 NUL 结尾且在调用期间有效。
        let result = unsafe { (self.lib.open)(self.handle, path.as_ptr()) };
        self.opened = result != 0;
        self.opened
    }

    /// `MediaInfo_Close`：关闭当前打开的文件（若有）。
    fn close(&mut self) {
        if self.opened {
            // SAFETY: 句柄存活且当前有打开的文件。
            unsafe { (self.lib.close)(self.handle) };
            self.opened = false;
        }
    }

    /// `MediaInfo_Option`：设置或查询单个句柄的选项。
    fn option(&self, name: &str, value: &str) -> String {
        let name = wide(OsStr::new(name));
        let value = wide(OsStr::new(value));
        // SAFETY: 句柄存活；两个字符串都以 NUL 结尾且在调用期间有效。
        let ptr = unsafe { (self.lib.option)(self.handle, name.as_ptr(), value.as_ptr()) };
        // SAFETY: MediaInfo 返回其拥有的 NUL 结尾宽字符串；立即复制。
        unsafe { from_wide_ptr(ptr) }
    }

    /// `MediaInfo_Get`：按字段名读取单个文本参数。
    fn get(&self, stream_kind: u32, stream_number: usize, parameter: &str) -> String {
        let parameter = wide(OsStr::new(parameter));
        // SAFETY: 句柄存活；参数名以 NUL 结尾。返回值在调用后立即复制，
        // 之后才可能对同一句柄发起下一次调用。
        let ptr = unsafe {
            (self.lib.get)(
                self.handle,
                stream_kind,
                stream_number,
                parameter.as_ptr(),
                INFO_TEXT,
                INFO_NAME,
            )
        };
        // SAFETY: 返回指针由 MediaInfo 拥有且以 NUL 结尾；此处立即复制到 String。
        unsafe { from_wide_ptr(ptr) }
    }

    /// `MediaInfo_Count_Get`：返回某类流的数量。
    fn count(&self, stream_kind: u32) -> usize {
        // SAFETY: 句柄存活；`usize::MAX` 是 C API 的“所有流”编号（(size_t)-1）。
        unsafe { (self.lib.count_get)(self.handle, stream_kind, usize::MAX) }
    }
}

impl Drop for MediaInfo<'_> {
    fn drop(&mut self) {
        self.close();
        // SAFETY: 句柄由 MediaInfo_New 创建，关闭后不会再次使用。
        unsafe { (self.lib.delete)(self.handle) };
        self.handle = std::ptr::null_mut();
    }
}

/// 使用 MediaInfo C API 读取媒体文件技术元数据的读取器。
///
/// 每个实例持有一个已加载的动态库；每次 [`MetadataReader::extract`] 使用独立句柄，
/// 因此可跨线程共享。构造时若 DLL 加载失败会立即返回错误。
pub struct MediaInfoReader {
    lib: MediaInfoLib,
}

impl MediaInfoReader {
    /// 加载指定路径的 `libmediainfo.dll`。
    ///
    /// 路径为空或 DLL 无法加载/缺少入口时返回错误。
    pub fn new(dll_path: impl AsRef<Path>) -> Result<Self> {
        let path = dll_path.as_ref();
        if path.as_os_str().is_empty() {
            return Err(Error::Invalid("MediaInfo 动态库路径为空".to_string()));
        }
        Ok(Self {
            lib: MediaInfoLib::load(path)?,
        })
    }

    /// 从环境变量 [`MEDIAINFO_DLL_ENV`]（`FRAMESHELF_MEDIAINFO_DLL`）读取路径并加载动态库。
    ///
    /// 环境变量未设置或为空时返回 [`Error::Invalid`]。
    pub fn from_env() -> Result<Self> {
        let path = std::env::var_os(MEDIAINFO_DLL_ENV)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| Error::Invalid(format!("环境变量 {MEDIAINFO_DLL_ENV} 未设置或为空")))?;
        Self::new(Path::new(&path))
    }

    /// 按应用运行时的查找顺序定位并加载 `libmediainfo.dll`：
    /// 可执行文件所在目录（随包附带的 DLL，存在时只使用它，不再读取任何外部路径）；
    /// 否则回退到环境变量 [`MEDIAINFO_DLL_ENV`]、可执行文件祖先目录与工作目录下的
    /// `target/mediainfo`、`target/mediainfo-cache` 和 `target/native`（开发构建），
    /// 最后是本机 NuGet 包缓存（`mediainfo.core.native`，方便直接运行 `cargo run` /
    /// `target` 下的可执行文件）。
    ///
    /// 打包后的应用把 DLL 放在可执行文件同目录；开发时 `scripts/dev-env.ps1` 会设置环境变量，
    /// 或由 `scripts/fetch-mediainfo.ps1` 下载到 `target/mediainfo`。
    pub fn load_default() -> Result<Self> {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf));
        if let Some(dir) = &exe_dir {
            let bundled = dir.join("libmediainfo.dll");
            if bundled.is_file() {
                return Self::new(&bundled);
            }
        }
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(value) = std::env::var_os(MEDIAINFO_DLL_ENV)
            && !value.is_empty()
        {
            candidates.push(PathBuf::from(value));
        }
        if let Some(dir) = exe_dir {
            let mut ancestor = Some(dir.as_path());
            for _ in 0..6 {
                let Some(current) = ancestor else { break };
                candidates.push(
                    current
                        .join("target")
                        .join("mediainfo")
                        .join("libmediainfo.dll"),
                );
                candidates.push(
                    current
                        .join("target")
                        .join("mediainfo-cache")
                        .join("extracted")
                        .join("runtimes")
                        .join("win-x64")
                        .join("native")
                        .join("libmediainfo.dll"),
                );
                candidates.push(
                    current
                        .join("target")
                        .join("native")
                        .join("libmediainfo.dll"),
                );
                ancestor = current.parent();
            }
        }
        candidates.push(
            PathBuf::from("target")
                .join("mediainfo")
                .join("libmediainfo.dll"),
        );
        candidates.push(
            PathBuf::from("target")
                .join("mediainfo-cache")
                .join("extracted")
                .join("runtimes")
                .join("win-x64")
                .join("native")
                .join("libmediainfo.dll"),
        );
        candidates.push(
            PathBuf::from("target")
                .join("native")
                .join("libmediainfo.dll"),
        );
        candidates.extend(nuget_mediainfo_candidates());

        let mut errors = Vec::new();
        let mut seen: Vec<PathBuf> = Vec::new();
        for candidate in candidates {
            if !candidate.is_file() || seen.contains(&candidate) {
                continue;
            }
            seen.push(candidate.clone());
            match Self::new(&candidate) {
                Ok(reader) => return Ok(reader),
                Err(error) => errors.push(format!("{}: {error}", candidate.display())),
            }
        }
        Err(if errors.is_empty() {
            Error::Invalid(format!(
                "未找到 libmediainfo.dll（可设置 {MEDIAINFO_DLL_ENV} 或运行 scripts/fetch-mediainfo.ps1）"
            ))
        } else {
            Error::Other(errors.join("; "))
        })
    }
}

/// 本机 NuGet 包缓存中的 `libmediainfo.dll` 候选路径（新版本优先）。
///
/// 旧的开发流程有时只恢复了 NuGet 缓存而没有运行 `scripts/fetch-mediainfo.ps1`，
/// 直接启动 `target` 下的可执行文件时仍应能找到同版本的本地原生库。
fn nuget_mediainfo_candidates() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(value) = std::env::var_os("NUGET_PACKAGES")
        && !value.is_empty()
    {
        roots.push(PathBuf::from(value));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE")
        && !profile.is_empty()
    {
        let default_root = PathBuf::from(profile)
            .join(".nuget")
            .join("packages");
        if !roots.contains(&default_root) {
            roots.push(default_root);
        }
    }
    nuget_mediainfo_candidates_in(&roots)
}

fn nuget_mediainfo_candidates_in(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for root in roots {
        let package_dir = root.join("mediainfo.core.native");
        let Ok(entries) = std::fs::read_dir(&package_dir) else {
            continue;
        };
        let mut versions: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_dir())
            .collect();
        versions.sort();
        for version_dir in versions.into_iter().rev() {
            let candidate = version_dir
                .join("runtimes")
                .join("win-x64")
                .join("native")
                .join("libmediainfo.dll");
            if candidate.is_file() {
                candidates.push(candidate);
            }
        }
    }
    candidates
}

impl MetadataReader for MediaInfoReader {
    fn extract(
        &self,
        file_path: &Path,
        kind: MediaKind,
        cancel: &CancelToken,
    ) -> Result<Option<MediaMetadata>> {
        if file_path.as_os_str().is_empty() || file_path.to_string_lossy().trim().is_empty() {
            return Ok(None);
        }

        cancel.check()?;

        let Some(mut handle) = self.lib.new_handle() else {
            // 基础设施故障（原生库无法创建句柄），不是“这个文件读不出信息”：
            // 调用方不得据此把文件记为“已分析但没有结果”。
            return Err(Error::Other("MediaInfo 无法创建读取句柄。".to_string()));
        };

        // 保持数值为原始文本并禁用网络访问（与 spike 一致）。
        let _ = handle.option("ReadByHuman", "0");
        let _ = handle.option("Internet", "no");

        let opened = handle.open(file_path);

        // 原生库打开文件期间无法被中断，因此调用返回后再检查一次取消标记。
        cancel.check()?;
        if !opened {
            return Ok(None);
        }

        let fields = read_fields(&handle, file_path);
        cancel.check()?;

        let metadata = build_metadata(file_path, kind, fields);
        cancel.check()?;
        Ok(metadata)
    }
}

/// MediaInfo 原始字段解析结果。
#[derive(Debug, Default)]
struct RawFields {
    width: Option<i32>,
    height: Option<i32>,
    duration_ms: Option<f64>,
    video_codec: Option<String>,
    audio_codec: Option<String>,
    bitrate: Option<i64>,
    frame_rate: Option<f64>,
}

/// 从已打开的 MediaInfo 句柄读取原始字段（对应旧版 `Build` 的数据收集部分）。
fn read_fields(handle: &MediaInfo<'_>, file_path: &Path) -> RawFields {
    let mut fields = RawFields::default();

    if handle.count(STREAM_VIDEO) > 0 {
        fields.width = parse_positive_i32(&handle.get(STREAM_VIDEO, 0, "Width"));
        fields.height = parse_positive_i32(&handle.get(STREAM_VIDEO, 0, "Height"));
        fields.video_codec = clean(&handle.get(STREAM_VIDEO, 0, "Format"));

        let numerator = parse_positive_i64(&handle.get(STREAM_VIDEO, 0, "FrameRate_Num"));
        let denominator = parse_positive_i64(&handle.get(STREAM_VIDEO, 0, "FrameRate_Den"));
        let rate = match (numerator, denominator) {
            (Some(num), Some(den)) => Some(num as f64 / den as f64),
            _ => parse_f64(&handle.get(STREAM_VIDEO, 0, "FrameRate")),
        };
        fields.frame_rate =
            rate.filter(|value| value.is_finite() && *value > 0.0 && *value <= MAX_FRAME_RATE);
    }

    if handle.count(STREAM_AUDIO) > 0 {
        fields.audio_codec = clean(&handle.get(STREAM_AUDIO, 0, "Format"));
    }

    let duration = parse_f64(&handle.get(STREAM_GENERAL, 0, "Duration"))
        .filter(|value| value.is_finite() && *value > 0.0);
    fields.duration_ms = duration;

    // 旧版 ComputeBitrate：整体码率 = 文件大小 * 8 / 时长（秒），四舍五入到偶数。
    if let Some(duration_ms) = duration
        && let Some(size) = general_size(handle, file_path)
    {
        let bits_per_second = size as f64 * 8.0 / (duration_ms / 1000.0);
        if bits_per_second.is_finite()
            && bits_per_second >= 0.0
            && bits_per_second <= i64::MAX as f64
        {
            fields.bitrate = Some(bits_per_second.round_ties_even() as i64);
        }
    }

    fields
}

/// 文件大小：优先 MediaInfo 的 `FileSize`（26.x 字段名），退回旧名 `Size`，
/// 再退回文件系统长度（旧版 `ComputeBitrate` 的回退）。
fn general_size(handle: &MediaInfo<'_>, file_path: &Path) -> Option<u64> {
    ["FileSize", "Size"]
        .iter()
        .find_map(|name| {
            handle
                .get(STREAM_GENERAL, 0, name)
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|value| *value > 0)
        })
        .or_else(|| {
            std::fs::metadata(file_path)
                .ok()
                .map(|metadata| metadata.len())
                .filter(|value| *value > 0)
        })
}

/// 由原始字段构造最终元数据；图片缺少宽高时用 Skia 读取编码头兜底。
fn build_metadata(
    file_path: &Path,
    kind: MediaKind,
    mut fields: RawFields,
) -> Option<MediaMetadata> {
    if kind == MediaKind::Image
        && (fields.width.is_none() || fields.height.is_none())
        && let Some((width, height)) = read_image_dimensions(file_path)
    {
        if fields.width.is_none() {
            fields.width = Some(width);
        }
        if fields.height.is_none() {
            fields.height = Some(height);
        }
    }

    let duration_ms = fields.duration_ms.map(|value| value as i64);

    let metadata = MediaMetadata {
        width: fields.width,
        height: fields.height,
        duration_ms,
        video_codec: fields.video_codec,
        audio_codec: fields.audio_codec,
        bitrate: fields.bitrate,
        frame_rate: fields.frame_rate,
        extracted_at: String::new(),
    };

    if metadata.width.is_none()
        && metadata.height.is_none()
        && metadata.duration_ms.is_none()
        && metadata.video_codec.is_none()
        && metadata.audio_codec.is_none()
        && metadata.bitrate.is_none()
        && metadata.frame_rate.is_none()
    {
        return None;
    }

    Some(metadata)
}

fn parse_f64(value: &str) -> Option<f64> {
    value.trim().parse::<f64>().ok()
}

fn parse_positive_i64(value: &str) -> Option<i64> {
    value.trim().parse::<i64>().ok().filter(|value| *value > 0)
}

fn parse_positive_i32(value: &str) -> Option<i32> {
    parse_positive_i64(value).and_then(|value| i32::try_from(value).ok())
}

fn clean(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use frameshelf_core::models::MediaKind;
    use skia_safe::{AlphaType, Color, ColorType, EncodedImageFormat, ImageInfo, Paint, surfaces};
    use std::path::PathBuf;
    use tempfile::tempdir;

    /// 在环境变量或本机 NuGet 缓存中查找 `libmediainfo.dll`（不复制进仓库）。
    fn find_mediainfo_dll() -> Option<PathBuf> {
        if let Some(value) = std::env::var_os(MEDIAINFO_DLL_ENV) {
            let path = PathBuf::from(value);
            if path.is_file() {
                return Some(path);
            }
        }

        let user_profile = std::env::var_os("USERPROFILE")?;
        let package_root = PathBuf::from(user_profile)
            .join(".nuget")
            .join("packages")
            .join("mediainfo.core.native");
        let entries = std::fs::read_dir(package_root).ok()?;
        let mut versions: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_dir())
            .collect();
        versions.sort();

        for version_dir in versions.into_iter().rev() {
            let candidate = version_dir
                .join("runtimes")
                .join("win-x64")
                .join("native")
                .join("libmediainfo.dll");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }

    fn reader_or_skip(test_name: &str) -> Option<MediaInfoReader> {
        let Some(dll) = find_mediainfo_dll() else {
            eprintln!(
                "跳过 {test_name}: 未在 {MEDIAINFO_DLL_ENV} 或 NuGet 缓存中找到 libmediainfo.dll"
            );
            return None;
        };
        Some(MediaInfoReader::new(&dll).expect("应能加载找到的 libmediainfo.dll"))
    }

    fn test_fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests")
            .join("fixtures")
            .join("legacy-library")
            .join("视频")
            .join(name)
    }

    fn write_png(path: &Path, width: i32, height: i32) {
        let info = ImageInfo::new(
            (width, height),
            ColorType::RGBA8888,
            AlphaType::Premul,
            None,
        );
        let mut surface = surfaces::raster(&info, None, None).unwrap();
        {
            let canvas = surface.canvas();
            canvas.clear(Color::from_rgb(70, 130, 180));
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgb(255, 165, 0));
            canvas.draw_circle(
                ((width as f32) / 2.0, (height as f32) / 2.0),
                (width.min(height) as f32) / 4.0,
                &paint,
            );
        }
        let data = surface
            .image_snapshot()
            .encode(None, EncodedImageFormat::PNG, 100)
            .unwrap();
        std::fs::write(path, data.as_bytes()).unwrap();
    }

    #[test]
    fn loading_a_missing_dll_is_an_error() {
        let workspace = tempdir().unwrap();
        let result = MediaInfoReader::new(workspace.path().join("missing-mediainfo.dll"));
        assert!(result.is_err());
    }

    #[test]
    fn nuget_candidates_prefer_newest_version_and_skip_incomplete_packages() {
        let workspace = tempdir().unwrap();
        let root = workspace.path().join("packages");
        let make = |version: &str| {
            let dir = root
                .join("mediainfo.core.native")
                .join(version)
                .join("runtimes")
                .join("win-x64")
                .join("native");
            std::fs::create_dir_all(&dir).unwrap();
            let dll = dir.join("libmediainfo.dll");
            std::fs::write(&dll, b"dll").unwrap();
            dll
        };
        let old = make("26.10.0");
        let new = make("27.1.0");
        // 没有原生 DLL 的包目录应被忽略。
        std::fs::create_dir_all(root.join("mediainfo.core.native").join("99.0.0")).unwrap();

        let candidates = nuget_mediainfo_candidates_in(&[root]);
        assert_eq!(candidates, vec![new, old]);
    }

    #[test]
    fn types_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<MediaInfoReader>();
        assert_send_sync::<crate::image::SkiaImageThumbnailGenerator>();
        assert_send_sync::<crate::mpv_thumbnail::MpvThumbnailGenerator>();
        assert_send_sync::<crate::fingerprint::SkiaThumbnailFingerprinter>();
    }

    #[test]
    fn reads_the_dimensions_of_an_image_via_skia_fallback() {
        let Some(reader) = reader_or_skip("reads_the_dimensions_of_an_image_via_skia_fallback")
        else {
            return;
        };
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("sample.png");
        write_png(&path, 123, 45);

        let metadata = reader
            .extract(&path, MediaKind::Image, &CancelToken::new())
            .unwrap();

        let metadata = metadata.expect("应读出图片宽高");
        assert_eq!(metadata.width, Some(123));
        assert_eq!(metadata.height, Some(45));
        assert!(metadata.extracted_at.is_empty());
    }

    #[test]
    fn reads_video_properties_from_fixture() {
        let Some(reader) = reader_or_skip("reads_video_properties_from_fixture") else {
            return;
        };
        let path = test_fixture("clip.mp4");
        if !path.is_file() {
            eprintln!(
                "跳过 reads_video_properties_from_fixture：缺少测试夹具 {}",
                path.display()
            );
            return;
        }

        let metadata = reader
            .extract(&path, MediaKind::Video, &CancelToken::new())
            .unwrap()
            .expect("应读出视频元数据");

        // 期望值来自旧版夹具清单（tests/fixtures/legacy-library.manifest.json）。
        assert_eq!(metadata.width, Some(160));
        assert_eq!(metadata.height, Some(120));
        assert_eq!(metadata.duration_ms, Some(2000));
        assert_eq!(metadata.video_codec.as_deref(), Some("AVC"));
        assert_eq!(metadata.audio_codec.as_deref(), Some("AAC"));
        assert_eq!(metadata.frame_rate, Some(10.0));
        assert_eq!(metadata.bitrate, Some(23_860));
        assert!(metadata.extracted_at.is_empty());
    }

    #[test]
    fn missing_and_corrupt_files_return_none() {
        let Some(reader) = reader_or_skip("missing_and_corrupt_files_return_none") else {
            return;
        };
        let workspace = tempdir().unwrap();
        let cancel = CancelToken::new();

        let missing = workspace.path().join("missing.mp4");
        assert_eq!(
            reader.extract(&missing, MediaKind::Video, &cancel).unwrap(),
            None
        );

        let corrupt = workspace.path().join("corrupt.mp4");
        std::fs::write(&corrupt, b"not a video").unwrap();
        assert_eq!(
            reader.extract(&corrupt, MediaKind::Video, &cancel).unwrap(),
            None
        );

        let text = workspace.path().join("notes.txt");
        std::fs::write(&text, b"FrameShelf is a media library manager.").unwrap();
        assert_eq!(
            reader.extract(&text, MediaKind::Image, &cancel).unwrap(),
            None
        );

        assert_eq!(
            reader
                .extract(Path::new(""), MediaKind::Video, &cancel)
                .unwrap(),
            None
        );
    }

    #[test]
    fn cancellation_is_propagated() {
        let Some(reader) = reader_or_skip("cancellation_is_propagated") else {
            return;
        };
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("sample.mp4");
        std::fs::write(&path, b"anything").unwrap();

        let cancel = CancelToken::new();
        cancel.cancel();
        let result = reader.extract(&path, MediaKind::Video, &cancel);

        assert!(matches!(result, Err(Error::Cancelled)));
    }
}
