//! `image` crate 0.25.10: `image-webp` for WebP (still + animated) and `png`
//! for PNG/APNG. AVIF (`image/avif-native`) is opt-in behind the
//! `image-avif-native` feature and needs libdav1d built with meson + ninja.

use std::io::Cursor;
use std::path::Path;
use std::time::Instant;

use image::{AnimationDecoder as _, ImageFormat};

use crate::rgba::{RgbaFrame, rgb_to_rgba};
use crate::{Animation, DecodeOptions, LoopInfo, RawFrame, SourceMeta, collect_animation, sniff_format};

fn loop_count_label(lc: &image::metadata::LoopCount) -> String {
    match lc {
        image::metadata::LoopCount::Infinite => "Infinite".to_string(),
        image::metadata::LoopCount::Finite(n) => format!("Finite({})", n.get()),
    }
}

fn map_loop_count(lc: image::metadata::LoopCount) -> LoopInfo {
    match lc {
        image::metadata::LoopCount::Infinite => LoopInfo::Infinite,
        image::metadata::LoopCount::Finite(n) => LoopInfo::Plays(u64::from(n.get())),
    }
}

pub fn decode_animation(path: &Path, opts: &DecodeOptions) -> Result<Animation, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    match sniff_format(&bytes) {
        Some(crate::Format::WebP) => decode_webp_animation(path, bytes, opts),
        Some(crate::Format::Png) => decode_apng_animation(path, bytes, opts),
        Some(crate::Format::Avif) => Err(
            "image crate AVIF requires `avif-native` (dav1d) which does not build here; and its AvifDecoder is stills-only"
                .to_string(),
        ),
        None => Err(format!("{}: unrecognized image format", path.display())),
    }
}

fn decode_webp_animation(path: &Path, bytes: Vec<u8>, opts: &DecodeOptions) -> Result<Animation, String> {
    let started = Instant::now();
    let _ = path;
    let header = crate::webp_header(&bytes);
    if let Some(h) = &header {
        if !h.animated {
            return Err("image: WebP is not animated".to_string());
        }
    }
    let decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes.as_slice()))
        .map_err(|e| format!("image WebPDecoder::new: {e}"))?;
    let loop_count = decoder.loop_count();
    let raw_loop = Some(format!("LoopCount={}", loop_count_label(&loop_count)));
    let loop_info = map_loop_count(loop_count);
    let (width, height, total_frames) = match &header {
        Some(h) => (h.width, h.height, h.frames),
        None => {
            let (w, h) = header_dimensions_webp_from_decoder(&bytes)?;
            (w, h, 1)
        }
    };
    let meta = SourceMeta {
        width,
        height,
        total_frames,
        loop_info,
        raw_loop,
        notes: vec!["image-webp animation canvas always clears to transparent (ANIM background color is ignored)".to_string()],
    };
    let mut frames = decoder.into_frames();
    collect_animation("image", meta, started, opts, || {
        let Some(frame) = frames.next() else {
            return Ok(None);
        };
        let frame = frame.map_err(|e| format!("image WebP frame: {e}"))?;
        let (num, den) = frame.delay().numer_denom_ms();
        let raw_duration_ms = if den == 0 { 0.0 } else { num as f64 / den as f64 };
        let buffer = frame.into_buffer();
        let (w, h) = (buffer.width() as usize, buffer.height() as usize);
        Ok(Some(RawFrame {
            width: w,
            height: h,
            pixels: buffer.into_raw(),
            raw_duration_ms,
            rect: None,
            blend: None,
            dispose: None,
        }))
    })
}

fn header_dimensions_webp_from_decoder(_bytes: &[u8]) -> Result<(usize, usize), String> {
    Err("could not parse VP8X header for animated WebP".to_string())
}

fn decode_apng_animation(path: &Path, bytes: Vec<u8>, opts: &DecodeOptions) -> Result<Animation, String> {
    let started = Instant::now();
    let _ = path;
    let header = crate::apng_header(&bytes)
        .ok_or_else(|| "image: PNG has no APNG acTL chunk".to_string())?;
    let decoder = image::codecs::png::PngDecoder::new(Cursor::new(bytes.as_slice()))
        .map_err(|e| format!("image PngDecoder::new: {e}"))?;
    let is_apng = decoder.is_apng().map_err(|e| format!("image is_apng: {e}"))?;
    if !is_apng {
        return Err("image: PNG is not an APNG".to_string());
    }
    let apng = decoder.apng().map_err(|e| format!("image PngDecoder::apng: {e}"))?;
    let loop_count = apng.loop_count();
    let raw_loop = Some(format!(
        "acTL num_plays={} / image LoopCount={}",
        header.num_plays,
        loop_count_label(&loop_count)
    ));
    let loop_info = map_loop_count(loop_count);
    let meta = SourceMeta {
        width: header.width,
        height: header.height,
        total_frames: header.frames,
        loop_info,
        raw_loop,
        notes: Vec::new(),
    };
    let mut frames = apng.into_frames();
    collect_animation("image", meta, started, opts, || {
        let Some(frame) = frames.next() else {
            return Ok(None);
        };
        let frame = frame.map_err(|e| format!("image APNG frame: {e}"))?;
        let (num, den) = frame.delay().numer_denom_ms();
        let raw_duration_ms = if den == 0 { 0.0 } else { num as f64 / den as f64 };
        let buffer = frame.into_buffer();
        let (w, h) = (buffer.width() as usize, buffer.height() as usize);
        Ok(Some(RawFrame {
            width: w,
            height: h,
            pixels: buffer.into_raw(),
            raw_duration_ms,
            rect: None,
            blend: None,
            dispose: None,
        }))
    })
}

pub fn decode_static(path: &Path) -> Result<RgbaFrame, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let format = match sniff_format(&bytes) {
        Some(crate::Format::WebP) => ImageFormat::WebP,
        Some(crate::Format::Png) => ImageFormat::Png,
        Some(crate::Format::Avif) => {
            return Err("image static AVIF requires `avif-native` feature (not built in default spike build)".to_string());
        }
        None => return Err(format!("{}: unrecognized image format", path.display())),
    };
    let img = image::load_from_memory_with_format(&bytes, format)
        .map_err(|e| format!("image load_from_memory_with_format: {e}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    RgbaFrame::new(w, h, rgba.into_raw())
}

#[allow(dead_code)]
fn _keep_rgb_helper(_: &[u8]) -> Result<Vec<u8>, String> {
    rgb_to_rgba(&[], 0, 0)
}
