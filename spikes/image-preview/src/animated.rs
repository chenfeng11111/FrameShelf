//! Animated image decoding (GIF / animated WebP) with explicit frame
//! composition, disposal handling and the legacy limits:
//!   300 frames, 256 MB decoded frame budget, long edge 2048.

use std::path::Path;
use std::time::Instant;

use skia_safe::codec::codec_animation::DisposalMethod;
use skia_safe::codec::{FrameInfo, NO_FRAME, Options, Result as CodecResult, result_to_string};
use skia_safe::{AlphaType, ColorType, EncodedOrigin, ImageInfo};

use crate::codecs::open_codec;
use crate::rgba::{RgbaImage, apply_orientation, scale_premul, unpremultiply};

/// Legacy `AnimatedImageLoader` constants.
pub const MAX_FRAMES: usize = 300;
pub const FRAME_MEMORY_BUDGET: usize = 256 * 1024 * 1024;
pub const MAX_FRAME_EDGE: usize = 2048;
const BYTES_PER_PIXEL: usize = 4;
const MINIMUM_SCALE: f64 = 0.02;

/// Legacy `AnimatedImage` duration limits (milliseconds).
pub const MINIMUM_FRAME_MS: i32 = 20;
pub const SHORT_FRAME_MS: i32 = 100;
pub const MAXIMUM_FRAME_MS: i32 = 60_000;

#[derive(Clone, Debug)]
pub struct FrameMeta {
    pub index: usize,
    pub rect: (i32, i32, i32, i32),
    pub required_frame: i32,
    pub blend: String,
    pub disposal: String,
    pub raw_duration_ms: i32,
    /// Legacy `AnimatedImage.NormalizeDuration`: <20 ms -> 100 ms, capped at 60 s.
    pub duration_ms: i32,
}

pub struct AnimatedImage {
    pub format: String,
    pub is_animated: String,
    pub origin: EncodedOrigin,
    pub source_width: usize,
    pub source_height: usize,
    pub target_width: usize,
    pub target_height: usize,
    pub output_width: usize,
    pub output_height: usize,
    pub display_scale: f64,
    pub shrink_steps: usize,
    pub budget_exceeded_after_min_scale: bool,
    pub total_frames_on_disk: usize,
    pub kept_frames: usize,
    pub truncated: bool,
    pub repetition_count: Option<usize>,
    pub play_count: Option<usize>, // None = infinite
    pub cycle_ms: u64,
    pub frames: Vec<RgbaImage>,
    pub metas: Vec<FrameMeta>,
    pub total_frame_bytes: usize,
    pub decode_ms: f64,
    pub restore_bg_frames: usize,
    pub restore_previous_frames: usize,
    pub used_prior_frame: usize,
    pub used_skia_required_frame: usize,
}

fn normalize_duration(ms: i32) -> i32 {
    if ms < MINIMUM_FRAME_MS {
        SHORT_FRAME_MS
    } else {
        ms.min(MAXIMUM_FRAME_MS)
    }
}

/// Mirrors legacy `AnimatedImageLoader.GetTargetSize`.
fn target_size(
    width: usize,
    height: usize,
    max_pixels: usize,
    frame_count: usize,
) -> (usize, usize, f64, usize, bool) {
    let max_pixels = max_pixels.min(MAX_FRAME_EDGE).max(1);
    let mut scale = (max_pixels as f64 / width.max(height) as f64).min(1.0);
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
        if scale > MINIMUM_SCALE && (tw as f64) * (th as f64) * (frame_count as f64) > budget_pixels
        {
            scale *= 0.75;
            steps += 1;
        } else {
            break;
        }
    }
    let (tw, th) = size_for(scale);
    let exceeded = (tw as f64) * (th as f64) * (frame_count as f64) > budget_pixels;
    (tw, th, scale, steps, exceeded)
}

fn clear_rect(buffer: &mut [u8], width: usize, height: usize, rect: (i32, i32, i32, i32)) {
    let (l, t, r, b) = rect;
    let x0 = l.clamp(0, width as i32) as usize;
    let y0 = t.clamp(0, height as i32) as usize;
    let x1 = r.clamp(0, width as i32) as usize;
    let y1 = b.clamp(0, height as i32) as usize;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    for y in y0..y1 {
        let start = (y * width + x0) * 4;
        let end = (y * width + x1) * 4;
        buffer[start..end].fill(0);
    }
}

fn rect_tuple(fi: &FrameInfo) -> (i32, i32, i32, i32) {
    (fi.rect.left, fi.rect.top, fi.rect.right, fi.rect.bottom)
}

/// Pick `Options.prior_frame` so Skia draws only frame `i` over the canvas we
/// prepared explicitly. Skia requires the index to be in
/// `[required_frame, i)` and rejects frames whose disposal is RestorePrevious.
/// We pick the latest non-RestorePrevious frame in that range.
fn choose_prior_frame(i: usize, infos: &[FrameInfo]) -> Option<usize> {
    if i == 0 {
        return None;
    }
    let required = infos[i].required_frame;
    let lower = if required == NO_FRAME {
        0usize
    } else if required < 0 {
        return None;
    } else {
        required as usize
    };
    if lower >= i {
        return None;
    }
    for j in (lower..i).rev() {
        if infos[j].disposal_method != DisposalMethod::RestorePrevious {
            return Some(j);
        }
    }
    None
}

