//! Windows Shell 缩略图（`IShellItemImageFactory`，专用 STA 线程，RGBA 输出）。
//!
//! # 与旧版一致的处理流程
//!
//! 对应旧版 `Services/ShellThumbnailGenerator.cs`：
//!
//! 1. 先以 `SIIGBF_BIGGERSIZEOK | SIIGBF_THUMBNAILONLY` 请求 480×480 缩略图（只接受真正的缩略图，
//!    绝不返回图标）。
//! 2. 第一步失败时，再以 `SIIGBF_BIGGERSIZEOK`（不限制仅缩略图）重试；若返回的位图是正方形
//!    （Shell 把文件类型图标画在正方形画布上，而真实缩略图保留宽高比），视为图标并放弃。
//! 3. 用 `GetDIBits` 以 top-down 32bpp 读回 BGRA 并转为 RGBA。实测 Shell 返回**直通（非预乘）
//!    alpha**，因此各通道原样保留、不做反预乘；仅当源位图 `<= 24bpp` 或所有像素 alpha 全为 0
//!    时视为不透明（alpha 置 255）。
//! 4. 限制在 480×480 以内且不放大，丢弃 alpha 后以 JPEG 质量 85 写入目标路径（JPEG 不支持 alpha，
//!    与旧版 `JpegBitmapEncoder` 一致）。
//! 5. 调用方最多等待 30 秒；超时返回 `Ok(false)` 且工作线程在发现超时后跳过写文件；调用方取消时
//!    返回 [`Error::Cancelled`]。
//!
//! # 线程模型与 COM 初始化
//!
//! `IShellItemImageFactory::GetImage` 是同步阻塞调用，且 Shell 扩展必须在 STA 线程上使用。
//! 每个请求都在自己的后台 STA 线程（`FrameShelf.ShellThumbnails.STA`）上执行：线程内调用
//! `CoInitializeEx(None, COINIT_APARTMENTTHREADED)`，处理完一个请求后调用 `CoUninitialize` 退出。
//! 调用方通过通道接收结果并轮询取消令牌；超时或取消时只放弃这一个线程（它在 `GetImage`
//! 返回后自行退出，且不会写目标文件），后续请求不会排在一个卡住的线程后面——常驻单线程
//! 队列一旦卡住，会让该资源库的 Shell 缩略图在进程生命周期内全部超时。
//!
//! # 错误语义
//!
//! 无法生成缩略图（路径不存在、Shell 不支持、编码/写入失败、超时等）返回 `Ok(false)`，由上层
//! 缩略图管线继续尝试 libmpv/Skia/占位图；仅当调用方请求取消时返回 [`Error::Cancelled`]。

use std::ffi::c_void;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::traits::{ThumbnailGenerator, ThumbnailRequest};
use frameshelf_core::{Error, Result};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{ExtendedColorType, RgbImage};

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, HGDIOBJ, ReleaseDC,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, IBindCtx,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK,
    SIIGBF_THUMBNAILONLY,
};
use windows::core::PCWSTR;

/// 请求的缩略图包围盒（像素）。
const THUMBNAIL_SIZE: u32 = 480;
/// 输出 JPEG 质量。
const JPEG_QUALITY: u8 = 85;
/// 单个请求的最长等待时间。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// 等待结果时轮询取消令牌与超时的间隔。
const POLL_INTERVAL: Duration = Duration::from_millis(25);
/// 允许同时存在的 Shell STA 工作线程上限（含已超时但卡在 COM 调用的线程）。
const MAX_SHELL_WORKERS: usize = 8;
/// Shell 返回位图的尺寸硬上限。
const MAX_BITMAP_EDGE: u32 = 8192;
/// Shell 返回位图的像素总数上限。
const MAX_BITMAP_PIXELS: u64 = 16 * 1024 * 1024;

static ACTIVE_SHELL_WORKERS: AtomicUsize = AtomicUsize::new(0);

struct WorkerSlot;

impl WorkerSlot {
    fn acquire() -> Option<Self> {
        ACTIVE_SHELL_WORKERS
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
                (count < MAX_SHELL_WORKERS).then_some(count + 1)
            })
            .ok()
            .map(|_| Self)
    }
}

