//! 缩略图画面指纹：Skia 解码与缩放 + core 的 dHash 纯算法。
//!
//! [`SkiaThumbnailFingerprinter`] 对应旧版 `Services/ThumbnailFingerprint.cs` 的解码入口
//! `TryCompute(string, out ulong)`：把缩略图解码后画到 9×8 的白底不透明画布上（线性采样），
//! 逐像素计算亮度并交给
//! [`frameshelf_core::rules::thumbnail_fingerprint::fingerprint_from_luminance`] 生成 64 位指纹。
//!
//! # 与旧版的对应关系
//!
//! - 解码使用编解码器原生 `ImageInfo`，**不应用 EXIF 方向**（旧版 `SKBitmap.Decode(codec)`
//!   也不应用）。
//! - 目标画布为 9×8、`RGBA8888`、不透明，先清为白色，绘制时开启抗锯齿并使用线性采样。
//! - 亮度公式 `(R*299 + G*587 + B*114) / 1000`（整数除法截断）与位序由 core 规则提供。
//!
//! # 线程与错误
//!
//! 实例不持有可变状态，可跨线程共享；指纹计算是同步阻塞的 CPU 操作。文件不存在、不是
//! 图片或解码失败都返回 `None`（旧版返回 `false`），不会影响查重的其余流程。

use std::path::Path;

use frameshelf_core::rules::thumbnail_fingerprint::{
    GRID_HEIGHT, GRID_WIDTH, LUMINANCE_PIXELS, fingerprint_from_luminance, luminance,
};
use frameshelf_core::traits::ThumbnailFingerprinter;
use skia_safe::codec::Result as CodecResult;
use skia_safe::{
    AlphaType, Color, ColorType, Data, FilterMode, ImageInfo, Paint, Rect, SamplingOptions, images,
    surfaces,
};

use crate::image::{
    MAX_SOURCE_PIXELS, checked_info_buffer, open_codec_from_path, source_dimensions_allowed,
};

/// 解码缩略图并计算 dHash 指纹（查重时的画面比对）。
///
/// 对应旧版 `ThumbnailFingerprint.TryCompute`。结果与旧版 C# 实现逐位一致，已在
/// 实测向量上对拍。
#[derive(Debug, Clone, Copy, Default)]
pub struct SkiaThumbnailFingerprinter;

impl SkiaThumbnailFingerprinter {
    /// 创建指纹计算器。
    pub fn new() -> Self {
        Self
    }
}

