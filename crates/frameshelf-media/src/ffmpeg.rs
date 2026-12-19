//! ffmpeg 子进程截帧（视频缩略图兜底）。
//!
//! [`FfmpegThumbnailGenerator`] 对应旧版 `Services/FfmpegThumbnailGenerator.cs`：
//! 调用 ffmpeg 提取视频的一帧，在保持宽高比的前提下缩放到 480 像素方框内且永不放大，
//! 并以 JPEG 写入目标路径。第一次尝试在输入前 `-ss 1` 跳转（较短的视频在该位置可能没有帧），
//! 失败后退回 `-ss 0`。
//!
//! # 线程、超时与取消
//!
//! 生成器可跨线程共享（`Send + Sync`），每次调用都会启动独立的 ffmpeg 子进程，阻塞调用线程
//! 直到子进程结束、超时或被取消。每次尝试默认超时为 30 秒（可用
//! [`FfmpegThumbnailGenerator::with_timeout`] 调整），两次尝试各自计时。等待期间以短间隔
//! 轮询子进程并检查 [`CancelToken`]：
//!
//! - 超时：结束子进程并返回 `Ok(false)`（随后仍会按旧版语义尝试 `-ss 0`）；
//! - 取消：结束子进程并返回 [`Error::Cancelled`]；
//! - ffmpeg 不存在、无法启动、退出码非 0 或没有写出非空目标文件：返回 `Ok(false)`。
//!
//! 子进程的标准输出与标准错误被重定向到空设备，避免管道写满阻塞，也不会在 GUI 程序中弹出
//! 控制台窗口。结束进程使用 [`std::process::Child::kill`] 直接终止 ffmpeg 子进程；该截帧
//! 调用不会让 ffmpeg 再派生子进程。

use std::ffi::OsString;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use frameshelf_core::traits::{ThumbnailGenerator, ThumbnailRequest};
use frameshelf_core::{CancelToken, Error, Result};

/// 未配置可执行文件路径时使用的程序名，由操作系统在 `PATH` 中查找。
const DEFAULT_EXECUTABLE: &str = "ffmpeg";

/// 缩放滤镜：保持宽高比放入 480 像素方框内，不放大（与旧版完全一致）。
const SCALE_FILTER: &str = "scale='min(480,iw)':'min(480,ih)':force_original_aspect_ratio=decrease";

/// 等待子进程时的轮询间隔。
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// Windows `CREATE_NO_WINDOW`：创建无控制台窗口的子进程。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 使用 ffmpeg 子进程生成视频缩略图的生成器。
#[derive(Debug, Clone, Copy)]
pub struct FfmpegThumbnailGenerator {
    timeout: Duration,
}

impl FfmpegThumbnailGenerator {
    /// 每次截帧尝试的默认超时（30 秒）。
    pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

    /// 使用默认超时（30 秒）创建生成器。
    pub fn new() -> Self {
        Self {
            timeout: Self::DEFAULT_TIMEOUT,
        }
    }

    /// 使用指定超时创建生成器；超时为 0 时子进程几乎会立即被终止并视为失败。
    pub fn with_timeout(timeout: Duration) -> Self {
        Self { timeout }
    }
}

impl Default for FfmpegThumbnailGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl ThumbnailGenerator for FfmpegThumbnailGenerator {
    fn name(&self) -> &'static str {
        "ffmpeg"
    }

    fn try_generate(&self, request: &ThumbnailRequest, cancel: &CancelToken) -> Result<bool> {
        cancel.check()?;

        let executable = resolve_executable(request.ffmpeg_path.as_deref());

        // 第一次尝试会跳到文件内部的某个位置；较短的片段在该位置可能没有帧。
        if self.run_attempt(&executable, request, 1, cancel)? {
            return Ok(true);
        }

        cancel.check()?;
        self.run_attempt(&executable, request, 0, cancel)
    }
}

/// 解析 ffmpeg 可执行文件：配置值非空白时使用去空白后的路径，否则使用 `PATH` 中的 `ffmpeg`。
fn resolve_executable(configured_path: Option<&str>) -> OsString {
    match configured_path.map(str::trim) {
        Some(path) if !path.is_empty() => OsString::from(path),
        _ => OsString::from(DEFAULT_EXECUTABLE),
    }
}

