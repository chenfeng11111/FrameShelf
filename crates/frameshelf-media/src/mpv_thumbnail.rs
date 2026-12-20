//! libmpv 截帧（视频缩略图兜底）。
//!
//! [`MpvThumbnailGenerator`] 对应旧版 `Services/FfmpegThumbnailGenerator.cs` 的职责，但不再
//! 依赖外部 `ffmpeg` 可执行文件，而是复用随应用分发的 `libmpv-2.dll`（内置 FFmpeg）：
//!
//! - 每次尝试创建一个无窗口 libmpv 实例（`vo=image`、`ao=null`、关闭音频与交互），加载
//!   视频并截取一帧，按原比例缩放到 480×480 方框内且不放大，输出 JPEG（质量 85）；
//! - 第一次尝试在输入前定位到 1 秒处（较短的视频在该位置可能没有帧），失败后退回 0 秒；
//! - 生成器可跨线程共享（`Send + Sync`），每次调用阻塞调用线程；每次尝试默认超时为 30 秒
//!   （可用 [`MpvThumbnailGenerator::with_timeout`] 调整），两次尝试各自计时；
//! - 超时：结束并销毁 mpv 实例后返回 `Ok(false)`（随后仍会尝试 0 秒）；取消：销毁实例并
//!   返回 [`Error::Cancelled`]；无法加载 libmpv、配置/初始化失败、退出出错或没有写出非空
//!   目标文件：返回 `Ok(false)`。
//!
//! mpv 的 `image` 输出驱动会把帧写成目录里的编号图片（如 `00000001.jpg`），因此每次
//! 尝试都会在系统临时目录下创建独立的输出目录，成功后将生成的 JPEG 复制到目标路径，并在
//! 结束时清理该目录。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use frameshelf_core::traits::{ThumbnailGenerator, ThumbnailRequest};
use frameshelf_core::{CancelToken, Error, Result};

use crate::mpv::{MpvApi, capture_frame_to_image_dir};

/// 等待 mpv 完成截帧时的尝试目录计数器。
static ATTEMPT_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 使用 libmpv 为视频截帧的缩略图生成器。
#[derive(Clone)]
pub struct MpvThumbnailGenerator {
    api: Arc<MpvApi>,
    timeout: Duration,
}

impl MpvThumbnailGenerator {
    /// 每次截帧尝试的默认超时（30 秒）。
    pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

    /// 使用给定 libmpv API 和默认超时（30 秒）创建生成器。
    pub fn new(api: Arc<MpvApi>) -> Self {
        Self {
            api,
            timeout: Self::DEFAULT_TIMEOUT,
        }
    }

    /// 使用指定超时创建生成器；超时为 0 时 mpv 实例几乎会立即被终止并视为失败。
    pub fn with_timeout(api: Arc<MpvApi>, timeout: Duration) -> Self {
        Self { api, timeout }
    }
}

impl ThumbnailGenerator for MpvThumbnailGenerator {
    fn name(&self) -> &'static str {
        "libmpv"
    }

    fn try_generate(&self, request: &ThumbnailRequest, cancel: &CancelToken) -> Result<bool> {
        cancel.check()?;

        // 第一次尝试会跳到文件内部的某个位置；较短的片段在该位置可能没有帧。
        if self.run_attempt(request, 1.0, cancel)? {
            return Ok(true);
        }

        cancel.check()?;
        self.run_attempt(request, 0.0, cancel)
    }

    fn try_generate_at(
        &self,
        request: &ThumbnailRequest,
        position_ms: i64,
        cancel: &CancelToken,
    ) -> Result<bool> {
        cancel.check()?;
        let seconds = position_ms.max(0) as f64 / 1000.0;
        self.run_attempt(request, seconds, cancel)
    }
}

impl MpvThumbnailGenerator {
    /// 运行一次 libmpv 截帧尝试。
    fn run_attempt(
        &self,
        request: &ThumbnailRequest,
        seek_seconds: f64,
        cancel: &CancelToken,
    ) -> Result<bool> {
        cancel.check()?;

        let output_dir = attempt_directory();
        if fs::create_dir_all(&output_dir).is_err() {
            return Ok(false);
        }

        let outcome = capture_frame_to_image_dir(
            &self.api,
            &request.source_path,
            &output_dir,
            seek_seconds,
            self.timeout,
            cancel,
        );

        let result = match outcome {
            Ok(true) => copy_first_jpeg(&output_dir, &request.destination_path),
            Ok(false) => Ok(false),
            Err(Error::Cancelled) => Err(Error::Cancelled),
            Err(_) => Ok(false),
        };

        let _ = fs::remove_dir_all(&output_dir);
        result
    }
}

