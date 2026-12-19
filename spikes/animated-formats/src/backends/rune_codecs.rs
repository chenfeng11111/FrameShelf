//! Rune first-party low-level codec crates at the pinned revision:
//! `rune-webp` (VP8/VP8L/ALPH/ANIM/ANMF, pure Rust) and `rune-codecs`
//! (PNG/APNG, pure Rust). These are the decoders `rune-image` builds on, used
//! directly to get bit-exact straight-alpha frames without rune-image's
//! linear-premultiplied mip round-trip.

use std::path::Path;
use std::time::Instant;

use rune_codecs::png::{ApngDecoder, BlendOp, DisposeOp};
use rune_webp::{AlphaMode as WebpAlphaMode, AnimDecoder, DecodeLimits as WebpLimits, LoopCount as WebpLoop};

use crate::rgba::RgbaFrame;
use crate::{Animation, DecodeOptions, LoopInfo, RawFrame, SourceMeta, collect_animation, sniff_format};

pub fn decode_animation(path: &Path, opts: &DecodeOptions) -> Result<Animation, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    match sniff_format(&bytes) {
        Some(crate::Format::WebP) => decode_webp_animation(path, bytes, opts),
        Some(crate::Format::Png) => decode_apng_animation(path, bytes, opts),
        Some(crate::Format::Avif) => {
            Err("rune-codecs spike path has no AVIF decoder (Rune's AVIF support is in rune-image and is stills-only)".to_string())
        }
        None => Err(format!("{}: unrecognized image format", path.display())),
    }
}

fn decode_webp_animation(path: &Path, bytes: Vec<u8>, opts: &DecodeOptions) -> Result<Animation, String> {
    let started = Instant::now();
    let _ = path;
    let mut decoder = AnimDecoder::new(&bytes, WebpLimits::default())
        .map_err(|e| format!("rune-webp AnimDecoder::new: {e}"))?;
    let info = decoder.info().clone();
    if !info.is_animated {
        return Err("rune-webp: WebP is not animated".to_string());
    }
    // rune-image/browsers/libwebp clear dispose-background rects to transparent;
    // rune-webp defaults to the file's ANIM background color (ffmpeg writes
    // 0xffffffff opaque white), so override it to transparent for parity.
    let file_background = info.background_color;
    decoder.set_background_color([0, 0, 0, 0]);
    let loop_info = match info.loop_count {
        WebpLoop::Forever => LoopInfo::Infinite,
        WebpLoop::Times(n) => LoopInfo::Plays(n.get() as u64),
    };
    let raw_loop = Some(format!("{:?}", info.loop_count));
    let meta = SourceMeta {
        width: info.width as usize,
        height: info.height as usize,
        total_frames: info.num_frames as usize,
        loop_info,
        raw_loop,
        notes: vec![format!(
            "rune-webp ANIM background_color={file_background:?} overridden to transparent [0,0,0,0] \
             (rune-image/libwebp clear dispose-background to transparent)"
        )],
    };
    collect_animation("rune-codecs", meta, started, opts, || {
        match decoder.next_composited(WebpAlphaMode::Straight) {
            None => Ok(None),
            Some(Err(e)) => Err(format!("rune-webp next_composited: {e}")),
            Some(Ok(frame)) => Ok(Some(RawFrame {
                width: frame.width as usize,
                height: frame.height as usize,
                pixels: frame.pixels,
                raw_duration_ms: frame.duration_ms as f64,
                rect: None,
                blend: None,
                dispose: None,
            })),
        }
    })
}

fn clear_rect(buffer: &mut [u8], width: usize, height: usize, rect: (u32, u32, u32, u32)) {
    let (x, y, w, h) = rect;
    let x0 = (x as usize).min(width);
    let y0 = (y as usize).min(height);
    let x1 = (x as usize + w as usize).min(width);
    let y1 = (y as usize + h as usize).min(height);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    for row in y0..y1 {
        let start = (row * width + x0) * 4;
        let end = (row * width + x1) * 4;
        buffer[start..end].fill(0);
    }
}

fn restore_rect(buffer: &mut [u8], source: &[u8], width: usize, height: usize, rect: (u32, u32, u32, u32)) {
    let (x, y, w, h) = rect;
    let x0 = (x as usize).min(width);
    let y0 = (y as usize).min(height);
    let x1 = (x as usize + w as usize).min(width);
    let y1 = (y as usize + h as usize).min(height);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    for row in y0..y1 {
        let start = (row * width + x0) * 4;
        let end = (row * width + x1) * 4;
        buffer[start..end].copy_from_slice(&source[start..end]);
    }
}

