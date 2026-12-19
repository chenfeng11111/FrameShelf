//! Static image decoding: codec-level sampling down to the long-edge limit,
//! then a Skia linear resize if the sampled decode still exceeds the limit,
//! EXIF orientation correction, straight-alpha RGBA output.

use std::path::Path;
use std::time::Instant;

use skia_safe::codec::{Codec, Result as CodecResult, result_to_string};
use skia_safe::{AlphaType, ColorType, EncodedOrigin, ImageInfo};

use crate::codecs::open_codec;
use crate::rgba::{RgbaImage, apply_orientation, scale_premul, unpremultiply};

/// Legacy `SkiaImageLoader.MaxSampleSize`.
const MAX_SAMPLE_SIZE: u32 = 64;

pub struct StaticDecode {
    pub image: RgbaImage,
    pub source_width: usize,
    pub source_height: usize,
    pub decoded_width: usize,
    pub decoded_height: usize,
    /// Power-of-two codec sampling factor used (1 = no codec-level sampling).
    pub sample_size: u32,
    /// Skia linear resize applied after decode to enforce the long-edge limit.
    pub resized_to: Option<(usize, usize)>,
    pub origin: EncodedOrigin,
    pub decode_ms: f64,
}

/// Pick the largest power-of-two sample factor (<= 64) whose codec-scaled
/// dimensions still have their long edge >= `max_edge`, mirroring the intent of
/// legacy `SkiaImageLoader.GetSampleSize` (but passing the scale factor Skia
/// actually expects, `1 / sample`).
fn choose_sample_size(codec: &Codec<'_>, src_w: usize, src_h: usize, max_edge: usize) -> u32 {
    if src_w.max(src_h) <= max_edge {
        return 1;
    }
    let mut sample = 1u32;
    while sample < MAX_SAMPLE_SIZE {
        let next = sample * 2;
        let scaled = codec.get_scaled_dimensions(1.0 / next as f32);
        let sw = scaled.width.max(0) as usize;
        let sh = scaled.height.max(0) as usize;
        let codec_scaled = (sw < src_w || sh < src_h) && sw > 0 && sh > 0;
        if codec_scaled && sw.max(sh) >= max_edge {
            sample = next;
        } else {
            break;
        }
    }
    sample
}

fn fit_long_edge(w: usize, h: usize, max_edge: usize) -> (usize, usize) {
    if w >= h {
        let nh = ((h as f64 * max_edge as f64 / w as f64).round() as usize).max(1);
        (max_edge, nh)
    } else {
        let nw = ((w as f64 * max_edge as f64 / h as f64).round() as usize).max(1);
        (nw, max_edge)
    }
}

pub fn decode_static(path: &Path, max_edge: usize) -> Result<StaticDecode, String> {
    if max_edge == 0 {
        return Err("max-edge must be > 0".to_string());
    }
    let started = Instant::now();

    let mut codec = open_codec(path)?;

    let origin = codec.origin();
    let dims = codec.dimensions();
    let src_w = dims.width.max(0) as usize;
    let src_h = dims.height.max(0) as usize;
    if src_w == 0 || src_h == 0 {
        return Err("image has zero dimensions".to_string());
    }

    let sample_size = choose_sample_size(&codec, src_w, src_h, max_edge);
    let (decoded_w, decoded_h) = if sample_size > 1 {
        let scaled = codec.get_scaled_dimensions(1.0 / sample_size as f32);
        (scaled.width.max(0) as usize, scaled.height.max(0) as usize)
    } else {
        (src_w, src_h)
    };
    if decoded_w == 0 || decoded_h == 0 {
        return Err("scaled dimensions are zero".to_string());
    }

    // Decode directly to premultiplied RGBA8888 at the (possibly sampled) size.
    let decode_info = ImageInfo::new(
        (decoded_w as i32, decoded_h as i32),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    let row_bytes = decoded_w * 4;
    let mut premul = vec![0u8; row_bytes * decoded_h];
    let result = codec.get_pixels_with_options(&decode_info, &mut premul, row_bytes, None);
    if !matches!(result, CodecResult::Success | CodecResult::IncompleteInput) {
        return Err(format!("decode failed: {}", result_to_string(result)));
    }

    let (premul, final_w, final_h, resized_to) = if decoded_w.max(decoded_h) > max_edge {
        let (tw, th) = fit_long_edge(decoded_w, decoded_h, max_edge);
        let scaled = scale_premul(&premul, decoded_w, decoded_h, tw, th)?;
        (scaled, tw, th, Some((tw, th)))
    } else {
        (premul, decoded_w, decoded_h, None)
    };

    let mut rgba = premul;
    unpremultiply(&mut rgba);
    let image = apply_orientation(&rgba, final_w, final_h, origin);
    let decode_ms = started.elapsed().as_secs_f64() * 1000.0;

    Ok(StaticDecode {
        image,
        source_width: src_w,
        source_height: src_h,
        decoded_width: decoded_w,
        decoded_height: decoded_h,
        sample_size,
        resized_to,
        origin,
        decode_ms,
    })
}
