//! libwebp FFI via the `webp` crate 0.3.1 (safe wrapper around `libwebp-sys`
//! 0.9.x, which compiles the vendored libwebp C sources with `cc`).

use std::path::Path;
use std::time::Instant;

use webp::PixelLayout;

use crate::rgba::{RgbaFrame, rgb_to_rgba};
use crate::{Animation, DecodeOptions, Format, LoopInfo, RawFrame, SourceMeta, collect_animation, sniff_format};

fn webp_image_to_rgba(width: usize, height: usize, layout: PixelLayout, data: &[u8]) -> Result<Vec<u8>, String> {
    match layout {
        PixelLayout::Rgba => {
            if data.len() != width * height * 4 {
                return Err("libwebp RGBA buffer size mismatch".to_string());
            }
            Ok(data.to_vec())
        }
        PixelLayout::Rgb => rgb_to_rgba(data, width, height),
    }
}

pub fn decode_animation(path: &Path, opts: &DecodeOptions) -> Result<Animation, String> {
    let started = Instant::now();
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if sniff_format(&bytes) != Some(Format::WebP) {
        return Err("webp-ffi backend supports WebP only".to_string());
    }
    let anim = webp::AnimDecoder::new(&bytes)
        .decode()
        .map_err(|e| format!("libwebp AnimDecoder: {e}"))?;
    let frame_count = anim.len();
    if frame_count == 0 {
        return Err("libwebp AnimDecoder returned zero frames".to_string());
    }
    let first = anim
        .get_frame(0)
        .ok_or_else(|| "libwebp AnimDecoder get_frame(0) failed".to_string())?;
    let width = first.width() as usize;
    let height = first.height() as usize;
    drop(first);
    let raw_loop_count = anim.loop_count;
    let loop_info = if raw_loop_count == 0 {
        LoopInfo::Infinite
    } else {
        LoopInfo::Plays(raw_loop_count as u64)
    };
    let meta = SourceMeta {
        width,
        height,
        total_frames: frame_count,
        loop_info,
        raw_loop: Some(format!(
            "WebPAnimInfo.loop_count={raw_loop_count} bg=0x{:08x}",
            anim.bg_color
        )),
        notes: vec![
            "webp crate 0.3.1 wraps libwebp-sys 0.9.x (resolved 0.9.6, vendored libwebp 1.3.1); AnimDecoder::decode() eagerly decodes all frames".to_string(),
            "libwebp timestamps are cumulative end times; raw duration = timestamp[i] - timestamp[i-1]".to_string(),
        ],
    };
    let mut index = 0usize;
    let mut prev_ts = 0i32;
    collect_animation("webp-ffi", meta, started, opts, || {
        if index >= frame_count {
            return Ok(None);
        }
        let frame = anim
            .get_frame(index)
            .ok_or_else(|| format!("libwebp get_frame({index}) failed"))?;
        let fl = frame.get_layout();
        let fw = frame.width() as usize;
        let fh = frame.height() as usize;
        let pixels = webp_image_to_rgba(fw, fh, fl, frame.get_image())?;
        let ts = frame.get_time_ms();
        let raw_duration_ms = (ts - prev_ts) as f64;
        prev_ts = ts;
        index += 1;
        Ok(Some(RawFrame {
            width: fw,
            height: fh,
            pixels,
            raw_duration_ms,
            rect: None,
            blend: None,
            dispose: None,
        }))
    })
}

pub fn decode_static(path: &Path) -> Result<RgbaFrame, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if sniff_format(&bytes) != Some(Format::WebP) {
        return Err("webp-ffi backend supports WebP only".to_string());
    }
    let image = webp::Decoder::new(&bytes)
        .decode()
        .ok_or_else(|| "libwebp failed to decode WebP".to_string())?;
    let width = image.width() as usize;
    let height = image.height() as usize;
    let pixels = webp_image_to_rgba(width, height, image.layout(), &image)?;
    RgbaFrame::new(width, height, pixels)
}
