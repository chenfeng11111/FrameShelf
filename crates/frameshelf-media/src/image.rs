//! 静态图缩略图生成（Skia），以及图片编解码器的公共辅助函数。
//!
//! [`SkiaImageThumbnailGenerator`] 对应旧版 `Services/SkiaImageThumbnailGenerator.cs`：
//! 解码图片后按 480×480 的方框等比缩放（不放大），绘制在白底不透明画布上，最后以
//! JPEG（质量 85）写入目标路径。
//!
//! # 线程与错误
//!
//! 生成器本身不持有可变状态，可跨线程共享（`Send + Sync`）；所有解码与编码都在调用线程
//! 上同步执行。解码前后与写入前检查 [`CancelToken`]，已取消时返回 [`Error::Cancelled`]；
//! 文件读不到、不是可解码图片、编码或写入失败都视为“无法生成”，返回 `Ok(false)`，
//! 与旧版捕获所有非取消异常并返回 `false` 的行为一致。

use std::io::Read;
use std::path::Path;

use frameshelf_core::traits::{ThumbnailGenerator, ThumbnailRequest};
use frameshelf_core::{CancelToken, Result};
use skia_safe::codec::codec_animation::DisposalMethod;
use skia_safe::codec::codecs::Decoder;
use skia_safe::codec::{
    Codec, FrameInfo, NO_FRAME, Options as CodecOptions, Result as CodecResult, SelectionPolicy,
    bmp_decoder, gif_decoder, ico_decoder, jpeg_decoder, png_decoder, wbmp_decoder,
};
use skia_safe::{
    AlphaType, Color, ColorType, Data, EncodedImageFormat, EncodedOrigin, FilterMode, Image,
    ImageInfo, MipmapMode, Paint, Rect, SamplingOptions, images, surfaces,
};

/// 缩略图方框边长（像素）。
const THUMBNAIL_SIZE: i32 = 480;

/// JPEG 编码质量（与旧版一致）。
const JPEG_QUALITY: u32 = 85;

/// 采样尺寸上限（2 的幂）；也能拦住那些从不缩小的编解码器。
const MAX_SAMPLE_SIZE: u32 = 64;

// ── 源尺寸与内存硬上限 ──────────────────────────────────────────────────────
//
// 畸形或恶意的图片可以让按源尺寸分配的缓冲达到数 GB；`compute_byte_size` 溢出时还会
// 返回 `usize::MAX`，`vec![0u8; usize::MAX]` 会直接 abort 整个进程。以下上限保证任何
// 输入在分配内存之前就被拒绝。

/// 源图文件大小上限（256 MiB）。
pub const MAX_SOURCE_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// 源图长边上限（像素）。
pub const MAX_SOURCE_EDGE: i32 = 8192;
/// 源图像素总数上限（64 MP，对应 256 MiB 的 RGBA 缓冲）。
pub const MAX_SOURCE_PIXELS: u64 = 64 * 1024 * 1024;
/// 动图源像素总数上限（16 MP）；实际解码时还会按工作缓冲预算
/// [`ANIMATION_WORKING_BUDGET_BYTES`] 进一步收紧。
pub const MAX_ANIMATION_SOURCE_PIXELS: u64 = 16 * 1024 * 1024;
/// 动图逐帧合成工作缓冲总预算（128 MiB）：canvas、work、restore_previous、缩放副本
/// 以及缩放时的临时拷贝共按 5 份源尺寸计算，全部分配前校验，保证峰值内存有硬上限。
const ANIMATION_WORKING_BUDGET_BYTES: usize = 128 * 1024 * 1024;
const ANIMATION_WORKING_BUFFER_COPIES: usize = 5;
/// 单个解码缓冲的字节上限（256 MiB）。
const MAX_DECODE_BUFFER_BYTES: usize = 256 * 1024 * 1024;

/// 源尺寸是否在硬上限之内。
fn source_dimensions_allowed(width: i32, height: i32, max_pixels: u64) -> bool {
    if width <= 0 || height <= 0 || width > MAX_SOURCE_EDGE || height > MAX_SOURCE_EDGE {
        return false;
    }
    u64::from(width as u32) * u64::from(height as u32) <= max_pixels
}

/// 读取源文件字节，超过大小上限或已取消时返回 `None`。
fn read_source_bytes(path: &Path, cancel: &CancelToken) -> Option<Vec<u8>> {
    cancel.check().ok()?;
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_SOURCE_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_SOURCE_FILE_BYTES {
        return None;
    }
    cancel.check().ok()?;
    Some(bytes)
}

/// 分配零填充缓冲；超过上限或内存不足时返回 `None`（绝不 abort）。
fn checked_buffer(len: usize) -> Option<Vec<u8>> {
    if len == 0 || len > MAX_DECODE_BUFFER_BYTES {
        return None;
    }
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(len).ok()?;
    buffer.resize(len, 0);
    Some(buffer)
}

/// 按 `ImageInfo` 计算缓冲大小并分配；溢出（`usize::MAX`）或超限时返回 `None`。
fn checked_info_buffer(info: &ImageInfo, row_bytes: usize) -> Option<Vec<u8>> {
    let byte_size = info.compute_byte_size(row_bytes);
    if byte_size == usize::MAX {
        return None;
    }
    checked_buffer(byte_size)
}

