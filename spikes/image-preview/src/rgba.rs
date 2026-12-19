//! Shared RGBA helpers: premultiplied/unpremultiplied conversion, EXIF orientation
//! transform, Skia-backed linear downscaling and PNG output.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use skia_safe::{
    AlphaType, Color, ColorType, Data, EncodedOrigin, FilterMode, ImageInfo, MipmapMode, Paint,
    Rect, SamplingOptions, images, surfaces,
};

/// Straight-alpha RGBA8 image (the layout Rune's `Pixels` / PNG expects).
#[derive(Clone)]
pub struct RgbaImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    pub fn new(width: usize, height: usize, pixels: Vec<u8>) -> Self {
        debug_assert_eq!(pixels.len(), width * height * 4);
        Self {
            width,
            height,
            pixels,
        }
    }

    pub fn byte_len(&self) -> usize {
        self.pixels.len()
    }
}

/// Skia's premultiplied RGBA -> straight (unpremultiplied) RGBA, in place.
pub fn unpremultiply(pixels: &mut [u8]) {
    for px in pixels.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            for c in &mut px[..3] {
                *c = (((*c as u32) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

/// Apply the EXIF/Skia encoded origin so the returned pixels are upright.
/// Matches EXIF orientation 1..8 and `EncodedOrigin` TopLeft..LeftBottom.
pub fn apply_orientation(
    pixels: &[u8],
    width: usize,
    height: usize,
    origin: EncodedOrigin,
) -> RgbaImage {
    if origin == EncodedOrigin::TopLeft {
        return RgbaImage::new(width, height, pixels.to_vec());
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

    RgbaImage::new(dst_w, dst_h, out)
}

/// Scale a premultiplied RGBA8 buffer with Skia's raster canvas and linear
/// sampling (same filter legacy `SkiaImageLoader` / `AnimatedImageLoader` use).
pub fn scale_premul(
    pixels: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> Result<Vec<u8>, String> {
    if src_w == dst_w && src_h == dst_h {
        return Ok(pixels.to_vec());
    }

    let src_info = ImageInfo::new(
        (src_w as i32, src_h as i32),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    let data = Data::new_copy(pixels);
    let image = images::raster_from_data(&src_info, data, src_w * 4)
        .ok_or_else(|| "images::raster_from_data failed".to_string())?;

    let dst_info = ImageInfo::new(
        (dst_w as i32, dst_h as i32),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    let mut out = vec![0u8; dst_w * dst_h * 4];
    {
        let mut surface = surfaces::wrap_pixels(&dst_info, &mut out, None, None)
            .ok_or_else(|| "surfaces::wrap_pixels failed".to_string())?;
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
    Ok(out)
}

/// Write a straight-alpha RGBA8 image as an 8-bit RGBA PNG.
pub fn write_png(path: &Path, image: &RgbaImage) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
        }
    }
    let file = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, image.width as u32, image.height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder
        .write_header()
        .map_err(|e| format!("png header: {e}"))?;
    png_writer
        .write_image_data(&image.pixels)
        .map_err(|e| format!("png data: {e}"))?;
    png_writer
        .finish()
        .map_err(|e| format!("png finish: {e}"))?;
    Ok(())
}