impl FfmpegThumbnailGenerator {
    /// 运行一次 ffmpeg 截帧尝试。
    fn run_attempt(
        &self,
        executable: &OsString,
        request: &ThumbnailRequest,
        seek_seconds: u32,
        cancel: &CancelToken,
    ) -> Result<bool> {
        cancel.check()?;

        let mut command = Command::new(executable);
        command
            .arg("-hide_banner")
            .arg("-loglevel")
            .arg("error")
            .arg("-y")
            .arg("-ss")
            .arg(seek_seconds.to_string())
            .arg("-i")
            .arg(&request.source_path)
            .arg("-frames:v")
            .arg("1")
            .arg("-vf")
            .arg(SCALE_FILTER)
            // 缓存写入的是 ".tmp" 文件，因此无法根据扩展名推断出封装器。
            .arg("-f")
            .arg("image2")
            .arg("-update")
            .arg("1")
            .arg(&request.destination_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        let Ok(mut child) = command.spawn() else {
            // ffmpeg 未安装或无法启动。
            return Ok(false);
        };

        let started = Instant::now();
        loop {
            if cancel.is_cancelled() {
                terminate(&mut child);
                return Err(Error::Cancelled);
            }

            match child.try_wait() {
                Ok(Some(status)) => {
                    return Ok(status.success() && has_content(&request.destination_path));
                }
                Ok(None) => {}
                Err(_) => {
                    terminate(&mut child);
                    return Ok(false);
                }
            }

            if started.elapsed() >= self.timeout {
                terminate(&mut child);
                return Ok(false);
            }

            std::thread::sleep(POLL_INTERVAL);
        }
    }
}

/// 目标文件存在且长度大于 0（对应旧版 `HasContent`）。
fn has_content(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.len() > 0)
        .unwrap_or(false)
}

