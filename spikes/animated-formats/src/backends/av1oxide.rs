//! Pure-Rust AVIF / animated AVIS decoder (`av1oxide` 0.6.2, BSD-2-Clause).

use std::path::Path;
use std::time::Instant;

use av1oxide::avif::{
    AvifSequenceDecoder, LoopCount as AvifLoop, decode_rgba8, parse_sequence_info,
};

use crate::rgba::RgbaFrame;
use crate::{Animation, DecodeOptions, Format, LoopInfo, RawFrame, SourceMeta, collect_animation, sniff_format};

pub fn decode_animation(path: &Path, opts: &DecodeOptions) -> Result<Animation, String> {
    let started = Instant::now();
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if sniff_format(&bytes) != Some(Format::Avif) {
        return Err("av1oxide backend supports AVIF only".to_string());
    }
    let info = parse_sequence_info(&bytes).map_err(|e| format!("av1oxide parse_sequence_info: {e:?}"))?;
    if info.frame_count <= 1 {
        return Err(format!(
            "av1oxide: AVIF is not animated (frame_count={})",
            info.frame_count
        ));
    }
    let loop_info = match info.repetition_count {
        AvifLoop::Infinite => LoopInfo::Infinite,
        // av1oxide documents Count(n) as extra repeats (0 = play once).
        AvifLoop::Count(n) => LoopInfo::Plays(u64::from(n) + 1),
    };
    let raw_loop = Some(format!("repetition_count={:?}", info.repetition_count));
    let meta = SourceMeta {
        width: info.width as usize,
        height: info.height as usize,
        total_frames: info.frame_count,
        loop_info,
        raw_loop,
        notes: vec![format!(
            "av1oxide sequence timescale={} duration_sec={:.3} has_alpha={}",
            info.timescale, info.duration_sec, info.has_alpha
        )],
    };
    let mut decoder = AvifSequenceDecoder::new(&bytes)
        .map_err(|e| format!("av1oxide AvifSequenceDecoder::new: {e:?}"))?;
    collect_animation("av1oxide", meta, started, opts, || {
        let frame = decoder
            .next_frame()
            .map_err(|e| format!("av1oxide next_frame: {e:?}"))?;
        let Some(frame) = frame else { return Ok(None) };
        let rgba = frame
            .image
            .to_rgba8()
            .map_err(|e| format!("av1oxide to_rgba8: {e:?}"))?;
        Ok(Some(RawFrame {
            width: rgba.width as usize,
            height: rgba.height as usize,
            pixels: rgba.pixels,
            raw_duration_ms: frame.duration_sec * 1000.0,
            rect: None,
            blend: None,
            dispose: None,
        }))
    })
}

pub fn decode_static(path: &Path) -> Result<RgbaFrame, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if sniff_format(&bytes) != Some(Format::Avif) {
        return Err("av1oxide backend supports AVIF only".to_string());
    }
    let image = decode_rgba8(&bytes).map_err(|e| format!("av1oxide decode_rgba8: {e:?}"))?;
    RgbaFrame::new(image.width as usize, image.height as usize, image.pixels)
}