/// Straight-alpha Porter-Duff source-over matching `rune-image`'s ApngFrames /
/// `image::Rgba::blend` (f32 math).
fn blend_over(dst: &mut [u8; 4], src: [u8; 4]) {
    if src[3] == 0 {
        return;
    }
    if src[3] == 255 {
        *dst = src;
        return;
    }
    let bg_a = f32::from(dst[3]) / 255.0;
    let fg_a = f32::from(src[3]) / 255.0;
    let out_a = bg_a + fg_a - bg_a * fg_a;
    if out_a <= 0.0 {
        return;
    }
    let inv_out = 1.0 / out_a;
    let one_minus_fg = 1.0 - fg_a;
    for c in 0..3 {
        let bg = f32::from(dst[c]) / 255.0;
        let fg = f32::from(src[c]) / 255.0;
        let out_c = (fg * fg_a + bg * bg_a * one_minus_fg) * inv_out;
        dst[c] = (out_c.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    dst[3] = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
}

fn decode_apng_animation(path: &Path, bytes: Vec<u8>, opts: &DecodeOptions) -> Result<Animation, String> {
    let started = Instant::now();
    let mut decoder = ApngDecoder::new(&bytes, Default::default())
        .map_err(|e| format!("rune-codecs ApngDecoder::new: {e}"))?;
    let info = decoder.info().clone();
    let actl = decoder.animation_control();
    let width = info.width as usize;
    let height = info.height as usize;
    let loop_info = if actl.num_plays == 0 {
        LoopInfo::Infinite
    } else {
        LoopInfo::Plays(actl.num_plays as u64)
    };
    let meta = SourceMeta {
        width,
        height,
        total_frames: actl.num_frames as usize,
        loop_info,
        raw_loop: Some(format!("acTL num_plays={}", actl.num_plays)),
        notes: Vec::new(),
    };
    let canvas_len = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .ok_or("APNG canvas size overflow")?;
    let mut current = vec![0u8; canvas_len];
    let mut previous = vec![0u8; canvas_len];
    let mut dispose = DisposeOp::Background;
    let mut dispose_region: Option<(u32, u32, u32, u32)> = None;
    let _ = path;

    collect_animation("rune-codecs", meta, started, opts, || {
        // Apply previous frame's disposal (same state machine as rune-image's ApngFrames).
        match dispose {
            DisposeOp::None => previous.copy_from_slice(&current),
            DisposeOp::Background => {
                previous.copy_from_slice(&current);
                match dispose_region {
                    Some(rect) => clear_rect(&mut current, width, height, rect),
                    None => current.fill(0),
                }
            }
            DisposeOp::Previous => {
                if let Some(rect) = dispose_region {
                    restore_rect(&mut current, &previous, width, height, rect);
                }
            }
        }
        let frame = match decoder.next_frame(rune_codecs::AlphaMode::Straight) {
            Ok(Some(f)) => f,
            Ok(None) => return Ok(None),
            Err(e) => return Err(format!("rune-codecs ApngDecoder::next_frame: {e}")),
        };
        let fc = frame.control;
        dispose = fc.dispose_op;
        dispose_region = Some((fc.x_offset, fc.y_offset, fc.width, fc.height));
        let (fw, fh) = (fc.width as usize, fc.height as usize);
        let (ox, oy) = (fc.x_offset as usize, fc.y_offset as usize);
        if ox + fw > width || oy + fh > height {
            return Err("APNG frame rectangle exceeds canvas bounds".to_string());
        }
        let src = frame.pixels;
        if src.len() != fw * fh * 4 {
            return Err("APNG frame buffer size mismatch".to_string());
        }
        match fc.blend_op {
            BlendOp::Source => {
                for row in 0..fh {
                    let s = row * fw * 4;
                    let d = ((oy + row) * width + ox) * 4;
                    current[d..d + fw * 4].copy_from_slice(&src[s..s + fw * 4]);
                }
            }
            BlendOp::Over => {
                for row in 0..fh {
                    for col in 0..fw {
                        let si = (row * fw + col) * 4;
                        let di = ((oy + row) * width + (ox + col)) * 4;
                        let mut dst = [current[di], current[di + 1], current[di + 2], current[di + 3]];
                        let src_px = [src[si], src[si + 1], src[si + 2], src[si + 3]];
                        blend_over(&mut dst, src_px);
                        current[di..di + 4].copy_from_slice(&dst);
                    }
                }
            }
        }
        Ok(Some(RawFrame {
            width,
            height,
            pixels: current.clone(),
            raw_duration_ms: fc.delay_ms(),
            rect: Some((fc.x_offset, fc.y_offset, fc.width, fc.height)),
            blend: Some(format!("{:?}", fc.blend_op)),
            dispose: Some(format!("{:?}", fc.dispose_op)),
        }))
    })
}

pub fn decode_static(path: &Path) -> Result<RgbaFrame, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    match sniff_format(&bytes) {
        Some(crate::Format::WebP) => {
            let decoded = rune_webp::decode_rgba8(&bytes, WebpLimits::default())
                .map_err(|e| format!("rune-webp decode_rgba8: {e}"))?;
            RgbaFrame::new(
                decoded.info.width as usize,
                decoded.info.height as usize,
                decoded.pixels,
            )
        }
        _ => Err("rune-codecs static decode in this spike supports WebP only (use rune-image for APNG/PNG)".to_string()),
    }
}
