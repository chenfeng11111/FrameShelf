//! Rune high-level image API (`rune-image` = `rune::image`, pinned revision).
//!
//! `ImageCache::load` decodes on Rune's decode worker threads; `Image::wait`
//! blocks the caller until ready. No Rune window/runtime is needed for
//! headless decoding, but reads must happen off the UI thread in an app.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use rune_image::ImageCache;

use crate::rgba::RgbaFrame;
use crate::{Animation, DecodeOptions, LoopInfo, RawFrame, SourceMeta, collect_animation, sniff_format};

fn load_image(bytes: Vec<u8>) -> Result<(ImageCache, rune_image::Image, [u32; 2]), String> {
    let cache = ImageCache::new(Arc::new(|| {}));
    let image = cache.load(Arc::<[u8]>::from(bytes));
    let size = image
        .wait()
        .map_err(|e| format!("rune-image decode failed: {e}"))?;
    if size[0] == 0 || size[1] == 0 {
        return Err("rune-image reported zero dimensions".to_string());
    }
    Ok((cache, image, size))
}

pub fn decode_animation(path: &Path, opts: &DecodeOptions) -> Result<Animation, String> {
    let started = Instant::now();
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let format = sniff_format(&bytes);
    let (header_frames, header_loop) = match format {
        Some(crate::Format::WebP) => crate::webp_header(&bytes)
            .map(|h| (h.frames, h.loop_count.map(|n| format!("ANIM loop_count={n}"))))
            .unwrap_or((1, None)),
        Some(crate::Format::Png) => crate::apng_header(&bytes)
            .map(|h| (h.frames, Some(format!("acTL num_plays={}", h.num_plays))))
            .unwrap_or((1, None)),
        _ => (1, None),
    };

    let (_cache, image, size) = load_image(bytes)?;
    let animated = image.is_animated();
    let frame_count = image.frame_count();
    let ends: Vec<f64> = image.frame_ends().map(|s| s.to_vec()).unwrap_or_default();
    let mut notes = Vec::new();
    if header_frames > 1 && frame_count < header_frames {
        notes.push(format!(
            "rune-image returned only {frame_count} of {header_frames} frames (is_animated={animated}); \
             eager animation budget is w*h*16/3 per frame up to 256 MiB and falls back to frame 0"
        ));
    }
    if matches!(format, Some(crate::Format::Avif)) {
        notes.push(
            "rune-image `avif` feature supports stills only; animated AVIF (avis) is rejected".to_string(),
        );
    }
    notes.push(
        "rune-image does not expose animation loop count via Image API".to_string(),
    );
    notes.push(
        "rune-image applies its own <=10 ms -> 100 ms timing rule before frame_ends; \
         legacy <20 ms -> 100 ms normalization still yields the same durations"
            .to_string(),
    );

    let total_frames = header_frames.max(frame_count).max(1);
    // Rune's Image public API does not expose loop count; keep the raw header
    // hint in raw_loop for reporting only.
    let loop_info = LoopInfo::Unknown;
    let meta = SourceMeta {
        width: size[0] as usize,
        height: size[1] as usize,
        total_frames,
        loop_info,
        raw_loop: header_loop.clone(),
        notes,
    };

    let mut index = 0usize;
    let result = collect_animation("rune-image", meta, started, opts, || {
        if index >= frame_count {
            return Ok(None);
        }
        let frame = image
            .frame_rgba(index)
            .ok_or_else(|| format!("rune-image frame_rgba({index}) returned None"))?;
        let raw_duration_ms = if ends.len() >= index + 1 {
            let prev = if index == 0 { 0.0 } else { ends[index - 1] };
            (ends[index] - prev) * 1000.0
        } else {
            0.0
        };
        index += 1;
        Ok(Some(RawFrame {
            width: frame.width as usize,
            height: frame.height as usize,
            pixels: frame.rgba,
            raw_duration_ms,
            rect: None,
            blend: None,
            dispose: None,
        }))
    });
    result
}

pub fn decode_static(path: &Path) -> Result<RgbaFrame, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let (_cache, image, size) = load_image(bytes)?;
    let frame = image
        .frame_rgba(0)
        .ok_or_else(|| "rune-image frame_rgba(0) returned None".to_string())?;
    let _ = size;
    RgbaFrame::new(frame.width as usize, frame.height as usize, frame.rgba)
}
