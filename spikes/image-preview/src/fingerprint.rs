//! dHash replica of `legacy/wpf/src/FrameShelf.App/Services/ThumbnailFingerprint.cs`.
//!
//! Steps (identical to the C# implementation):
//! 1. Decode the file with `SKCodec` (frame 0 for animated inputs; EXIF origin is
//!    intentionally NOT applied, because `SKBitmap.Decode(codec)` does not apply it).
//! 2. Draw the decoded bitmap into a 9x8 RGBA8888 opaque bitmap, cleared to white,
//!    with anti-aliased paint and linear sampling.
//! 3. Luminance per pixel = (R*299 + G*587 + B*114) / 1000 using integer division.
//! 4. For each row compare pixel (x) with (x+1): if left > right set bit
//!    `y * 8 + x` (MSB order is irrelevant as long as both sides use the same).
//! 5. Distance = popcount(a ^ b); similarity = round((64 - distance) * 100 / 64)
//!    with midpoint rounding away from zero; similar if distance <= 10.

use std::path::Path;

use skia_safe::codec::{Result as CodecResult, result_to_string};
use skia_safe::{
    AlphaType, Color, ColorType, Data, FilterMode, ImageInfo, Paint, Rect, SamplingOptions, images,
    surfaces,
};

use crate::codecs::open_codec;

pub const HASH_BITS: u32 = 64;
pub const MAX_SIMILAR_DISTANCE_BITS: u32 = 10;
const WIDTH: usize = 9;
const HEIGHT: usize = 8;

pub fn similarity_threshold_percent() -> i32 {
    similarity_percent(0, (1u64 << MAX_SIMILAR_DISTANCE_BITS) - 1)
}

pub fn distance(left: u64, right: u64) -> u32 {
    (left ^ right).count_ones()
}

pub fn similarity_percent(left: u64, right: u64) -> i32 {
    let value = (HASH_BITS - distance(left, right)) as f64 * 100.0 / HASH_BITS as f64;
    // Rust's f64::round rounds half away from zero, matching MidpointRounding.AwayFromZero.
    value.round() as i32
}

pub fn is_similar(left: u64, right: u64) -> bool {
    distance(left, right) <= MAX_SIMILAR_DISTANCE_BITS
}

/// Returns `None` when the file is missing, cannot be decoded, or a Skia call fails.
pub fn try_compute_file(path: &Path) -> Option<u64> {
    if path.as_os_str().is_empty() || !path.is_file() {
        return None;
    }

    let mut codec = open_codec(path).ok()?;

    // Equivalent of SKBitmap.Decode(codec): decode at the codec's native info.
    let codec_info = codec.info();
    let width = codec_info.width();
    let height = codec_info.height();
    if width <= 0 || height <= 0 {
        return None;
    }
    let row_bytes = codec_info.min_row_bytes();
    let byte_size = codec_info.compute_byte_size(row_bytes);
    let mut source_pixels = vec![0u8; byte_size];
    let result = codec.get_pixels_with_options(&codec_info, &mut source_pixels, row_bytes, None);
    if !matches!(result, CodecResult::Success | CodecResult::IncompleteInput) {
        eprintln!("dhash: decode failed: {}", result_to_string(result));
        return None;
    }

    let source_image =
        images::raster_from_data(&codec_info, Data::new_copy(&source_pixels), row_bytes)?;

    let scaled_info = ImageInfo::new(
        (WIDTH as i32, HEIGHT as i32),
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
            Rect::from_wh(WIDTH as f32, HEIGHT as f32),
            sampling,
            &paint,
        );
    }

    let mut pixels = vec![0u8; WIDTH * HEIGHT * 4];
    let read_info = ImageInfo::new(
        (WIDTH as i32, HEIGHT as i32),
        ColorType::RGBA8888,
        AlphaType::Opaque,
        None,
    );
    if !surface.read_pixels(&read_info, &mut pixels, WIDTH * 4, (0, 0)) {
        eprintln!("dhash: Surface::read_pixels failed");
        return None;
    }

    let mut luminance = [0i32; WIDTH * HEIGHT];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let offset = (y * WIDTH + x) * 4;
            let r = pixels[offset] as i32;
            let g = pixels[offset + 1] as i32;
            let b = pixels[offset + 2] as i32;
            luminance[y * WIDTH + x] = (r * 299 + g * 587 + b * 114) / 1000;
        }
    }

    let mut bits = 0u64;
    for y in 0..HEIGHT {
        for x in 0..(WIDTH - 1) {
            if luminance[y * WIDTH + x] > luminance[y * WIDTH + x + 1] {
                bits |= 1u64 << (y * (WIDTH - 1) + x);
            }
        }
    }
    Some(bits)
}