impl ThumbnailFingerprinter for SkiaThumbnailFingerprinter {
    fn fingerprint(&self, thumbnail_path: &Path) -> Option<u64> {
        if thumbnail_path.as_os_str().is_empty() || !thumbnail_path.is_file() {
            return None;
        }

        let mut codec = open_codec_from_path(thumbnail_path)?;
        let codec_info = codec.info();
        let width = codec_info.width();
        let height = codec_info.height();
        if !source_dimensions_allowed(width, height, MAX_SOURCE_PIXELS) {
            return None;
        }

        // 等价于旧版 SKBitmap.Decode(codec)：按编解码器原生尺寸与颜色类型解码。
        let row_bytes = codec_info.min_row_bytes();
        let mut source_pixels = checked_info_buffer(&codec_info, row_bytes)?;
        let result =
            codec.get_pixels_with_options(&codec_info, &mut source_pixels, row_bytes, None);
        if !matches!(result, CodecResult::Success | CodecResult::IncompleteInput) {
            return None;
        }

        let source_image =
            images::raster_from_data(&codec_info, Data::new_with_owner(source_pixels), row_bytes)?;

        let scaled_info = ImageInfo::new(
            (GRID_WIDTH as i32, GRID_HEIGHT as i32),
            ColorType::RGBA8888,
            AlphaType::Opaque,
            None,
        );
        let mut surface = surfaces::raster(&scaled_info, None, None)?;
        {
            let canvas = surface.canvas();
            canvas.clear(Color::WHITE);
            let mut paint = Paint::default();
            paint.set_anti_alias(true);
            let sampling = SamplingOptions::from(FilterMode::Linear);
            canvas.draw_image_rect_with_sampling_options(
                &source_image,
                None,
                Rect::from_wh(GRID_WIDTH as f32, GRID_HEIGHT as f32),
                sampling,
                &paint,
            );
        }

        let mut pixels = vec![0u8; LUMINANCE_PIXELS * 4];
        if !surface.read_pixels(&scaled_info, &mut pixels, GRID_WIDTH * 4, (0, 0)) {
            return None;
        }

        let mut grid = [0u8; LUMINANCE_PIXELS];
        for y in 0..GRID_HEIGHT {
            for x in 0..GRID_WIDTH {
                let offset = (y * GRID_WIDTH + x) * 4;
                grid[(y * GRID_WIDTH) + x] =
                    luminance(pixels[offset], pixels[offset + 1], pixels[offset + 2]);
            }
        }

        Some(fingerprint_from_luminance(&grid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frameshelf_core::rules::thumbnail_fingerprint::{distance, is_similar, similarity_percent};
    use skia_safe::{Color4f, EncodedImageFormat};
    use tempfile::tempdir;

    /// 按指纹位构造 9×8 亮度网格，使相邻比较恰好得到目标指纹。
    fn grid_for_hash(hash: u64) -> [u8; LUMINANCE_PIXELS] {
        let mut grid = [0u8; LUMINANCE_PIXELS];
        for y in 0..GRID_HEIGHT {
            for x in (0..GRID_WIDTH - 1).rev() {
                let bit = (hash >> (y * (GRID_WIDTH - 1) + x)) & 1;
                let right = grid[y * GRID_WIDTH + x + 1];
                grid[y * GRID_WIDTH + x] = right + bit as u8;
            }
        }
        grid
    }

    fn save_png(path: &Path, image: &skia_safe::Image) {
        let data = image.encode(None, EncodedImageFormat::PNG, 100).unwrap();
        std::fs::write(path, data.as_bytes()).unwrap();
    }

    fn write_grid_png(path: &Path, grid: &[u8; LUMINANCE_PIXELS]) {
        let info = ImageInfo::new(
            (GRID_WIDTH as i32, GRID_HEIGHT as i32),
            ColorType::RGBA8888,
            AlphaType::Opaque,
            None,
        );
        let mut pixels = Vec::with_capacity(LUMINANCE_PIXELS * 4);
        for value in grid {
            pixels.extend_from_slice(&[*value, *value, *value, 255]);
        }
        let image =
            images::raster_from_data(&info, Data::new_with_owner(pixels), GRID_WIDTH * 4).unwrap();
        save_png(path, &image);
    }

    fn write_gradient_png(path: &Path, width: i32, height: i32) {
        let info = ImageInfo::new(
            (width, height),
            ColorType::RGBA8888,
            AlphaType::Premul,
            None,
        );
        let mut surface = surfaces::raster(&info, None, None).unwrap();
        {
            let canvas = surface.canvas();
            let mut paint = Paint::default();
            for x in 0..width {
                let value = ((x * 255) / (width - 1).max(1)) as u8;
                paint.set_color(Color::from_rgb(value, value, value));
                canvas.draw_rect(Rect::from_xywh(x as f32, 0.0, 1.0, height as f32), &paint);
            }
        }
        let image = surface.image_snapshot();
        save_png(path, &image);
    }

    fn write_checkerboard_png(path: &Path, size: i32) {
        let info = ImageInfo::new((size, size), ColorType::RGBA8888, AlphaType::Premul, None);
        let mut surface = surfaces::raster(&info, None, None).unwrap();
        {
            let canvas = surface.canvas();
            canvas.clear(Color::BLACK);
            let mut paint = Paint::default();
            paint.set_color(Color::WHITE);
            let cell = (size / 8).max(1);
            let mut y = 0;
            while y < size {
                let mut x = 0;
                while x < size {
                    if ((x / cell) + (y / cell)) % 2 == 0 {
                        canvas.draw_rect(
                            Rect::from_xywh(x as f32, y as f32, cell as f32, cell as f32),
                            &paint,
                        );
                    }
                    x += cell;
                }
                y += cell;
            }
        }
        let image = surface.image_snapshot();
        save_png(path, &image);
    }

    fn write_uniform_png(path: &Path, color: Color4f) {
        let info = ImageInfo::new((64, 64), ColorType::RGBA8888, AlphaType::Premul, None);
        let mut surface = surfaces::raster(&info, None, None).unwrap();
        surface.canvas().clear(color);
        let image = surface.image_snapshot();
        save_png(path, &image);
    }

    #[test]
    fn documented_spike_vectors_match_bit_for_bit() {
        // 与旧版 C# 对拍的实测指纹。
        let vectors = [
            0x0000_0000_0000_0000_u64,
            0x1818_1898_1818_5a19,
            0x1898_1818_1819_1019,
            0x1414_49dd_dddd_dddd,
            0x0000_0000_1818_1818,
            0x1858_1818_1818_1818,
        ];
        let workspace = tempdir().unwrap();
        let fingerprinter = SkiaThumbnailFingerprinter::new();

        for (index, expected) in vectors.into_iter().enumerate() {
            let path = workspace.path().join(format!("vector-{index}.png"));
            write_grid_png(&path, &grid_for_hash(expected));
            assert_eq!(
                fingerprinter.fingerprint(&path),
                Some(expected),
                "vector #{index} {expected:#018x}"
            );
        }
    }

    #[test]
    fn documented_spike_distances_and_similarity_match() {
        let workspace = tempdir().unwrap();
        let fingerprinter = SkiaThumbnailFingerprinter::new();

        let frame_a = workspace.path().join("frame_a.png");
        let frame_b = workspace.path().join("frame_b.png");
        let checker = workspace.path().join("checker_like.png");
        let gradient = workspace.path().join("gradient.png");
        write_grid_png(&frame_a, &grid_for_hash(0x1818_1898_1818_5a19));
        write_grid_png(&frame_b, &grid_for_hash(0x1898_1818_1819_1019));
        write_grid_png(&checker, &grid_for_hash(0x1414_49dd_dddd_dddd));
        write_gradient_png(&gradient, 240, 135);

        let a = fingerprinter.fingerprint(&frame_a).unwrap();
        let b = fingerprinter.fingerprint(&frame_b).unwrap();
        let c = fingerprinter.fingerprint(&checker).unwrap();
        let g = fingerprinter.fingerprint(&gradient).unwrap();

        assert_eq!(distance(a, b), 6);
        assert_eq!(similarity_percent(a, b), 91);
        assert!(is_similar(a, b));

        assert_eq!(distance(g, a), 20);
        assert_eq!(similarity_percent(g, a), 69);
        assert!(!is_similar(g, a));

        assert_eq!(distance(a, c), 25);
        assert_eq!(similarity_percent(a, c), 61);
        assert_eq!(distance(g, c), 37);
        assert_eq!(similarity_percent(g, c), 42);
    }

    #[test]
    fn horizontal_gradient_and_uniform_images_hash_to_zero() {
        let workspace = tempdir().unwrap();
        let fingerprinter = SkiaThumbnailFingerprinter::new();

        let gradient = workspace.path().join("gradient.png");
        write_gradient_png(&gradient, 240, 135);
        assert_eq!(fingerprinter.fingerprint(&gradient), Some(0));

        let blue = workspace.path().join("blue.png");
        let red = workspace.path().join("red.png");
        write_uniform_png(&blue, Color4f::new(0.27, 0.51, 0.71, 1.0));
        write_uniform_png(&red, Color4f::new(0.80, 0.36, 0.36, 1.0));
        assert_eq!(fingerprinter.fingerprint(&blue), Some(0));
        assert_eq!(fingerprinter.fingerprint(&red), Some(0));
    }

    #[test]
    fn same_picture_at_another_size_stays_similar() {
        let workspace = tempdir().unwrap();
        let fingerprinter = SkiaThumbnailFingerprinter::new();

        let large = workspace.path().join("large.png");
        let small = workspace.path().join("small.png");
        write_gradient_png(&large, 480, 270);
        write_gradient_png(&small, 96, 54);

        let left = fingerprinter.fingerprint(&large).unwrap();
        let right = fingerprinter.fingerprint(&small).unwrap();
        assert_eq!(left, right);
        assert_eq!(distance(left, right), 0);
        assert_eq!(similarity_percent(left, right), 100);
        assert!(is_similar(left, right));
    }

    #[test]
    fn different_pictures_are_not_similar() {
        let workspace = tempdir().unwrap();
        let fingerprinter = SkiaThumbnailFingerprinter::new();

        let gradient = workspace.path().join("gradient.png");
        let checkerboard = workspace.path().join("checkerboard.png");
        write_gradient_png(&gradient, 240, 135);
        write_checkerboard_png(&checkerboard, 160);

        let left = fingerprinter.fingerprint(&gradient).unwrap();
        let right = fingerprinter.fingerprint(&checkerboard).unwrap();
        assert!(!is_similar(left, right));
        assert!(distance(left, right) > 10);
        assert!(similarity_percent(left, right) < 84);
    }

    fn png_crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFF_u32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn oversized_image_header_is_rejected_before_allocation() {
        let workspace = tempdir().unwrap();
        let fingerprinter = SkiaThumbnailFingerprinter::new();
        let path = workspace.path().join("oversized.png");
        let dimension: u32 = 60_000;
        let info = ImageInfo::new((1, 1), ColorType::RGBA8888, AlphaType::Opaque, None);
        let mut surface = surfaces::raster(&info, None, None).unwrap();
        surface.canvas().clear(Color::from_rgb(10, 20, 30));
        let encoded = surface
            .image_snapshot()
            .encode(None, EncodedImageFormat::PNG, 100)
            .unwrap();
        let mut png = encoded.as_bytes().to_vec();
        png[16..20].copy_from_slice(&dimension.to_be_bytes());
        png[20..24].copy_from_slice(&dimension.to_be_bytes());
        let crc = png_crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        std::fs::write(&path, png).unwrap();

        let codec = open_codec_from_path(&path).expect("应能解析 PNG 尺寸头");
        assert_eq!(codec.info().width(), dimension as i32);
        assert_eq!(codec.info().height(), dimension as i32);
        assert_eq!(fingerprinter.fingerprint(&path), None);
    }

    #[test]
    fn undecodable_or_missing_thumbnail_returns_none() {
        let workspace = tempdir().unwrap();
        let fingerprinter = SkiaThumbnailFingerprinter::new();

        let broken = workspace.path().join("broken.png");
        std::fs::write(&broken, b"not an image").unwrap();
        assert_eq!(fingerprinter.fingerprint(&broken), None);

        let missing = workspace.path().join("missing.png");
        assert_eq!(fingerprinter.fingerprint(&missing), None);

        assert_eq!(fingerprinter.fingerprint(Path::new("")), None);
    }
}