/// 默认 Skia 预编译库包含的解码器列表（PNG / GIF / JPEG / BMP / WBMP / ICO）。
///
/// 注意：当前 `skia-safe` 预编译二进制不含 WebP 解码器。
pub(crate) fn image_decoders() -> Vec<Decoder> {
    vec![
        png_decoder::decoder(),
        gif_decoder::decoder(),
        jpeg_decoder::decoder(),
        bmp_decoder::decoder(),
        wbmp_decoder::decoder(),
        ico_decoder::decoder(),
    ]
}

/// 从内存中的完整文件内容打开 Skia 解码器。
///
/// 使用 `Codec::from_data_with_decoders` 而不是 `from_stream`：spike 实测
/// `skia-safe 0.159` 的流适配器无法正确解析动态 GIF 的帧元数据，整文件数据版本没有该问题。
/// 文件字节通过 `Data::new_with_owner` 移交给 Skia，只产生一次读取，没有额外拷贝。
/// 超过 [`MAX_SOURCE_FILE_BYTES`] 的文件直接返回 `None`。
pub(crate) fn open_codec_from_path(path: &Path) -> Option<Codec<'static>> {
    let bytes = read_source_bytes(path, &CancelToken::new())?;
    let data = Data::new_with_owner(bytes);
    let decoders = image_decoders();
    Codec::from_data_with_decoders(data, &decoders)
}

/// 只解析图片编码头并返回宽高（不解码像素），失败返回 `None`。
///
/// MediaInfo 对静态图片不提供 Video 流，旧版元数据服务因此在缺少宽高时回退到
/// `SKCodec.Create` 读取尺寸；这里优先用流式解码器（只读文件头，不把整文件读入内存），
/// 失败时再回退到整文件解码器（同样受文件大小上限约束）。
pub(crate) fn read_image_dimensions(path: &Path) -> Option<(i32, i32)> {
    let mut file = std::fs::File::open(path).ok()?;
    let decoders = image_decoders();
    if let Ok(codec) = Codec::from_stream(&mut file, &decoders, SelectionPolicy::PreferStillImage) {
        let info = codec.info();
        let (width, height) = (info.width(), info.height());
        if width > 0 && height > 0 {
            return Some((width, height));
        }
    }

    let codec = open_codec_from_path(path)?;
    let info = codec.info();
    let (width, height) = (info.width(), info.height());
    (width > 0 && height > 0).then_some((width, height))
}

/// 使用 Skia 把图片文件缩放到 480×480 方框内并编码为 JPEG 缩略图。
///
/// 解码与绘制是同步阻塞的 CPU 操作，应由调用方放在后台线程执行。实例无内部可变状态，
/// 可跨线程共享；取消通过 [`CancelToken`] 在关键步骤之间协作检查。
/// Decoded RGBA bitmap delivered to the UI layer.
#[derive(Debug, Clone)]
pub struct DecodedRgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decode an image file (or cached JPEG thumbnail) into straight-alpha RGBA,
/// scaled down to fit `max_long_side` without upscaling. EXIF orientation is
/// applied so the returned pixels are upright.
///
/// 源文件大小、源尺寸与解码缓冲都受硬上限约束（见 [`MAX_SOURCE_FILE_BYTES`]、
/// [`MAX_SOURCE_EDGE`]、[`MAX_SOURCE_PIXELS`]），超限时返回 `None` 而不是分配内存。
pub fn decode_image_rgba(path: &Path, max_long_side: u32) -> Option<DecodedRgba> {
    decode_image_rgba_with_cancel(path, max_long_side, &CancelToken::new())
}