impl Drop for WorkerSlot {
    fn drop(&mut self) {
        ACTIVE_SHELL_WORKERS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// 基于 Windows Shell `IShellItemImageFactory` 的缩略图生成器。
///
/// 每个请求在专用的 STA 线程上执行；`Send + Sync`，可被多个调用线程并发使用。
#[derive(Debug)]
pub struct ShellThumbnailGenerator;

impl Default for ShellThumbnailGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellThumbnailGenerator {
    /// 创建生成器。
    pub fn new() -> Self {
        Self
    }
}

/// 单个缩略图请求。
struct Job {
    request: ThumbnailRequest,
    cancel: CancelToken,
    /// 调用方超时或已放弃时置位，工作线程据此跳过后续阶段（尤其是写目标文件）。
    abandoned: Arc<AtomicBool>,
    /// 调用方等待的截止时间；工作线程也会检查，缩小超时边界上的竞争窗口。
    deadline: Instant,
    /// 结果回传通道。
    reply: Sender<Result<bool>>,
}

impl Job {
    fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    fn is_abandoned(&self) -> bool {
        self.abandoned.load(Ordering::SeqCst) || Instant::now() >= self.deadline
    }
}

impl ThumbnailGenerator for ShellThumbnailGenerator {
    fn name(&self) -> &'static str {
        "shell"
    }

    fn try_generate(&self, request: &ThumbnailRequest, cancel: &CancelToken) -> Result<bool> {
        cancel.check()?;
        // 卡在 COM 调用的超时线程不会退出，必须限制同时存在的 STA 工作线程总数。
        let Some(slot) = WorkerSlot::acquire() else {
            return Ok(false);
        };

        let abandoned = Arc::new(AtomicBool::new(false));
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        let (reply_sender, reply_receiver) = mpsc::channel();
        let job = Job {
            request: request.clone(),
            cancel: cancel.clone(),
            abandoned: Arc::clone(&abandoned),
            deadline,
            reply: reply_sender,
        };

        // 每个请求一个专用 STA 线程：`GetImage` 阻塞时只会卡住这一个请求的线程；调用方
        // 超时或取消后直接放弃它，后续请求照常得到新的线程。
        if thread::Builder::new()
            .name("FrameShelf.ShellThumbnails.STA".to_string())
            .spawn(move || worker_main(job, slot))
            .is_err()
        {
            return Ok(false);
        }

        loop {
            if cancel.is_cancelled() {
                abandoned.store(true, Ordering::SeqCst);
                return Err(Error::Cancelled);
            }

            let now = Instant::now();
            if now >= deadline {
                abandoned.store(true, Ordering::SeqCst);
                // 旧版：超时走 linked cancellation token 的 OperationCanceledException 分支，
                // 调用方取消抛异常；这里超时按“无法生成”处理，返回 false。
                return Ok(false);
            }

            let wait = (deadline - now).min(POLL_INTERVAL);
            match reply_receiver.recv_timeout(wait) {
                Ok(result) => {
                    if cancel.is_cancelled() {
                        return Err(Error::Cancelled);
                    }
                    return result;
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Ok(false),
            }
        }
    }
}

/// 单个请求专用的 STA 线程入口：处理一个请求后退出。
fn worker_main(job: Job, _slot: WorkerSlot) {
    // SAFETY: 当前是专用后台线程，在进入任何 Shell/COM 调用前显式初始化 STA。
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let initialized = init.is_ok();

    let result = if initialized {
        process_job(&job)
    } else {
        Ok(false)
    };
    // 调用方可能已超时或取消并丢弃了接收端；发送失败无妨。
    let _ = job.reply.send(result);

    if initialized {
        // SAFETY: 与成功的 `CoInitializeEx`（含 S_FALSE）配对，且在同一线程内。
        unsafe { CoUninitialize() };
    }
}

/// 在 STA 线程上处理一个请求。
fn process_job(job: &Job) -> Result<bool> {
    if job.is_cancelled() {
        return Err(Error::Cancelled);
    }
    if job.is_abandoned() {
        return Ok(false);
    }

    let Some(wide_path) = source_path_wide(&job.request.source_path) else {
        return Ok(false);
    };

    // SAFETY: 当前线程已处于 STA；`wide_path` 是以 NUL 结尾的 UTF-16 缓冲区且在调用期间存活。
    let factory: IShellItemImageFactory =
        match unsafe { SHCreateItemFromParsingName(PCWSTR(wide_path.as_ptr()), None::<&IBindCtx>) }
        {
            Ok(factory) => factory,
            Err(_) => return Ok(false),
        };

    // 第一遍：只用 Shell 缩略图缓存/缩略图提取器，绝不返回图标。
    let request_size = SIZE {
        cx: THUMBNAIL_SIZE as i32,
        cy: THUMBNAIL_SIZE as i32,
    };
    let first_flags = SIIGBF(SIIGBF_BIGGERSIZEOK.0 | SIIGBF_THUMBNAILONLY.0);
    let first = get_image(&factory, request_size, first_flags);

    let (bitmap, from_fallback) = match first {
        Some(bitmap) => (bitmap, false),
        None => {
            if job.is_cancelled() {
                return Err(Error::Cancelled);
            }
            if job.is_abandoned() {
                return Ok(false);
            }

            // 第二遍：允许 Shell 用已安装的处理程序提取缩略图；正方形结果随后会被当成图标排除。
            let second_flags = SIIGBF_BIGGERSIZEOK;
            match get_image(&factory, request_size, second_flags) {
                Some(bitmap) => (bitmap, true),
                None => return Ok(false),
            }
        }
    };

    // 从这里开始无论成功失败都会通过 guard 释放 HBITMAP。
    let bitmap = BitmapGuard(bitmap);

    if job.is_cancelled() {
        return Err(Error::Cancelled);
    }
    if job.is_abandoned() {
        return Ok(false);
    }

    // `bitmap.0` 是 GetImage 返回的有效 HBITMAP，guard 保证在读取完成前不会被释放。
    let decoded = match read_hbitmap_rgba(bitmap.0) {
        Ok(decoded) => decoded,
        Err(_) => return Ok(false),
    };

    // 旧版 `IsIcon`：未使用 THUMBNAILONLY 提取出的正方形位图视为文件类型图标并放弃。
    if from_fallback && decoded.width == decoded.height {
        return Ok(false);
    }

    if job.is_cancelled() {
        return Err(Error::Cancelled);
    }
    if job.is_abandoned() {
        return Ok(false);
    }

    let Some(jpeg) = encode_jpeg(&decoded) else {
        return Ok(false);
    };

    // 写文件前最后检查一次：调用方已放弃/超时/取消时绝不落盘。
    if job.is_cancelled() {
        return Err(Error::Cancelled);
    }
    if job.is_abandoned() {
        return Ok(false);
    }

    match std::fs::write(&job.request.destination_path, &jpeg) {
        Ok(()) => Ok(true),
        Err(_) => Ok(false),
    }
}

/// 请求 `GetImage` 并把失败或空句柄统一视为“没有可用位图”。
fn get_image(factory: &IShellItemImageFactory, size: SIZE, flags: SIIGBF) -> Option<HBITMAP> {
    // SAFETY: `factory` 是当前 STA 线程上创建的有效接口指针；`GetImage` 返回的 HBITMAP 由调用方
    // 负责用 `DeleteObject` 释放。
    let result = unsafe { factory.GetImage(size, flags) };
    match result {
        Ok(bitmap) if !bitmap.0.is_null() => Some(bitmap),
        _ => None,
    }
}

/// 目标路径包含 NUL 时无法交给 Shell，返回 `None`。
fn source_path_wide(path: &Path) -> Option<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return None;
    }
    wide.push(0);
    Some(wide)
}

