//! Spike: animated WebP / APNG / AVIF decoding via Rune, `image`, libwebp FFI,
//! pure-Rust AV1 (`av1oxide`) and ffmpeg subprocess, with shared legacy limits.

pub mod backends;
pub mod mem;
pub mod rgba;

use std::time::Instant;

use rgba::{RgbaFrame, scale_rgba_premul};

/// Legacy `AnimatedImageLoader` constants.
pub const MAX_FRAMES: usize = 300;
pub const FRAME_MEMORY_BUDGET: usize = 256 * 1024 * 1024;
pub const MAX_FRAME_EDGE: usize = 2048;
const BYTES_PER_PIXEL: usize = 4;
const MINIMUM_SCALE: f64 = 0.02;

/// Legacy `AnimatedImage.NormalizeDuration` limits (milliseconds).
pub const MINIMUM_FRAME_MS: f64 = 20.0;
pub const SHORT_FRAME_MS: i64 = 100;
pub const MAXIMUM_FRAME_MS: i64 = 60_000;

/// Legacy `AnimatedImage.NormalizeDuration`: `< 20 ms` -> 100 ms, cap at 60 s.
///
/// Fractional container timestamps (APNG rational delays, AVIF track
/// durations) are rounded to the nearest integer millisecond first.
pub fn normalize_duration_ms(raw_ms: f64) -> i64 {
    if !raw_ms.is_finite() {
        return SHORT_FRAME_MS;
    }
    let rounded = raw_ms.round() as i64;
    if raw_ms < MINIMUM_FRAME_MS || rounded < 20 {
        SHORT_FRAME_MS
    } else {
        rounded.min(MAXIMUM_FRAME_MS)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TargetSize {
    pub width: usize,
    pub height: usize,
    pub scale: f64,
    pub shrink_steps: usize,
    pub budget_exceeded_after_min_scale: bool,
}

/// Mirrors legacy `AnimatedImageLoader.GetTargetSize` (and the earlier
/// `image-preview` spike): long edge cap `min(max_edge, 2048)`, then shrink by
/// 0.75 steps while decoded RGBA frames exceed the 256 MiB budget (down to a
/// minimum scale of 0.02; never truncates frames).
pub fn target_size(width: usize, height: usize, max_edge: usize, frame_count: usize) -> TargetSize {
    let max_pixels = max_edge.min(MAX_FRAME_EDGE).max(1);
    let mut scale = (max_pixels as f64 / width.max(height).max(1) as f64).min(1.0);
    let budget_pixels = FRAME_MEMORY_BUDGET as f64 / BYTES_PER_PIXEL as f64;
    let mut steps = 0usize;

    let size_for = |s: f64| -> (usize, usize) {
        (
            ((width as f64 * s).round() as usize).max(1),
            ((height as f64 * s).round() as usize).max(1),
        )
    };

    loop {
        let (tw, th) = size_for(scale);
        if scale > MINIMUM_SCALE
            && (tw as f64) * (th as f64) * (frame_count as f64) > budget_pixels
        {
            scale *= 0.75;
            steps += 1;
        } else {
            break;
        }
    }
    let (tw, th) = size_for(scale);
    let exceeded = (tw as f64) * (th as f64) * (frame_count as f64) > budget_pixels;
    TargetSize {
        width: tw,
        height: th,
        scale,
        shrink_steps: steps,
        budget_exceeded_after_min_scale: exceeded,
    }
}

#[derive(Clone, Debug)]
pub struct DecodeOptions {
    /// Legacy long-edge limit (clamped to 2048). Ignored when `native` is true.
    pub max_edge: usize,
    /// When true: no 300-frame cap, no 256 MiB shrink budget, no long-edge
    /// scaling. Used for pixel-exact cross-decoder comparisons at native size.
    pub native: bool,
}

impl DecodeOptions {
    pub fn legacy(max_edge: usize) -> Self {
        Self { max_edge, native: false }
    }
    pub fn legacy_default() -> Self {
        Self::legacy(MAX_FRAME_EDGE)
    }
    pub fn native() -> Self {
        Self { max_edge: MAX_FRAME_EDGE, native: true }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoopInfo {
    Infinite,
    /// Total number of plays (for formats whose field counts extra repeats,
    /// the backend already adds 1 here).
    Plays(u64),
    /// Codec/API does not expose loop count.
    Unknown,
}

impl LoopInfo {
    pub fn label(&self) -> String {
        match self {
            LoopInfo::Infinite => "infinite".to_string(),
            LoopInfo::Plays(n) => format!("plays={n}"),
            LoopInfo::Unknown => "unknown".to_string(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RawFrame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
    pub raw_duration_ms: f64,
    pub rect: Option<(u32, u32, u32, u32)>,
    pub blend: Option<String>,
    pub dispose: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SourceMeta {
    pub width: usize,
    pub height: usize,
    pub total_frames: usize,
    pub loop_info: LoopInfo,
    pub raw_loop: Option<String>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct DecodedFrame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
    pub raw_duration_ms: f64,
    pub duration_ms: i64,
    pub rect: Option<(u32, u32, u32, u32)>,
    pub blend: Option<String>,
    pub dispose: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Animation {
    pub backend: &'static str,
    pub source_width: usize,
    pub source_height: usize,
    pub target_width: usize,
    pub target_height: usize,
    pub output_width: usize,
    pub output_height: usize,
    pub scale: f64,
    pub shrink_steps: usize,
    pub budget_exceeded_after_min_scale: bool,
    pub total_frames_on_disk: usize,
    pub kept_frames: usize,
    pub truncated_at_300: bool,
    pub loop_info: LoopInfo,
    pub raw_loop: Option<String>,
    pub cycle_ms: u64,
    pub total_frame_bytes: usize,
    pub decode_ms: f64,
    pub frames: Vec<DecodedFrame>,
    pub notes: Vec<String>,
}

/// Runs a backend frame producer through the shared legacy limits, duration
/// normalization and premultiplied downscale.
pub fn collect_animation<F>(
    backend: &'static str,
    meta: SourceMeta,
    started: Instant,
    opts: &DecodeOptions,
    mut next: F,
) -> Result<Animation, String>
where
    F: FnMut() -> Result<Option<RawFrame>, String>,
{
    if meta.width == 0 || meta.height == 0 {
        return Err("image has zero dimensions".to_string());
    }
    let total = meta.total_frames.max(1);
    let max_kept = if opts.native { usize::MAX } else { MAX_FRAMES };
    let expected_kept = total.min(max_kept);
    let target = if opts.native {
        TargetSize {
            width: meta.width,
            height: meta.height,
            scale: 1.0,
            shrink_steps: 0,
            budget_exceeded_after_min_scale: false,
        }
    } else {
        target_size(meta.width, meta.height, opts.max_edge, expected_kept)
    };

    let mut frames: Vec<DecodedFrame> = Vec::with_capacity(expected_kept.min(512));
    let mut cycle_ms = 0u64;
    for _ in 0..expected_kept {
        let Some(raw) = next()? else { break };
        let raw_duration_ms = raw.raw_duration_ms;
        let duration_ms = normalize_duration_ms(raw_duration_ms);
        let (pixels, width, height) = if raw.width == target.width && raw.height == target.height {
            (raw.pixels, raw.width, raw.height)
        } else {
            let scaled = scale_rgba_premul(
                &raw.pixels,
                raw.width,
                raw.height,
                target.width,
                target.height,
            )?;
            (scaled, target.width, target.height)
        };
        cycle_ms += duration_ms.max(0) as u64;
        frames.push(DecodedFrame {
            width,
            height,
            pixels,
            raw_duration_ms,
            duration_ms,
            rect: raw.rect,
            blend: raw.blend,
            dispose: raw.dispose,
        });
    }
    if frames.is_empty() {
        return Err("no frames decoded".to_string());
    }
    let kept_frames = frames.len();
    let truncated_at_300 = !opts.native && total > MAX_FRAMES && kept_frames == MAX_FRAMES;
    let total_frame_bytes: usize = frames.iter().map(|f| f.pixels.len()).sum();
    let output_width = frames[0].width;
    let output_height = frames[0].height;
    let mut notes = meta.notes;
    if kept_frames < expected_kept {
        notes.push(format!(
            "decoder produced {kept_frames} of {expected_kept} expected frames"
        ));
    }
    let decode_ms = started.elapsed().as_secs_f64() * 1000.0;
    Ok(Animation {
        backend,
        source_width: meta.width,
        source_height: meta.height,
        target_width: target.width,
        target_height: target.height,
        output_width,
        output_height,
        scale: target.scale,
        shrink_steps: target.shrink_steps,
        budget_exceeded_after_min_scale: target.budget_exceeded_after_min_scale,
        total_frames_on_disk: total,
        kept_frames,
        truncated_at_300,
        loop_info: meta.loop_info,
        raw_loop: meta.raw_loop,
        cycle_ms,
        total_frame_bytes,
        decode_ms,
        frames,
        notes,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    WebP,
    Png,
    Avif,
}

pub fn sniff_format(bytes: &[u8]) -> Option<Format> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(Format::WebP);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(Format::Png);
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brands = &bytes[8..bytes.len().min(64)];
        if brands.windows(4).any(|w| w == b"avif" || w == b"avis") {
            return Some(Format::Avif);
        }
    }
    None
}

#[derive(Clone, Debug)]
pub struct WebpHeader {
    pub width: usize,
    pub height: usize,
    pub animated: bool,
    pub frames: usize,
    /// Raw 16-bit ANIM loop count as written in the file.
    pub loop_count: Option<u16>,
    /// Raw ANIM background bytes converted to `[R, G, B, A]` from wire `[B, G, R, A]`.
    pub background_rgba: Option<[u8; 4]>,
}

fn read_u24_le(bytes: &[u8], offset: usize) -> Option<usize> {
    let b = bytes.get(offset..offset + 3)?;
    Some(b[0] as usize | ((b[1] as usize) << 8) | ((b[2] as usize) << 16))
}

/// Parses the WebP RIFF container header (VP8X, ANIM, ANMF count).
pub fn webp_header(bytes: &[u8]) -> Option<WebpHeader> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    let mut pos = 12usize;
    let mut width = 0usize;
    let mut height = 0usize;
    let mut has_vp8x = false;
    let mut animated = false;
    let mut frames = 0usize;
    let mut loop_count = None;
    let mut background_rgba = None;
    while pos + 8 <= bytes.len() {
        let fourcc = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
        let data = pos + 8;
        let end = data.checked_add(size)?;
        if end > bytes.len() {
            break;
        }
        match fourcc {
            b"VP8X" if size >= 10 => {
                has_vp8x = true;
                width = read_u24_le(bytes, data + 4)? + 1;
                height = read_u24_le(bytes, data + 7)? + 1;
            }
            b"ANIM" if size >= 6 => {
                animated = true;
                let wire = [bytes[data], bytes[data + 1], bytes[data + 2], bytes[data + 3]];
                background_rgba = Some([wire[2], wire[1], wire[0], wire[3]]);
                loop_count = Some(u16::from_le_bytes([bytes[data + 4], bytes[data + 5]]));
            }
            b"ANMF" => frames += 1,
            _ => {}
        }
        pos = end + (size & 1);
    }
    if !has_vp8x {
        return None;
    }
    Some(WebpHeader {
        width,
        height,
        animated: animated && frames > 0,
        frames: if frames == 0 { 1 } else { frames },
        loop_count,
        background_rgba,
    })
}

#[derive(Clone, Debug)]
pub struct ApngHeader {
    pub width: usize,
    pub height: usize,
    pub frames: usize,
    pub num_plays: u32,
}

/// Raw per-frame APNG delays in milliseconds from `fcTL` chunks
/// (`delay_num * 1000 / delay_den`, `delay_den == 0` treated as 100).
pub fn apng_frame_delays_ms(bytes: &[u8]) -> Vec<f64> {
    let mut out = Vec::new();
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return out;
    }
    let mut pos = 8usize;
    while pos + 12 <= bytes.len() {
        let Some(len) = bytes
            .get(pos..pos + 4)
            .map(|b| u32::from_be_bytes(b.try_into().unwrap()) as usize)
        else {
            break;
        };
        let Some(kind) = bytes.get(pos + 4..pos + 8) else { break };
        let data = pos + 8;
        let Some(end) = data.checked_add(len) else { break };
        if end + 4 > bytes.len() {
            break;
        }
        if kind == b"fcTL" && len >= 26 {
            let num = u16::from_be_bytes([bytes[data + 20], bytes[data + 21]]);
            let den = u16::from_be_bytes([bytes[data + 22], bytes[data + 23]]);
            let den = if den == 0 { 100.0 } else { f64::from(den) };
            out.push(f64::from(num) * 1000.0 / den);
        } else if kind == b"IEND" {
            break;
        }
        pos = end + 4;
    }
    out
}

/// Parses PNG IHDR and APNG acTL (returns None if no acTL).
pub fn apng_header(bytes: &[u8]) -> Option<ApngHeader> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let mut pos = 8usize;
    let mut width = 0usize;
    let mut height = 0usize;
    let mut frames = None;
    let mut num_plays = 0u32;
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().ok()?) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let data = pos + 8;
        let end = data.checked_add(len)?;
        if end + 4 > bytes.len() {
            break;
        }
        match kind {
            b"IHDR" if len >= 8 => {
                width = u32::from_be_bytes(bytes[data..data + 4].try_into().ok()?) as usize;
                height = u32::from_be_bytes(bytes[data + 4..data + 8].try_into().ok()?) as usize;
            }
            b"acTL" if len >= 8 => {
                frames = Some(u32::from_be_bytes(bytes[data..data + 4].try_into().ok()?) as usize);
                num_plays = u32::from_be_bytes(bytes[data + 4..data + 8].try_into().ok()?);
            }
            b"IEND" => break,
            _ => {}
        }
        pos = end + 4;
    }
    Some(ApngHeader {
        width,
        height,
        frames: frames?,
        num_plays,
    })
}

/// Convenience wrapper matching the earlier spike's static output type.
pub fn static_from_parts(width: u32, height: u32, pixels: Vec<u8>) -> Result<RgbaFrame, String> {
    RgbaFrame::new(width as usize, height as usize, pixels)
}