/// 结束并回收子进程；进程已经退出时忽略错误。
fn terminate(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;
    use frameshelf_core::models::MediaKind;
    use skia_safe::codec::Result as CodecResult;
    use skia_safe::{AlphaType, ColorType, ImageInfo};
    use std::path::{Path, PathBuf};
    use tempfile::tempdir;

    fn request(source: &Path, destination: &Path, ffmpeg_path: Option<&str>) -> ThumbnailRequest {
        ThumbnailRequest {
            source_path: source.to_path_buf(),
            destination_path: destination.to_path_buf(),
            kind: MediaKind::Video,
            ffmpeg_path: ffmpeg_path.map(str::to_string),
        }
    }

    fn ffmpeg_available() -> bool {
        Command::new("ffmpeg")
            .arg("-version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    fn generate_test_video(path: &Path, width: u32, height: u32, duration_seconds: f64) -> bool {
        let source = format!("testsrc2=size={width}x{height}:rate=25:duration={duration_seconds}");
        Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &source,
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    fn decode_thumbnail_dimensions(path: &Path) -> (i32, i32) {
        let bytes = std::fs::read(path).unwrap();
        assert!(bytes.len() > 2);
        assert_eq!(&bytes[..2], b"\xFF\xD8", "ffmpeg 输出应为 JPEG");
        let mut codec = crate::image::open_codec_from_path(path).expect("JPEG 应可解码");
        let info = codec.info();
        let (width, height) = (info.width(), info.height());
        assert!(width > 0 && height > 0);
        // 实际解码一次，确认不是只有文件头。
        let decode_info = ImageInfo::new(
            (width, height),
            ColorType::RGBA8888,
            AlphaType::Opaque,
            None,
        );
        let row_bytes = decode_info.min_row_bytes();
        let mut pixels = vec![0u8; decode_info.compute_byte_size(row_bytes)];
        let result = codec.get_pixels_with_options(&decode_info, &mut pixels, row_bytes, None);
        assert!(matches!(
            result,
            CodecResult::Success | CodecResult::IncompleteInput
        ));
        (width, height)
    }

    #[test]
    fn name_is_stable() {
        assert_eq!(FfmpegThumbnailGenerator::new().name(), "ffmpeg");
        assert_eq!(
            FfmpegThumbnailGenerator::default().timeout,
            Duration::from_secs(30)
        );
    }

    #[test]
    fn missing_configured_executable_returns_false() {
        let workspace = tempdir().unwrap();
        let source = workspace.path().join("clip.mp4");
        std::fs::write(&source, b"not a video").unwrap();
        let destination = workspace.path().join("thumb.tmp");

        let produced = FfmpegThumbnailGenerator::new()
            .try_generate(
                &request(
                    &source,
                    &destination,
                    Some(r"Z:\frameshelf-no-such-dir\ffmpeg.exe"),
                ),
                &CancelToken::new(),
            )
            .unwrap();

        assert!(!produced);
        assert!(!destination.exists());
    }

    #[test]
    fn cancelled_token_is_propagated() {
        let workspace = tempdir().unwrap();
        let destination = workspace.path().join("thumb.tmp");
        let cancel = CancelToken::new();
        cancel.cancel();

        let result = FfmpegThumbnailGenerator::new().try_generate(
            &request(&workspace.path().join("clip.mp4"), &destination, None),
            &cancel,
        );

        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(!destination.exists());
    }

    #[test]
    fn generates_jpeg_within_the_480_box_when_ffmpeg_is_available() {
        if !ffmpeg_available() {
            eprintln!("跳过 ffmpeg 缩略图测试：PATH 中没有可用的 ffmpeg");
            return;
        }

        let workspace = tempdir().unwrap();
        let source = workspace.path().join("sample.mp4");
        assert!(
            generate_test_video(&source, 800, 600, 2.0),
            "ffmpeg 应能生成测试视频"
        );
        let destination = workspace.path().join("thumb.tmp");

        let produced = FfmpegThumbnailGenerator::new()
            .try_generate(&request(&source, &destination, None), &CancelToken::new())
            .unwrap();

        assert!(produced);
        let (width, height) = decode_thumbnail_dimensions(&destination);
        assert_eq!((width, height), (480, 360));
        assert!(width <= 480 && height <= 480);
    }

    #[test]
    fn short_video_falls_back_to_seek_zero_when_ffmpeg_is_available() {
        if !ffmpeg_available() {
            eprintln!("跳过 ffmpeg 短片段回退测试：PATH 中没有可用的 ffmpeg");
            return;
        }

        let workspace = tempdir().unwrap();
        let source = workspace.path().join("short.mp4");
        assert!(
            generate_test_video(&source, 320, 240, 0.4),
            "ffmpeg 应能生成短测试视频"
        );
        let destination = workspace.path().join("short.tmp");

        let produced = FfmpegThumbnailGenerator::new()
            .try_generate(&request(&source, &destination, None), &CancelToken::new())
            .unwrap();

        assert!(produced);
        let (width, height) = decode_thumbnail_dimensions(&destination);
        assert_eq!((width, height), (320, 240));
    }

    #[test]
    fn timeout_kills_ffmpeg_and_returns_false_when_ffmpeg_is_available() {
        if !ffmpeg_available() {
            eprintln!("跳过 ffmpeg 超时测试：PATH 中没有可用的 ffmpeg");
            return;
        }

        let workspace = tempdir().unwrap();
        let source = workspace.path().join("sample.mp4");
        assert!(
            generate_test_video(&source, 320, 240, 1.0),
            "ffmpeg 应能生成测试视频"
        );
        let destination = workspace.path().join("timeout.tmp");

        let started = Instant::now();
        let produced = FfmpegThumbnailGenerator::with_timeout(Duration::ZERO)
            .try_generate(&request(&source, &destination, None), &CancelToken::new())
            .unwrap();

        assert!(!produced);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn configured_ffmpeg_path_is_trimmed_and_used() {
        let workspace = tempdir().unwrap();
        let source = workspace.path().join("clip.mp4");
        let destination = workspace.path().join("thumb.tmp");
        // 一个不存在的显式路径：如果被正确采用，会启动失败并返回 false。
        let configured: PathBuf = workspace.path().join("missing-ffmpeg.exe");
        let text = format!("  {}  ", configured.display());

        let produced = FfmpegThumbnailGenerator::new()
            .try_generate(
                &request(&source, &destination, Some(&text)),
                &CancelToken::new(),
            )
            .unwrap();

        assert!(!produced);
    }
}