/// `HBITMAP` 的 RAII 守卫，保证所有路径都会调用 `DeleteObject`。
struct BitmapGuard(HBITMAP);

impl Drop for BitmapGuard {
    fn drop(&mut self) {
        // SAFETY: `self.0` 是 `GetImage` 成功返回且尚未释放的位图句柄。
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.0.0));
        }
    }
}

/// 读回的 RGBA 位图。
struct DecodedBitmap {
    width: u32,
    height: u32,
    /// 直通 alpha 的 RGBA，行序为 top-down。
    rgba: Vec<u8>,
}

/// 把 `HBITMAP` 读回为直通 alpha 的 RGBA 像素。
///
/// 使用 `GetObjectW` 获取真实尺寸，再通过 `GetDIBits` 请求 top-down 32bpp BGRA（`biHeight` 为负），
/// 兼容 DDB 与 DIB section。逐像素交换 B/R 得到 RGBA；不进行反预乘。
fn read_hbitmap_rgba(bitmap: HBITMAP) -> std::result::Result<DecodedBitmap, String> {
    let mut bm = BITMAP::default();
    // SAFETY: `bm` 是有效的可写 BITMAP 结构；`bitmap` 是调用者提供的有效 HBITMAP。
    let got = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut BITMAP as *mut c_void),
        )
    };
    if got == 0 {
        return Err(format!(
            "GetObjectW 失败：{}",
            std::io::Error::last_os_error()
        ));
    }
    if bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        return Err(format!("HBITMAP 尺寸无效：{}x{}", bm.bmWidth, bm.bmHeight));
    }
    let width = bm.bmWidth as u32;
    let height = bm.bmHeight as u32;
    let pixels = u64::from(width) * u64::from(height);
    if width > MAX_BITMAP_EDGE || height > MAX_BITMAP_EDGE || pixels > MAX_BITMAP_PIXELS {
        return Err(format!("HBITMAP 过大：{width}x{height}（{pixels} 像素）"));
    }
    let byte_len = usize::try_from(pixels)
        .ok()
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "HBITMAP 缓冲大小溢出".to_string())?;

    // 请求 top-down 32bpp BGRA 副本：负的 biHeight 直接得到顶行在前的扫描线。
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bm.bmWidth,
            biHeight: -bm.bmHeight,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: width * height * 4,
            ..Default::default()
        },
        ..Default::default()
    };

    // SAFETY: `GetDC(None)` 获取屏幕 DC，使用后与 `ReleaseDC` 配对；返回空时直接报错。
    let hdc = unsafe { GetDC(None) };
    if hdc.0.is_null() {
        return Err(format!("GetDC 失败：{}", std::io::Error::last_os_error()));
    }

    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(byte_len)
        .map_err(|error| format!("HBITMAP 缓冲分配失败：{error}"))?;
    buffer.resize(byte_len, 0);
    // SAFETY: `hdc` 有效，`bitmap` 有效，`buffer` 足够容纳 width*height*4 字节，`bmi` 描述匹配的
    // 32bpp top-down 格式。
    let scanlines = unsafe {
        GetDIBits(
            hdc,
            bitmap,
            0,
            height,
            Some(buffer.as_mut_ptr() as *mut c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    // SAFETY: `hdc` 来自上面的 `GetDC(None)`，此处只释放一次。
    unsafe { ReleaseDC(None, hdc) };

    if scanlines == 0 {
        return Err(format!(
            "GetDIBits 失败：{}",
            std::io::Error::last_os_error()
        ));
    }
    if scanlines as u32 != height {
        return Err(format!("GetDIBits 只读取了 {scanlines}/{height} 行"));
    }

    let source_bpp = bm.bmBitsPixel;
    let pixel_count = (width as usize) * (height as usize);
    let all_alpha_zero = buffer.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0);

    // 防御分支：源位图 <= 24bpp 或所有像素 alpha 全为 0 时视为完全不透明。
    // 其余情况原样保留 alpha（实测 Shell 返回直通 alpha，绝不能反预乘）。
    if source_bpp <= 24 || all_alpha_zero {
        for pixel in buffer.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
    }
    debug_assert_eq!(buffer.len(), pixel_count * 4);

    // BGRA -> RGBA。
    for pixel in buffer.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }

    Ok(DecodedBitmap {
        width,
        height,
        rgba: buffer,
    })
}