pub fn decode_animated(path: &Path, max_edge: usize) -> Result<AnimatedImage, String> {
    let started = Instant::now();

    let mut codec = open_codec(path)?;

    let format = format!("{:?}", codec.encoded_format());
    let origin = codec.origin();
    let info = codec.info();
    let src_w = info.width().max(0) as usize;
    let src_h = info.height().max(0) as usize;
    if src_w == 0 || src_h == 0 {
        return Err("image has zero dimensions".to_string());
    }

    let total_frames_on_disk = codec.get_frame_count();
    let is_animated = format!("{:?}", codec.is_animated());
    let repetition_count = codec.get_repetition_count();
    if total_frames_on_disk == 0 {
        return Err("codec reports zero frames".to_string());
    }
    let all_infos: Vec<FrameInfo> = (0..total_frames_on_disk)
        .filter_map(|index| codec.get_frame_info(index))
        .collect();
    let kept_frames = total_frames_on_disk.min(all_infos.len()).min(MAX_FRAMES);
    if kept_frames == 0 {
        return Err("no frame metadata available".to_string());
    }
    let truncated = kept_frames < total_frames_on_disk.min(all_infos.len());

    let (target_w, target_h, display_scale, shrink_steps, budget_exceeded) =
        target_size(src_w, src_h, max_edge, kept_frames);

    let play_count = match repetition_count {
        None => None, // infinite
        Some(n) => Some(n.saturating_add(1)),
    };

    let src_info = ImageInfo::new(
        (src_w as i32, src_h as i32),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    let row_bytes = src_w * 4;
    let buffer_len = row_bytes * src_h;
    // Premultiplied full-canvas composites.
    let mut canvas = vec![0u8; buffer_len];
    let mut work = vec![0u8; buffer_len];
    let mut restore_previous: Option<Vec<u8>> = None;

    let mut frames: Vec<RgbaImage> = Vec::with_capacity(kept_frames);
    let mut metas: Vec<FrameMeta> = Vec::with_capacity(kept_frames);
    let mut restore_bg_frames = 0usize;
    let mut restore_previous_frames = 0usize;
    let mut used_prior_frame = 0usize;
    let mut used_skia_required_frame = 0usize;
    let mut cycle_ms = 0u64;

    for i in 0..kept_frames {
        let fi = all_infos[i];

        // Apply the disposal of the previous frame to our explicit canvas.
        if i > 0 {
            let prev = all_infos[i - 1];
            match prev.disposal_method {
                DisposalMethod::Keep => {}
                DisposalMethod::RestoreBGColor => {
                    clear_rect(&mut canvas, src_w, src_h, rect_tuple(&prev));
                }
                DisposalMethod::RestorePrevious => {
                    if let Some(saved) = restore_previous.take() {
                        canvas.copy_from_slice(&saved);
                    } else {
                        canvas.fill(0);
                    }
                }
            }
        }

        // If this frame will restore to previous, remember the canvas as it is
        // before drawing this frame.
        if fi.disposal_method == DisposalMethod::RestorePrevious {
            restore_previous = Some(canvas.clone());
        } else {
            restore_previous = None;
        }

        work.copy_from_slice(&canvas);
        let prior = choose_prior_frame(i, &all_infos[..kept_frames]);
        let options = Options {
            frame_index: i,
            prior_frame: prior,
            ..Options::default()
        };
        let result = codec.get_pixels_with_options(&src_info, &mut work, row_bytes, Some(&options));
        if !matches!(result, CodecResult::Success | CodecResult::IncompleteInput) {
            return Err(format!(
                "frame {i} decode failed: {}",
                result_to_string(result)
            ));
        }
        if prior.is_some() {
            used_prior_frame += 1;
        } else {
            used_skia_required_frame += 1;
        }
        std::mem::swap(&mut canvas, &mut work);

        // Account for how the frame's disposal will be handled next round.
        match fi.disposal_method {
            DisposalMethod::Keep => {}
            DisposalMethod::RestoreBGColor => restore_bg_frames += 1,
            DisposalMethod::RestorePrevious => restore_previous_frames += 1,
        }

        // Snapshot the composite at the display size, straight alpha, upright.
        let mut premul_frame = if target_w == src_w && target_h == src_h {
            canvas.clone()
        } else {
            scale_premul(&canvas, src_w, src_h, target_w, target_h)?
        };
        unpremultiply(&mut premul_frame);
        let upright = apply_orientation(&premul_frame, target_w, target_h, origin);

        let raw_duration = fi.duration;
        let duration_ms = normalize_duration(raw_duration);
        cycle_ms += duration_ms.max(0) as u64;
        frames.push(upright);
        metas.push(FrameMeta {
            index: i,
            rect: rect_tuple(&fi),
            required_frame: fi.required_frame,
            blend: format!("{:?}", fi.blend),
            disposal: format!("{:?}", fi.disposal_method),
            raw_duration_ms: raw_duration,
            duration_ms,
        });
    }

    let output_width = frames[0].width;
    let output_height = frames[0].height;
    let total_frame_bytes: usize = frames.iter().map(|f| f.byte_len()).sum();
    let decode_ms = started.elapsed().as_secs_f64() * 1000.0;

    Ok(AnimatedImage {
        format,
        is_animated,
        origin,
        source_width: src_w,
        source_height: src_h,
        target_width: target_w,
        target_height: target_h,
        output_width,
        output_height,
        display_scale,
        shrink_steps,
        budget_exceeded_after_min_scale: budget_exceeded,
        total_frames_on_disk,
        kept_frames,
        truncated,
        repetition_count,
        play_count,
        cycle_ms,
        frames,
        metas,
        total_frame_bytes,
        decode_ms,
        restore_bg_frames,
        restore_previous_frames,
        used_prior_frame,
        used_skia_required_frame,
    })
}