/// [`decode_image_rgba`] 的可取消版本。
pub fn decode_image_rgba_with_cancel(
    path: &Path,
    max_long_side: u32,
    cancel: &CancelToken,
) -> Option<DecodedRgba> {
    if max_long_side == 0 {
        return None;
    }
    let bytes = read_source_bytes(path, cancel)?;
    let data = Data::new_with_owner(bytes);
    let decoders = image_decoders();
    let mut codec = Codec::from_data_with_decoders(data, &decoders)?;
    let origin = codec.origin();
    let info = codec.info();
    let source_width = info.width();
    let source_height = info.height();
    if !source_dimensions_allowed(source_width, source_height, MAX_SOURCE_PIXELS) {
        return None;
    }
    cancel.check().ok()?;
    let max_side = max_long_side.min(MAX_SOURCE_EDGE as u32) as f32;
    let scale = (max_side / source_width as f32)
        .min(max_side / source_height as f32)
        .min(1.0);
    let target_width = ((source_width as f32 * scale).round() as i32).max(1);
    let target_height = ((source_height as f32 * scale).round() as i32).max(1);

    // Decode the source at a sample factor when supported.
    let mut sample = 1u32;
    while sample < MAX_SAMPLE_SIZE {
        let next = sample * 2;
        let scaled = codec.get_scaled_dimensions(1.0 / next as f32);
        if (scaled.width < source_width || scaled.height < source_height)
            && scaled.width >= target_width
            && scaled.height >= target_height
        {
            sample = next;
        } else {
            break;
        }
    }
    let scaled = codec.get_scaled_dimensions(1.0 / sample as f32);
    let decode_width = scaled.width.max(1);
    let decode_height = scaled.height.max(1);
    let decode_info = ImageInfo::new(
        (decode_width, decode_height),
        ColorType::RGBA8888,
        AlphaType::Unpremul,
        None,
    );
    let row_bytes = decode_info.min_row_bytes();
    let mut pixels = checked_info_buffer(&decode_info, row_bytes)?;
    let decoded = codec.get_pixels_with_options(&decode_info, &mut pixels, row_bytes, None);
    if !matches!(decoded, CodecResult::Success | CodecResult::IncompleteInput) {
        return None;
    }
    cancel.check().ok()?;
    let source_image =
        images::raster_from_data(&decode_info, Data::new_with_owner(pixels), row_bytes)?;

    let target_info = ImageInfo::new(
        (target_width, target_height),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    let mut surface = surfaces::raster(&target_info, None, None)?;
    {
        let canvas = surface.canvas();
        canvas.clear(Color::WHITE);
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        let sampling = SamplingOptions::from(FilterMode::Linear);
        canvas.draw_image_rect_with_sampling_options(
            &source_image,
            None,
            Rect::from_wh(target_width as f32, target_height as f32),
            sampling,
            &paint,
        );
    }
    let row_bytes = target_width as usize * 4;
    let mut rgba = checked_buffer(row_bytes.checked_mul(target_height as usize)?)?;
    if !surface.read_pixels(&target_info, &mut rgba, row_bytes, (0, 0)) {
        return None;
    }
    unpremultiply(&mut rgba);
    Some(apply_orientation(
        &rgba,
        target_width as usize,
        target_height as usize,
        origin,
    ))
}

/// Limits and timing rules matching legacy `AnimatedImageLoader` /
/// `AnimatedImage`.
pub const MAX_ANIMATION_FRAMES: usize = 300;
pub const ANIMATION_MEMORY_BUDGET: usize = 256 * 1024 * 1024;
pub const MAX_ANIMATION_EDGE: usize = 2048;
pub const MINIMUM_FRAME_MS: i32 = 20;
pub const SHORT_FRAME_MS: i32 = 100;
pub const MAXIMUM_FRAME_MS: i32 = 60_000;
const BYTES_PER_PIXEL: usize = 4;
const MINIMUM_SCALE: f64 = 0.02;

/// A fully decoded animation: composite frames are upright, straight-alpha
/// RGBA8, already scaled to honour the 300-frame / 256 MB / 2048-edge limits.
#[derive(Debug, Clone)]
pub struct DecodedAnimation {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<DecodedRgba>,
    /// Normalized per-frame delay (ms).
    pub durations_ms: Vec<u32>,
    /// `None` means infinite; `Some(n)` is total play count (GIF repeat + 1).
    pub play_count: Option<u32>,
    pub cycle_ms: u64,
    pub total_frames_on_disk: usize,
    pub truncated: bool,
}

impl DecodedAnimation {
    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }
}

pub fn normalize_frame_duration(ms: i32) -> i32 {
    if ms < MINIMUM_FRAME_MS {
        SHORT_FRAME_MS
    } else {
        ms.min(MAXIMUM_FRAME_MS)
    }
}

/// Skia's premultiplied RGBA -> straight (unpremultiplied) RGBA, in place.
fn unpremultiply(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            for c in &mut px[..3] {
                *c = (((u32::from(*c) * 255) + a / 2) / a).min(255) as u8;
            }
        }
    }
}

/// Apply EXIF / Skia origin so the returned pixels are upright.
pub fn apply_orientation(
    pixels: &[u8],
    width: usize,
    height: usize,
    origin: EncodedOrigin,
) -> DecodedRgba {
    if origin == EncodedOrigin::TopLeft {
        return DecodedRgba {
            width: width as u32,
            height: height as u32,
            rgba: pixels.to_vec(),
        };
    }
    let swaps = origin.swaps_width_height();
    let (dst_w, dst_h) = if swaps {
        (height, width)
    } else {
        (width, height)
    };
    let mut out = vec![0u8; dst_w * dst_h * 4];
    for y in 0..height {
        for x in 0..width {
            let (xd, yd) = match origin {
                EncodedOrigin::TopLeft => (x, y),
                EncodedOrigin::TopRight => (width - 1 - x, y),
                EncodedOrigin::BottomRight => (width - 1 - x, height - 1 - y),
                EncodedOrigin::BottomLeft => (x, height - 1 - y),
                EncodedOrigin::LeftTop => (y, x),
                EncodedOrigin::RightTop => (height - 1 - y, x),
                EncodedOrigin::RightBottom => (height - 1 - y, width - 1 - x),
                EncodedOrigin::LeftBottom => (y, width - 1 - x),
            };
            let src = (y * width + x) * 4;
            let dst = (yd * dst_w + xd) * 4;
            out[dst..dst + 4].copy_from_slice(&pixels[src..src + 4]);
        }
    }
    DecodedRgba {
        width: dst_w as u32,
        height: dst_h as u32,
        rgba: out,
    }
}

