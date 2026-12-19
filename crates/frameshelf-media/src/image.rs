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

use std::path::Path;

use frameshelf_core::traits::{ThumbnailGenerator, ThumbnailRequest};
use frameshelf_core::{CancelToken, Result};
use skia_safe::codec::codecs::Decoder;
use skia_safe::codec::{
    Codec, Result as CodecResult, SelectionPolicy, bmp_decoder, gif_decoder, ico_decoder,
    jpeg_decoder, png_decoder, wbmp_decoder,
};
use skia_safe::{
    AlphaType, Color, ColorType, Data, EncodedImageFormat, FilterMode, Image, ImageInfo, Paint,
    Rect, SamplingOptions, images, surfaces,
};

/// 缩略图方框边长（像素）。
const THUMBNAIL_SIZE: i32 = 480;

/// JPEG 编码质量（与旧版一致）。
const JPEG_QUALITY: u32 = 85;

/// 采样尺寸上限（2 的幂）；也能拦住那些从不缩小的编解码器。
const MAX_SAMPLE_SIZE: u32 = 64;

/// 默认 Skia 预编译库包含的解码器列表（PNG / GIF / JPEG / BMP / WBMP / ICO）。
///
/// 注意：当前 `skia-safe` 预编译二进制不含 WebP 解码器（见 `docs/spikes/image-preview.md`）。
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
pub(crate) fn open_codec_from_path(path: &Path) -> Option<Codec<'static>> {
    let bytes = std::fs::read(path).ok()?;
    let data = Data::new_with_owner(bytes);
    let decoders = image_decoders();
    Codec::from_data_with_decoders(data, &decoders)
}

/// 只解析图片编码头并返回宽高（不解码像素），失败返回 `None`。
///
/// MediaInfo 对静态图片不提供 Video 流，旧版元数据服务因此在缺少宽高时回退到
/// `SKCodec.Create` 读取尺寸；这里优先用流式解码器（只读文件头，不把整文件读入内存），
/// 失败时再回退到整文件解码器。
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
/// scaled down to fit `max_long_side` without upscaling.
pub fn decode_image_rgba(path: &Path, max_long_side: u32) -> Option<DecodedRgba> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() || max_long_side == 0 {
        return None;
    }
    let data = Data::new_with_owner(bytes);
    let decoders = image_decoders();
    let mut codec = Codec::from_data_with_decoders(data, &decoders)?;
    let info = codec.info();
    let source_width = info.width();
    let source_height = info.height();
    if source_width <= 0 || source_height <= 0 {
        return None;
    }
    let max_side = max_long_side as f32;
    let scale = (max_side / source_width as f32)
        .min(max_side / source_height as f32)
        .min(1.0);
    let target_width = ((source_width as f32 * scale).round() as i32).max(1);
    let target_height = ((source_height as f32 * scale).round() as i32).max(1);

    // Decode the source at a sample factor when supported.
    let mut sample = 1u32;
    while sample < 4 {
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
    let mut pixels = vec![0u8; decode_info.compute_byte_size(row_bytes)];
    let decoded = codec.get_pixels_with_options(&decode_info, &mut pixels, row_bytes, None);
    if !matches!(decoded, CodecResult::Success | CodecResult::IncompleteInput) {
        return None;
    }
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
    let mut rgba = vec![0u8; row_bytes * target_height as usize];
    if !surface.read_pixels(&target_info, &mut rgba, row_bytes, (0, 0)) {
        return None;
    }
    Some(DecodedRgba {
        width: target_width as u32,
        height: target_height as u32,
        rgba,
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
fn write_thumbnail(request: &ThumbnailRequest, cancel: &CancelToken) -> Result<bool> {
    let Some(bytes) = std::fs::read(&request.source_path).ok() else {
        return Ok(false);
    };
    let data = Data::new_with_owner(bytes);
    let decoders = image_decoders();
    let Some(mut codec) = Codec::from_data_with_decoders(data, &decoders) else {
        return Ok(false);
    };

    let info = codec.info();
    let (source_width, source_height) = (info.width(), info.height());
    if source_width <= 0 || source_height <= 0 {
        return Ok(false);
    }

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
    let byte_size = decode_info.compute_byte_size(row_bytes);
    let mut pixels = vec![0u8; byte_size];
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
    let Some(encoded) = snapshot.encode(None, EncodedImageFormat::JPEG, JPEG_QUALITY) else {
        return Ok(false);
    };

    cancel.check()?;

    Ok(std::fs::write(&request.destination_path, encoded.as_bytes()).is_ok())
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
            ffmpeg_path: None,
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
}