/// 限制尺寸（不放大）、丢弃 alpha 并以 JPEG 质量 85 编码。
fn encode_jpeg(decoded: &DecodedBitmap) -> Option<Vec<u8>> {
    let (width, height) = (decoded.width, decoded.height);
    if width == 0 || height == 0 {
        return None;
    }
    if decoded.rgba.len() != (width as usize) * (height as usize) * 4 {
        return None;
    }

    // JPEG 不支持 alpha：与旧版 JpegBitmapEncoder 一样直接丢弃 alpha 通道，不做白底合成。
    let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
    for pixel in decoded.rgba.as_chunks::<4>().0 {
        rgb.extend_from_slice(&pixel[..3]);
    }
    let rgb_image = RgbImage::from_raw(width, height, rgb)?;

    // 超过 480×480 时按比例缩小；较小的缩略图保持原尺寸，永不放大。
    let image = if width > THUMBNAIL_SIZE || height > THUMBNAIL_SIZE {
        let scale =
            (THUMBNAIL_SIZE as f64 / width as f64).min(THUMBNAIL_SIZE as f64 / height as f64);
        let scaled_width = ((width as f64 * scale).round() as u32).clamp(1, THUMBNAIL_SIZE);
        let scaled_height = ((height as f64 * scale).round() as u32).clamp(1, THUMBNAIL_SIZE);
        imageops::resize(
            &rgb_image,
            scaled_width,
            scaled_height,
            FilterType::Lanczos3,
        )
    } else {
        rgb_image
    };

    let mut bytes = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY);
    encoder
        .encode(
            image.as_raw(),
            image.width(),
            image.height(),
            ExtendedColorType::Rgb8,
        )
        .ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::ShellThumbnailGenerator;
    use frameshelf_core::Error;
    use frameshelf_core::cancel::CancelToken;
    use frameshelf_core::models::MediaKind;
    use frameshelf_core::traits::{ThumbnailGenerator, ThumbnailRequest};
    use image::RgbImage;
    use image::codecs::jpeg::JpegEncoder;
    use std::fs;
    use std::path::{Path, PathBuf};

    /// 用 `image` 生成一张临时 JPEG。
    fn write_test_jpeg(path: &Path, width: u32, height: u32) {
        let image = RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([
                ((x * 255) / width.max(1)) as u8,
                ((y * 255) / height.max(1)) as u8,
                128,
            ])
        });
        let file = fs::File::create(path).expect("create test jpeg");
        let mut encoder = JpegEncoder::new_with_quality(file, 90);
        encoder.encode_image(&image).expect("encode test jpeg");
    }

    fn request(source: PathBuf, destination: PathBuf, kind: MediaKind) -> ThumbnailRequest {
        ThumbnailRequest {
            source_path: source,
            destination_path: destination,
            kind,
        }
    }

    /// 断言输出是有效 JPEG 且位于 480×480 框内。
    fn assert_valid_jpeg_within_bounds(path: &Path) -> (u32, u32) {
        let bytes = fs::read(path).expect("read generated thumbnail");
        assert!(
            bytes.len() > 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF,
            "output should be a JPEG (magic {bytes:?})"
        );
        let image = image::load_from_memory(&bytes).expect("decode generated JPEG");
        let (width, height) = (image.width(), image.height());
        assert!(width > 0 && height > 0, "invalid thumbnail dimensions");
        assert!(
            width <= 480 && height <= 480,
            "thumbnail too large: {width}x{height}"
        );
        (width, height)
    }

    #[test]
    fn generates_jpeg_thumbnail_for_image_and_limits_size() {
        let dir = tempfile::tempdir().expect("create temp dir");
        // 非 ASCII 文件名同时验证宽字符路径。
        let source = dir.path().join("测试 图片.jpg");
        write_test_jpeg(&source, 1600, 900);
        let destination = dir.path().join("输出 缩略图.jpg");

        let generator = ShellThumbnailGenerator::new();
        let cancel = CancelToken::new();
        let generated = generator
            .try_generate(
                &request(source, destination.clone(), MediaKind::Image),
                &cancel,
            )
            .expect("shell thumbnail call should not fail");

        assert!(generated, "Shell should generate a thumbnail for the JPEG");
        let (width, height) = assert_valid_jpeg_within_bounds(&destination);
        // 宽高比保持为 16:9，且确实缩放到 480 框内。
        assert!(
            width > height,
            "expected landscape thumbnail, got {width}x{height}"
        );
        assert!(
            width == 480 && height == 270,
            "expected 480x270, got {width}x{height}"
        );
    }

    #[test]
    fn does_not_upscale_small_image() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let source = dir.path().join("small.jpg");
        write_test_jpeg(&source, 320, 180);
        let destination = dir.path().join("small-thumb.jpg");

        let generator = ShellThumbnailGenerator::new();
        let cancel = CancelToken::new();
        let generated = generator
            .try_generate(
                &request(source, destination.clone(), MediaKind::Image),
                &cancel,
            )
            .expect("shell thumbnail call should not fail");

        assert!(
            generated,
            "Shell should generate a thumbnail for the small JPEG"
        );
        let (width, height) = assert_valid_jpeg_within_bounds(&destination);
        assert!(
            width <= 320 && height <= 180,
            "thumbnail must not be upscaled: {width}x{height}"
        );
    }

    #[test]
    fn generates_jpeg_thumbnail_for_video_asset() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let source = dir.path().join("测试 视频.mp4");

        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests")
            .join("fixtures")
            .join("legacy-library")
            .join("视频")
            .join("clip.mp4");
        if !fixture.is_file() {
            eprintln!("跳过视频缩略图测试：缺少测试夹具 {}", fixture.display());
            return;
        }
        fs::copy(&fixture, &source).expect("copy video fixture");

        let destination = dir.path().join("video-thumb.jpg");
        let generator = ShellThumbnailGenerator::new();
        let cancel = CancelToken::new();
        let generated = generator
            .try_generate(
                &request(source, destination.clone(), MediaKind::Video),
                &cancel,
            )
            .expect("shell thumbnail call should not fail");

        assert!(
            generated,
            "Shell should generate a thumbnail for the MP4 video"
        );
        let (width, height) = assert_valid_jpeg_within_bounds(&destination);
        assert!(
            width > height,
            "expected landscape video thumbnail, got {width}x{height}"
        );
    }

    #[test]
    fn missing_source_returns_false_without_creating_destination() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let source = dir.path().join("missing.jpg");
        let destination = dir.path().join("thumb.jpg");

        let generator = ShellThumbnailGenerator::new();
        let cancel = CancelToken::new();
        let generated = generator
            .try_generate(
                &request(source, destination.clone(), MediaKind::Image),
                &cancel,
            )
            .expect("missing source should map to Ok(false)");

        assert!(!generated);
        assert!(!destination.exists());
    }

    #[test]
    fn plain_text_file_returns_false() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let source = dir.path().join("plain.txt");
        fs::write(&source, b"not a media file").expect("write text file");
        let destination = dir.path().join("text-thumb.jpg");

        let generator = ShellThumbnailGenerator::new();
        let cancel = CancelToken::new();
        let generated = generator
            .try_generate(
                &request(source, destination.clone(), MediaKind::Image),
                &cancel,
            )
            .expect("unthumbnailable file should map to Ok(false)");

        assert!(!generated);
        assert!(!destination.exists());
    }

    #[test]
    fn cancelled_token_returns_cancelled() {
        let dir = tempfile::tempdir().expect("create temp dir");
        let source = dir.path().join("image.jpg");
        write_test_jpeg(&source, 320, 180);
        let destination = dir.path().join("cancelled-thumb.jpg");

        let generator = ShellThumbnailGenerator::new();
        let cancel = CancelToken::new();
        cancel.cancel();

        let error = generator
            .try_generate(
                &request(source, destination.clone(), MediaKind::Image),
                &cancel,
            )
            .expect_err("cancelled call should return Err(Cancelled)");

        assert!(
            matches!(error, Error::Cancelled),
            "unexpected error: {error}"
        );
        assert!(!destination.exists());
    }

    #[test]
    fn generator_name_is_stable() {
        let generator = ShellThumbnailGenerator::new();
        assert_eq!(generator.name(), "shell");
    }
}