/// 为一次尝试生成唯一的临时输出目录。
fn attempt_directory() -> PathBuf {
    let sequence = ATTEMPT_COUNTER.fetch_add(1, Ordering::Relaxed);
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "frameshelf-mpv-thumb-{}-{}-{}",
        std::process::id(),
        millis,
        sequence
    ))
}

/// 把 mpv 在输出目录中写出的第一个非空 JPEG 复制到目标路径。
fn copy_first_jpeg(output_dir: &Path, destination: &Path) -> Result<bool> {
    let Ok(entries) = fs::read_dir(output_dir) else {
        return Ok(false);
    };

    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("jpg"))
                && fs::metadata(path)
                    .map(|metadata| metadata.len() > 0)
                    .unwrap_or(false)
        })
        .collect();
    candidates.sort();

    let Some(produced) = candidates.first() else {
        return Ok(false);
    };

    Ok(fs::copy(produced, destination).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use frameshelf_core::models::MediaKind;
    use std::time::Duration;
    use tempfile::tempdir;

    fn api_or_skip() -> Option<Arc<MpvApi>> {
        match MpvApi::load_default() {
            Ok(api) => Some(Arc::new(api)),
            Err(error) => {
                eprintln!("跳过 libmpv 缩略图测试：{error}");
                None
            }
        }
    }

    fn fixture_video(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests")
            .join("fixtures")
            .join("legacy-library")
            .join("视频")
            .join(name)
    }

    fn request(source: &Path, destination: &Path) -> ThumbnailRequest {
        ThumbnailRequest {
            source_path: source.to_path_buf(),
            destination_path: destination.to_path_buf(),
            kind: MediaKind::Video,
        }
    }

    /// 从 JPEG 字节流解析图像宽高（查找 SOF 标记段）。
    fn jpeg_size(bytes: &[u8]) -> Option<(u16, u16)> {
        if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
            return None;
        }
        let mut index = 2;
        while index + 1 < bytes.len() {
            if bytes[index] != 0xFF {
                index += 1;
                continue;
            }
            let marker = bytes[index + 1];
            index += 2;
            match marker {
                0xD8 | 0xD9 | 0x01 | 0xD0..=0xD7 => continue,
                _ => {}
            }
            if index + 1 >= bytes.len() {
                break;
            }
            let length = u16::from_be_bytes([bytes[index], bytes[index + 1]]) as usize;
            if length < 2 {
                break;
            }
            let is_sof = matches!(
                marker,
                0xC0 | 0xC1
                    | 0xC2
                    | 0xC3
                    | 0xC5
                    | 0xC6
                    | 0xC7
                    | 0xC9
                    | 0xCA
                    | 0xCB
                    | 0xCD
                    | 0xCE
                    | 0xCF
            );
            if is_sof {
                if index + 7 > bytes.len() {
                    return None;
                }
                let height = u16::from_be_bytes([bytes[index + 3], bytes[index + 4]]);
                let width = u16::from_be_bytes([bytes[index + 5], bytes[index + 6]]);
                return Some((width, height));
            }
            index += length;
        }
        None
    }

    #[test]
    fn generator_name_is_stable() {
        let Some(api) = api_or_skip() else {
            return;
        };
        assert_eq!(MpvThumbnailGenerator::new(api).name(), "libmpv");
    }

    #[test]
    fn generates_jpeg_within_the_480_box() {
        let Some(api) = api_or_skip() else {
            return;
        };
        let source = fixture_video("clip.mp4");
        if !source.is_file() {
            eprintln!("跳过 libmpv 缩略图测试：缺少测试夹具 {}", source.display());
            return;
        }
        let workspace = tempdir().unwrap();
        let destination = workspace.path().join("thumb.tmp");

        let generated = MpvThumbnailGenerator::new(api)
            .try_generate(&request(&source, &destination), &CancelToken::new())
            .unwrap();

        assert!(generated, "libmpv 应能为视频生成缩略图");
        let bytes = fs::read(&destination).unwrap();
        assert_eq!(&bytes[..3], b"\xFF\xD8\xFF", "输出应为 JPEG");
        let (width, height) = jpeg_size(&bytes).expect("应能解析 JPEG 尺寸");
        assert!(width > 0 && height > 0);
        assert!(
            width <= 480 && height <= 480,
            "缩略图 {width}x{height} 超过 480 方框"
        );
        let (source_width, source_height) = (160u16, 120u16);
        assert!(
            width <= source_width && height <= source_height,
            "缩略图 {width}x{height} 不应放大源视频 {source_width}x{source_height}"
        );
    }

    #[test]
    fn scales_large_video_into_the_480_box_preserving_aspect_ratio() {
        let Some(api) = api_or_skip() else {
            return;
        };
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests")
            .join("fixtures")
            .join("media")
            .join("wide.mp4");
        if !source.is_file() {
            eprintln!("跳过 libmpv 缩略图测试：缺少测试夹具 {}", source.display());
            return;
        }
        let workspace = tempdir().unwrap();
        let destination = workspace.path().join("wide.tmp");

        let generated = MpvThumbnailGenerator::new(api)
            .try_generate(&request(&source, &destination), &CancelToken::new())
            .unwrap();

        assert!(generated, "大尺寸视频应生成缩略图");
        let bytes = fs::read(&destination).unwrap();
        assert_eq!(&bytes[..3], b"\xFF\xD8\xFF", "输出应为 JPEG");
        let (width, height) = jpeg_size(&bytes).expect("应能解析 JPEG 尺寸");
        assert_eq!(
            (width, height),
            (480, 270),
            "640×360 源视频应等比缩到 480×270"
        );
    }

    #[test]
    fn generates_thumbnail_for_short_video() {
        let Some(api) = api_or_skip() else {
            return;
        };
        let source = fixture_video("clip_short.mp4");
        if !source.is_file() {
            eprintln!("跳过 libmpv 缩略图测试：缺少测试夹具 {}", source.display());
            return;
        }
        let workspace = tempdir().unwrap();
        let destination = workspace.path().join("short.tmp");

        let generated = MpvThumbnailGenerator::new(api)
            .try_generate(&request(&source, &destination), &CancelToken::new())
            .unwrap();

        assert!(generated, "短片段也应生成缩略图");
        let bytes = fs::read(&destination).unwrap();
        assert_eq!(&bytes[..3], b"\xFF\xD8\xFF");
    }

    #[test]
    fn timeout_returns_false_without_creating_destination() {
        let Some(api) = api_or_skip() else {
            return;
        };
        let source = fixture_video("clip.mp4");
        if !source.is_file() {
            eprintln!("跳过 libmpv 缩略图测试：缺少测试夹具 {}", source.display());
            return;
        }
        let workspace = tempdir().unwrap();
        let destination = workspace.path().join("timeout.tmp");

        let generated = MpvThumbnailGenerator::with_timeout(api, Duration::ZERO)
            .try_generate(&request(&source, &destination), &CancelToken::new())
            .unwrap();

        assert!(!generated);
        assert!(!destination.exists());
    }

    #[test]
    fn missing_source_returns_false_without_creating_destination() {
        let Some(api) = api_or_skip() else {
            return;
        };
        let workspace = tempdir().unwrap();
        let source = workspace.path().join("missing.mp4");
        let destination = workspace.path().join("missing.tmp");

        let generated = MpvThumbnailGenerator::with_timeout(api, Duration::from_secs(5))
            .try_generate(&request(&source, &destination), &CancelToken::new())
            .unwrap();

        assert!(!generated);
        assert!(!destination.exists());
    }

    #[test]
    fn cancelled_token_returns_cancelled() {
        let Some(api) = api_or_skip() else {
            return;
        };
        let workspace = tempdir().unwrap();
        let destination = workspace.path().join("cancelled.tmp");
        let cancel = CancelToken::new();
        cancel.cancel();

        let result = MpvThumbnailGenerator::new(api)
            .try_generate(&request(Path::new("clip.mp4"), &destination), &cancel);

        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(!destination.exists());
    }
}