fn scale_premul(
    pixels: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> Option<Vec<u8>> {
    if src_w == dst_w && src_h == dst_h {
        return Some(pixels.to_vec());
    }
    let src_info = ImageInfo::new(
        (src_w as i32, src_h as i32),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    let image =
        images::raster_from_data(&src_info, Data::new_with_owner(pixels.to_vec()), src_w * 4)?;
    let dst_info = ImageInfo::new(
        (dst_w as i32, dst_h as i32),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    let mut out = checked_buffer(dst_w.checked_mul(dst_h)?.checked_mul(4)?)?;
    {
        let mut surface = surfaces::wrap_pixels(&dst_info, &mut out, None, None)?;
        let canvas = surface.canvas();
        canvas.clear(Color::TRANSPARENT);
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::None);
        canvas.draw_image_rect_with_sampling_options(
            &image,
            None,
            Rect::from_wh(dst_w as f32, dst_h as f32),
            sampling,
            &paint,
        );
    }
    Some(out)
}

fn animation_target_size(
    width: usize,
    height: usize,
    max_edge: usize,
    frame_count: usize,
) -> (usize, usize, f64) {
    let max_pixels = max_edge.clamp(1, MAX_ANIMATION_EDGE);
    let mut scale = (max_pixels as f64 / width.max(height) as f64).min(1.0);
    let budget_pixels = ANIMATION_MEMORY_BUDGET as f64 / BYTES_PER_PIXEL as f64;
    loop {
        let tw = ((width as f64 * scale).round() as usize).max(1);
        let th = ((height as f64 * scale).round() as usize).max(1);
        if scale > MINIMUM_SCALE && (tw as f64) * (th as f64) * (frame_count as f64) > budget_pixels
        {
            scale *= 0.75;
        } else {
            return (tw, th, scale);
        }
    }
}

fn clear_rect(buffer: &mut [u8], width: usize, height: usize, rect: (i32, i32, i32, i32)) {
    let (l, t, r, b) = rect;
    let x0 = l.clamp(0, width as i32) as usize;
    let y0 = t.clamp(0, height as i32) as usize;
    let x1 = r.clamp(0, width as i32) as usize;
    let y1 = b.clamp(0, height as i32) as usize;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    for y in y0..y1 {
        let start = (y * width + x0) * 4;
        let end = (y * width + x1) * 4;
        buffer[start..end].fill(0);
    }
}

fn rect_tuple(fi: &FrameInfo) -> (i32, i32, i32, i32) {
    (fi.rect.left, fi.rect.top, fi.rect.right, fi.rect.bottom)
}

fn choose_prior_frame(i: usize, infos: &[FrameInfo]) -> Option<usize> {
    if i == 0 {
        return None;
    }
    let required = infos[i].required_frame;
    let lower = if required == NO_FRAME {
        0usize
    } else if required < 0 {
        return None;
    } else {
        required as usize
    };
    if lower >= i {
        return None;
    }
    (lower..i)
        .rev()
        .find(|&j| infos[j].disposal_method != DisposalMethod::RestorePrevious)
}

/// Decode an animated image (GIF, animated PNG, etc. depending on the decoders
/// available in Skia) using explicit disposal composition, matching legacy
/// `AnimatedImageLoader`. Returns `None` when the file cannot be decoded or
/// has no frames. The long edge is capped at 2048, frames at 300 and total
/// decoded RGBA memory at 256 MiB; the source itself is capped at
/// [`MAX_SOURCE_FILE_BYTES`] / [`MAX_SOURCE_EDGE`] / [`MAX_ANIMATION_SOURCE_PIXELS`]
/// so the full-size compositing buffers stay within 256 MiB as well.
pub fn decode_animated_rgba(path: &Path, max_long_side: u32) -> Option<DecodedAnimation> {
    decode_animated_rgba_with_cancel(path, max_long_side, &CancelToken::new())
}

/// [`decode_animated_rgba`] 的可取消版本。
pub fn decode_animated_rgba_with_cancel(
    path: &Path,
    max_long_side: u32,
    cancel: &CancelToken,
) -> Option<DecodedAnimation> {
    if max_long_side == 0 {
        return None;
    }
    let bytes = read_source_bytes(path, cancel)?;
    let data = Data::new_with_owner(bytes);
    let decoders = image_decoders();
    let mut codec = Codec::from_data_with_decoders(data, &decoders)?;
    let origin = codec.origin();
    let info = codec.info();
    let src_w = info.width().max(0) as usize;
    let src_h = info.height().max(0) as usize;
    if !source_dimensions_allowed(info.width(), info.height(), MAX_ANIMATION_SOURCE_PIXELS) {
        return None;
    }
    let total_frames_on_disk = codec.get_frame_count();
    if total_frames_on_disk == 0 {
        return None;
    }
    let repetition_count = codec.get_repetition_count();
    // 只读取会保留的帧的元数据：一个声明了上百万帧的 GIF 不应分配上百万个 FrameInfo。
    let wanted_frames = total_frames_on_disk.min(MAX_ANIMATION_FRAMES);
    let all_infos: Vec<FrameInfo> = (0..wanted_frames)
        .filter_map(|index| codec.get_frame_info(index))
        .collect();
    let kept_frames = wanted_frames.min(all_infos.len());
    if kept_frames == 0 {
        return None;
    }
    if kept_frames == 1 {
        // Single-frame file: callers should use the static image path.
        return None;
    }
    let truncated = kept_frames < total_frames_on_disk;
    let (target_w, target_h, _scale) =
        animation_target_size(src_w, src_h, max_long_side as usize, kept_frames);
    let play_count = repetition_count.map(|n| (n.saturating_add(1)).min(u32::MAX as usize) as u32);

    let src_info = ImageInfo::new(
        (src_w as i32, src_h as i32),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    let row_bytes = src_w * 4;
    let buffer_bytes = row_bytes.checked_mul(src_h)?;
    let working_bytes = buffer_bytes.checked_mul(ANIMATION_WORKING_BUFFER_COPIES)?;
    if working_bytes > ANIMATION_WORKING_BUDGET_BYTES {
        return None;
    }
    let mut canvas = checked_buffer(buffer_bytes)?;
    let mut work = checked_buffer(buffer_bytes)?;
    let mut restore_previous: Option<Vec<u8>> = None;
    let mut frames = Vec::with_capacity(kept_frames);
    let mut durations_ms = Vec::with_capacity(kept_frames);
    let mut cycle_ms = 0u64;

    for i in 0..kept_frames {
        cancel.check().ok()?;
        let fi = all_infos[i];
        if i > 0 {
            let prev = all_infos[i - 1];
            match prev.disposal_method {
                DisposalMethod::Keep => {}
                DisposalMethod::RestoreBGColor => {
                    clear_rect(&mut canvas, src_w, src_h, rect_tuple(&prev));
                }
                DisposalMethod::RestorePrevious => {
                    if let Some(saved) = restore_previous.take() {
                        canvas.copy_from_slice(&saved);
                    } else {
                        canvas.fill(0);
                    }
                }
            }
        }
        if fi.disposal_method == DisposalMethod::RestorePrevious {
            restore_previous = Some(canvas.clone());
        } else {
            restore_previous = None;
        }
        work.copy_from_slice(&canvas);
        let prior = choose_prior_frame(i, &all_infos[..kept_frames]);
        let options = CodecOptions {
            frame_index: i,
            prior_frame: prior,
            ..CodecOptions::default()
        };
        let result = codec.get_pixels_with_options(&src_info, &mut work, row_bytes, Some(&options));
        if !matches!(result, CodecResult::Success | CodecResult::IncompleteInput) {
            return None;
        }
        std::mem::swap(&mut canvas, &mut work);

        let mut scaled = if target_w == src_w && target_h == src_h {
            canvas.clone()
        } else {
            scale_premul(&canvas, src_w, src_h, target_w, target_h)?
        };
        unpremultiply(&mut scaled);
        let frame = apply_orientation(&scaled, target_w, target_h, origin);
        frames.push(frame);

        let duration = normalize_frame_duration(fi.duration);
        if duration > 0 {
            cycle_ms += duration as u64;
        }
        durations_ms.push(duration.max(0) as u32);
    }

    let first = frames.first()?;
    Some(DecodedAnimation {
        width: first.width,
        height: first.height,
        frames,
        durations_ms,
        play_count,
        cycle_ms,
        total_frames_on_disk,
        truncated,
    })
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SkiaImageThumbnailGenerator;

impl SkiaImageThumbnailGenerator {
    /// 创建图片缩略图生成器。
    pub fn new() -> Self {
        Self
    }
}

impl ThumbnailGenerator for SkiaImageThumbnailGenerator {
    fn name(&self) -> &'static str {
        "skia-image"
    }

    fn try_generate(&self, request: &ThumbnailRequest, cancel: &CancelToken) -> Result<bool> {
        cancel.check()?;
        write_thumbnail(request, cancel)
    }
}

/// 生成缩略图并写入目标路径；无法生成时返回 `Ok(false)`，取消返回 [`Error::Cancelled`]。
///
/// 源文件大小、源尺寸与解码缓冲受硬上限约束，超限时返回 `Ok(false)`。
fn write_thumbnail(request: &ThumbnailRequest, cancel: &CancelToken) -> Result<bool> {
    let Some(bytes) = read_source_bytes(&request.source_path, cancel) else {
        return Ok(false);
    };
    let data = Data::new_with_owner(bytes);
    let decoders = image_decoders();
    let Some(mut codec) = Codec::from_data_with_decoders(data, &decoders) else {
        return Ok(false);
    };

    let info = codec.info();
    let (source_width, source_height) = (info.width(), info.height());
    if !source_dimensions_allowed(source_width, source_height, MAX_SOURCE_PIXELS) {
        return Ok(false);
    }
    let origin = codec.origin();

    let (target_width, target_height) = target_size(source_width, source_height);
    let sample = sample_size(
        &codec,
        target_width,
        target_height,
        source_width,
        source_height,
    );
    let scaled = codec.get_scaled_dimensions(1.0 / sample);
    let (scaled_width, scaled_height) = (scaled.width, scaled.height);
    if scaled_width <= 0 || scaled_height <= 0 {
        return Ok(false);
    }

    cancel.check()?;

    // 旧版使用 codec 的原生颜色/透明类型；这里统一解码到预乘 RGBA，绘制时转换结果一致。
    let decode_info = ImageInfo::new(
        (scaled_width, scaled_height),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    let row_bytes = decode_info.min_row_bytes();
    let Some(mut pixels) = checked_info_buffer(&decode_info, row_bytes) else {
        return Ok(false);
    };
    let decoded = codec.get_pixels_with_options(&decode_info, &mut pixels, row_bytes, None);
    if !matches!(decoded, CodecResult::Success | CodecResult::IncompleteInput) {
        return Ok(false);
    }

    let Some(decoded_image) =
        images::raster_from_data(&decode_info, Data::new_with_owner(pixels), row_bytes)
    else {
        return Ok(false);
    };

    cancel.check()?;

    let Some(mut thumbnail) = fit(&decoded_image, target_width, target_height) else {
        return Ok(false);
    };
    let snapshot = thumbnail.image_snapshot();
    // 预览解码会应用 EXIF 方向；缩略图必须一致，否则同一张竖拍照片预览正确、缩略图旋转 90°。
    let Some(upright) = apply_origin(snapshot, origin) else {
        return Ok(false);
    };
    let Some(encoded) = upright.encode(None, EncodedImageFormat::JPEG, JPEG_QUALITY) else {
        return Ok(false);
    };

    cancel.check()?;

    Ok(std::fs::write(&request.destination_path, encoded.as_bytes()).is_ok())
}

/// 返回按 `origin`（EXIF 方向）摆正后的图像；`TopLeft` 时原样返回。
fn apply_origin(image: Image, origin: EncodedOrigin) -> Option<Image> {
    if origin == EncodedOrigin::TopLeft {
        return Some(image);
    }

    let (width, height) = (image.width(), image.height());
    let info = ImageInfo::new(
        (width, height),
        ColorType::RGBA8888,
        AlphaType::Opaque,
        None,
    );
    let row_bytes = width as usize * 4;
    let mut pixels = checked_info_buffer(&info, row_bytes)?;
    if !image.read_pixels(
        &info,
        &mut pixels,
        row_bytes,
        (0, 0),
        skia_safe::image::CachingHint::Allow,
    ) {
        return None;
    }

    let oriented = apply_orientation(&pixels, width as usize, height as usize, origin);
    let oriented_info = ImageInfo::new(
        (oriented.width as i32, oriented.height as i32),
        ColorType::RGBA8888,
        AlphaType::Opaque,
        None,
    );
    let oriented_row_bytes = oriented.width as usize * 4;
    images::raster_from_data(
        &oriented_info,
        Data::new_with_owner(oriented.rgba),
        oriented_row_bytes,
    )
}

/// 计算缩略图目标尺寸：保持宽高比放入 480×480 方框，小图不放大。
///
/// 与旧版 `GetTargetSize` 相同，按四舍五入（远离零）取整，最小为 1 像素。
fn target_size(width: i32, height: i32) -> (i32, i32) {
    let width_f = f64::from(width);
    let height_f = f64::from(height);
    let box_size = f64::from(THUMBNAIL_SIZE);
    let scale = 1.0_f64.min((box_size / width_f).min(box_size / height_f));

    let target_width = ((width_f * scale).round() as i32).max(1);
    let target_height = ((height_f * scale).round() as i32).max(1);
    (target_width, target_height)
}

/// 选择仍能解码出至少目标尺寸的最大 2 的幂采样因子（1、2、4…64）。
///
/// 与旧版 `GetSampleSize` 的意图一致，但把采样因子换算成 Skia 期望的缩放比例
/// （`1 / sample`）；旧版直接把 2、4、8 当作 `desiredScale` 传入，实际总是退回 1。
fn sample_size(
    codec: &Codec<'_>,
    target_width: i32,
    target_height: i32,
    source_width: i32,
    source_height: i32,
) -> f32 {
    let mut sample = 1u32;

    while sample < MAX_SAMPLE_SIZE {
        let next = sample * 2;
        let scaled = codec.get_scaled_dimensions(1.0 / next as f32);
        let scaled_width = scaled.width.max(0);
        let scaled_height = scaled.height.max(0);

        // 不支持缩放解码的编解码器总是报告原始尺寸。
        let actually_scaled = scaled_width < source_width || scaled_height < source_height;
        if actually_scaled && scaled_width >= target_width && scaled_height >= target_height {
            sample = next;
        } else {
            break;
        }
    }

    sample as f32
}

/// 把解码后的图片缩放到目标尺寸并绘制在白底不透明画布上。
fn fit(source: &Image, target_width: i32, target_height: i32) -> Option<skia_safe::Surface> {
    let target_info = ImageInfo::new(
        (target_width, target_height),
        ColorType::RGBA8888,
        AlphaType::Opaque,
        None,
    );
    let mut target = surfaces::raster(&target_info, None, None)?;

    {
        let canvas = target.canvas();
        canvas.clear(Color::WHITE);

        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        let sampling = SamplingOptions::from(FilterMode::Linear);
        canvas.draw_image_rect_with_sampling_options(
            source,
            None,
            Rect::from_wh(target_width as f32, target_height as f32),
            sampling,
            &paint,
        );
    }

    Some(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use frameshelf_core::Error;
    use frameshelf_core::models::MediaKind;
    use skia_safe::Color4f;
    use tempfile::tempdir;

    fn request(source: &Path, destination: &Path) -> ThumbnailRequest {
        ThumbnailRequest {
            source_path: source.to_path_buf(),
            destination_path: destination.to_path_buf(),
            kind: MediaKind::Image,
        }
    }

    fn write_test_image(path: &Path, width: i32, height: i32, format: EncodedImageFormat) {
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
        let image = surface.image_snapshot();
        let data = image.encode(None, format, 90).unwrap();
        std::fs::write(path, data.as_bytes()).unwrap();
    }

    fn decode_output(path: &Path) -> (i32, i32, Vec<u8>) {
        let mut codec = open_codec_from_path(path).expect("输出应为可解码图片");
        let info = codec.info();
        let width = info.width();
        let height = info.height();
        let decode_info = ImageInfo::new(
            (width, height),
            ColorType::RGBA8888,
            AlphaType::Unpremul,
            None,
        );
        let row_bytes = decode_info.min_row_bytes();
        let mut pixels = vec![0u8; decode_info.compute_byte_size(row_bytes)];
        let result = codec.get_pixels_with_options(&decode_info, &mut pixels, row_bytes, None);
        assert!(matches!(
            result,
            CodecResult::Success | CodecResult::IncompleteInput
        ));
        (width, height, pixels)
    }

    #[test]
    fn name_is_stable() {
        assert_eq!(SkiaImageThumbnailGenerator::new().name(), "skia-image");
    }

    #[test]
    fn fits_large_images_into_the_480_box_preserving_aspect_ratio() {
        let workspace = tempdir().unwrap();
        let generator = SkiaImageThumbnailGenerator::new();
        let cancel = CancelToken::new();

        for (name, width, height, format, expect_w, expect_h) in [
            (
                "landscape.png",
                2000,
                1500,
                EncodedImageFormat::PNG,
                480,
                360,
            ),
            (
                "portrait.jpg",
                300,
                1200,
                EncodedImageFormat::JPEG,
                120,
                480,
            ),
            ("wide.png", 1000, 200, EncodedImageFormat::PNG, 480, 96),
        ] {
            let source = workspace.path().join(name);
            let destination = workspace.path().join(format!("{name}.thumb.tmp"));
            write_test_image(&source, width, height, format);

            let produced = generator
                .try_generate(&request(&source, &destination), &cancel)
                .unwrap();

            assert!(produced, "{name}");
            let bytes = std::fs::read(&destination).unwrap();
            assert!(bytes.len() > 2);
            assert_eq!(&bytes[..2], b"\xFF\xD8", "{name} 应为 JPEG");

            let (out_width, out_height, _) = decode_output(&destination);
            assert_eq!((out_width, out_height), (expect_w, expect_h), "{name} 尺寸");
            assert!(out_width <= 480 && out_height <= 480, "{name}");
        }
    }

    #[test]
    fn small_images_are_not_upscaled() {
        let workspace = tempdir().unwrap();
        let source = workspace.path().join("small.jpeg");
        let destination = workspace.path().join("small.tmp");
        write_test_image(&source, 300, 200, EncodedImageFormat::JPEG);

        let produced = SkiaImageThumbnailGenerator::new()
            .try_generate(&request(&source, &destination), &CancelToken::new())
            .unwrap();

        assert!(produced);
        let (out_width, out_height, _) = decode_output(&destination);
        assert_eq!((out_width, out_height), (300, 200));
    }

    #[test]
    fn transparent_images_are_composited_on_white() {
        let workspace = tempdir().unwrap();
        let source = workspace.path().join("transparent.png");
        let destination = workspace.path().join("transparent.tmp");

        let info = ImageInfo::new((32, 32), ColorType::RGBA8888, AlphaType::Premul, None);
        let mut surface = surfaces::raster(&info, None, None).unwrap();
        surface.canvas().clear(Color4f::new(0.0, 0.0, 0.0, 0.0));
        let data = surface
            .image_snapshot()
            .encode(None, EncodedImageFormat::PNG, 100)
            .unwrap();
        std::fs::write(&source, data.as_bytes()).unwrap();

        let produced = SkiaImageThumbnailGenerator::new()
            .try_generate(&request(&source, &destination), &CancelToken::new())
            .unwrap();

        assert!(produced);
        let (width, height, pixels) = decode_output(&destination);
        assert_eq!((width, height), (32, 32));
        // JPEG 有损，但纯白背景的像素应非常接近 255。
        let (r, g, b) = (pixels[0], pixels[1], pixels[2]);
        assert!(
            r >= 245 && g >= 245 && b >= 245,
            "透明区域应位于白底上，实际 RGB=({r}, {g}, {b})"
        );
    }

    #[test]
    fn undecodable_or_missing_input_returns_false_without_creating_output() {
        let workspace = tempdir().unwrap();
        let generator = SkiaImageThumbnailGenerator::new();
        let cancel = CancelToken::new();

        let text = workspace.path().join("notes.txt");
        std::fs::write(&text, b"not an image").unwrap();
        let destination = workspace.path().join("text.tmp");
        assert!(
            !generator
                .try_generate(&request(&text, &destination), &cancel)
                .unwrap()
        );
        assert!(!destination.exists());

        let missing = workspace.path().join("missing.png");
        let destination = workspace.path().join("missing.tmp");
        assert!(
            !generator
                .try_generate(&request(&missing, &destination), &cancel)
                .unwrap()
        );
        assert!(!destination.exists());
    }

    #[test]
    fn cancelled_token_is_propagated() {
        let workspace = tempdir().unwrap();
        let source = workspace.path().join("sample.png");
        let destination = workspace.path().join("sample.tmp");
        write_test_image(&source, 64, 64, EncodedImageFormat::PNG);

        let cancel = CancelToken::new();
        cancel.cancel();
        let result = SkiaImageThumbnailGenerator::new()
            .try_generate(&request(&source, &destination), &cancel);

        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(!destination.exists());
    }

    #[test]
    fn orientation_transforms_pixels_and_dimensions() {
        // 2x1 image: left red, right blue.
        let pixels = vec![255, 0, 0, 255, 0, 0, 255, 255];
        let upright = apply_orientation(&pixels, 2, 1, EncodedOrigin::TopLeft);
        assert_eq!((upright.width, upright.height), (2, 1));
        assert_eq!(upright.rgba, pixels);

        // Rotate 90° clockwise (RightTop / EXIF 6): 1x2, top red, bottom blue.
        let rotated = apply_orientation(&pixels, 2, 1, EncodedOrigin::RightTop);
        assert_eq!((rotated.width, rotated.height), (1, 2));
        assert_eq!(rotated.rgba, vec![255, 0, 0, 255, 0, 0, 255, 255]);

        // Flip horizontally (TopRight / EXIF 2): 2x1, blue then red.
        let flipped = apply_orientation(&pixels, 2, 1, EncodedOrigin::TopRight);
        assert_eq!(flipped.rgba, vec![0, 0, 255, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn thumbnails_apply_exif_orientation_like_the_preview() {
        let workspace = tempdir().unwrap();
        let source = workspace.path().join("rotated.jpg");
        let destination = workspace.path().join("rotated.tmp");
        write_test_image(&source, 400, 200, EncodedImageFormat::JPEG);

        // 注入 EXIF 方向 6（顺时针旋转 90°）：解码器报告的源尺寸仍是 400×200。
        let mut bytes = std::fs::read(&source).unwrap();
        let exif: [u8; 36] = [
            0xFF, 0xE1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, // APP1 + "Exif\0\0"
            b'I', b'I', 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00, // TIFF header, IFD0 at offset 8
            0x01, 0x00, // one entry
            0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00,
            0x00, // tag 0x0112 (orientation), SHORT, count 1, value 6
            0x00, 0x00, 0x00, 0x00, // no next IFD
        ];
        bytes.splice(2..2, exif);
        std::fs::write(&source, &bytes).unwrap();

        let codec = open_codec_from_path(&source).expect("带 EXIF 的 JPEG 应可解码");
        assert_eq!(codec.origin(), EncodedOrigin::RightTop);

        let produced = SkiaImageThumbnailGenerator::new()
            .try_generate(&request(&source, &destination), &CancelToken::new())
            .unwrap();
        assert!(produced);

        let (thumbnail_width, thumbnail_height, _) = decode_output(&destination);
        let preview = decode_image_rgba(&source, 4096).expect("预览应可解码");
        assert_eq!(
            (thumbnail_width as u32, thumbnail_height as u32),
            (preview.width, preview.height),
            "缩略图与预览必须应用同一个方向"
        );
        assert_eq!((thumbnail_width, thumbnail_height), (200, 400));
    }

    #[test]
    fn frame_duration_normalization_matches_legacy() {
        assert_eq!(normalize_frame_duration(0), 100);
        assert_eq!(normalize_frame_duration(19), 100);
        assert_eq!(normalize_frame_duration(20), 20);
        assert_eq!(normalize_frame_duration(100), 100);
        assert_eq!(normalize_frame_duration(70_000), 60_000);
    }

    /// 写出一个最小合法 GIF89a：4 色调色板、每帧单一颜色、每像素前插入清除码保持 3 位定长编码。
    fn write_test_gif(path: &Path, width: u16, height: u16, frame_colors: &[u8]) {
        fn push_code(bits: &mut u32, count: &mut u8, code: u32, bytes: &mut Vec<u8>) {
            *bits |= code << *count;
            *count += 3;
            while *count >= 8 {
                bytes.push((*bits & 0xFF) as u8);
                *bits >>= 8;
                *count -= 8;
            }
        }

        let mut out = Vec::new();
        out.extend_from_slice(b"GIF89a");
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        // Global color table flag = 1, color resolution = 0, sort = 0, size = 1 (4 entries).
        out.extend_from_slice(&[0x81, 0, 0]);
        out.extend_from_slice(&[
            0, 0, 0, // 0: black
            255, 0, 0, // 1: red
            0, 255, 0, // 2: green
            0, 0, 255, // 3: blue
        ]);

        for &color in frame_colors {
            // Graphic Control Extension: disposal = 1, delay = 10 (100 ms).
            out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x04, 10, 0, 0, 0]);
            // Image Descriptor.
            out.extend_from_slice(&[0x2C]);
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&width.to_le_bytes());
            out.extend_from_slice(&height.to_le_bytes());
            out.push(0);

            // LZW: clear (4) before every literal pixel, code width fixed at 3 bits.
            let mut bits = 0u32;
            let mut bit_count = 0u8;
            let mut lzw = Vec::new();
            for _ in 0..(usize::from(width) * usize::from(height)) {
                push_code(&mut bits, &mut bit_count, 4, &mut lzw);
                push_code(&mut bits, &mut bit_count, u32::from(color & 0x03), &mut lzw);
            }
            push_code(&mut bits, &mut bit_count, 5, &mut lzw);
            if bit_count > 0 {
                lzw.push((bits & 0xFF) as u8);
            }

            out.push(2); // minimum code size
            let mut index = 0;
            while index < lzw.len() {
                let block_len = (lzw.len() - index).min(255);
                out.push(block_len as u8);
                out.extend_from_slice(&lzw[index..index + block_len]);
                index += block_len;
            }
            out.push(0); // sub-block terminator
        }
        out.push(0x3B); // GIF trailer
        std::fs::write(path, out).expect("write test gif");
    }

    #[test]
    fn decodes_animated_gif_with_limits() {
        let workspace = tempdir().unwrap();
        let gif = workspace.path().join("anim.gif");
        write_test_gif(&gif, 64, 48, &[1, 2]);
        let animation = decode_animated_rgba(&gif, 2048).expect("decode gif");
        assert!(animation.frames.len() > 1, "expected multiple frames");
        assert_eq!(animation.frames.len(), animation.durations_ms.len());
        assert_eq!(animation.width, 64);
        assert_eq!(animation.height, 48);
        assert!(!animation.frames[0].rgba.is_empty());
        assert!(animation.cycle_ms > 0);

        // Long edge cap is honoured.
        let small = decode_animated_rgba(&gif, 32).expect("decode scaled gif");
        assert!(small.width.max(small.height) <= 32);
    }
}
