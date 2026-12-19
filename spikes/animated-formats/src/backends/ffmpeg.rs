//! ffmpeg / ffprobe subprocess fallback: frames are extracted as raw
//! straight-alpha RGBA8 (`-pix_fmt rgba -f rawvideo pipe:1`), timestamps via
//! `ffprobe -show_frames` (`duration_time`).

use std::path::Path;
use std::process::Command;
use std::time::Instant;

use crate::rgba::RgbaFrame;
use crate::{Animation, DecodeOptions, LoopInfo, RawFrame, SourceMeta, collect_animation};

#[derive(Clone, Debug)]
struct StreamInfo {
    index: usize,
    codec_name: String,
    width: usize,
    height: usize,
    nb_frames: Option<usize>,
    avg_frame_rate: String,
    video_ordinal: usize,
}

#[derive(Clone, Debug, Default)]
struct FrameTiming {
    pts_sec: Option<f64>,
    duration_sec: Option<f64>,
}

fn run_capture(program: &str, args: &[String]) -> Result<Vec<u8>, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("failed to spawn {program}: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "{program} failed (status {}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

fn probe_streams(path: &Path) -> Result<Vec<StreamInfo>, String> {
    let args: Vec<String> = vec![
        "-v".into(),
        "error".into(),
        "-select_streams".into(),
        "v".into(),
        "-show_entries".into(),
        "stream=index,codec_name,width,height,nb_frames,avg_frame_rate".into(),
        "-of".into(),
        "default=nw=1".into(),
        path.to_string_lossy().into_owned(),
    ];
    let out = run_capture("ffprobe", &args)?;
    let text = String::from_utf8_lossy(&out);
    let mut streams: Vec<StreamInfo> = Vec::new();
    let mut current: Option<StreamInfo> = None;
    let finish = |cur: &mut Option<StreamInfo>, streams: &mut Vec<StreamInfo>| {
        if let Some(mut s) = cur.take() {
            s.video_ordinal = streams.len();
            streams.push(s);
        }
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        if k == "index" {
            finish(&mut current, &mut streams);
            let index = v.parse::<usize>().map_err(|_| format!("bad ffprobe index: {v}"))?;
            current = Some(StreamInfo {
                index,
                codec_name: String::new(),
                width: 0,
                height: 0,
                nb_frames: None,
                avg_frame_rate: String::new(),
                video_ordinal: 0,
            });
        }
        if let Some(cur) = current.as_mut() {
            match k {
                "codec_name" => cur.codec_name = v.to_string(),
                "width" => cur.width = v.parse().unwrap_or(0),
                "height" => cur.height = v.parse().unwrap_or(0),
                "avg_frame_rate" => cur.avg_frame_rate = v.to_string(),
                "nb_frames" => cur.nb_frames = v.parse().ok(),
                _ => {}
            }
        }
    }
    finish(&mut current, &mut streams);
    if streams.is_empty() {
        return Err(format!("ffprobe found no video stream in {}", path.display()));
    }
    Ok(streams)
}

fn pick_animated_stream(streams: &[StreamInfo]) -> &StreamInfo {
    // Animated AVIF written by ffmpeg has a still primary-item stream (nb_frames=1)
    // plus an animation track (nb_frames=N). Prefer a stream with >1 known frames.
    streams
        .iter()
        .find(|s| s.nb_frames.is_some_and(|n| n > 1))
        .unwrap_or(&streams[0])
}

fn probe_frame_timings(path: &Path, video_ordinal: usize) -> Result<Vec<FrameTiming>, String> {
    let args: Vec<String> = vec![
        "-v".into(),
        "error".into(),
        "-select_streams".into(),
        format!("v:{video_ordinal}"),
        "-show_entries".into(),
        "frame=best_effort_timestamp_time,duration_time".into(),
        "-of".into(),
        "default=nw=1".into(),
        path.to_string_lossy().into_owned(),
    ];
    let out = run_capture("ffprobe", &args)?;
    let text = String::from_utf8_lossy(&out);
    let mut timings: Vec<FrameTiming> = Vec::new();
    let mut current = FrameTiming::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        match k {
            "best_effort_timestamp_time" => {
                if current.pts_sec.is_some() {
                    timings.push(std::mem::take(&mut current));
                }
                current.pts_sec = v.parse::<f64>().ok();
            }
            "duration_time" => {
                if current.pts_sec.is_some() && current.duration_sec.is_some() {
                    timings.push(std::mem::take(&mut current));
                }
                current.duration_sec = v.parse::<f64>().ok();
                if current.pts_sec.is_none() {
                    // duration-first ordering: the matching timestamp follows.
                    continue;
                }
            }
            _ => {}
        }
    }
    if current.pts_sec.is_some() || current.duration_sec.is_some() {
        timings.push(current);
    }
    Ok(timings)
}

fn extract_raw_frames(
    path: &Path,
    abs_stream_index: usize,
    width: usize,
    height: usize,
) -> Result<(Vec<u8>, f64), String> {
    let started = Instant::now();
    let args: Vec<String> = vec![
        "-v".into(),
        "error".into(),
        "-nostdin".into(),
        "-i".into(),
        path.to_string_lossy().into_owned(),
        "-map".into(),
        format!("0:{abs_stream_index}"),
        "-fps_mode".into(),
        "passthrough".into(),
        "-pix_fmt".into(),
        "rgba".into(),
        "-f".into(),
        "rawvideo".into(),
        "pipe:1".into(),
    ];
    let raw = run_capture("ffmpeg", &args)?;
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let frame_bytes = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .ok_or("frame size overflow")?;
    if frame_bytes == 0 || raw.len() % frame_bytes != 0 {
        return Err(format!(
            "ffmpeg rawvideo length {} is not a multiple of frame size {}x{}x4={}",
            raw.len(),
            width,
            height,
            frame_bytes
        ));
    }
    Ok((raw, elapsed_ms))
}

pub fn decode_animation(path: &Path, opts: &DecodeOptions) -> Result<Animation, String> {
    let started = Instant::now();
    let streams = probe_streams(path)?;
    let chosen = pick_animated_stream(&streams).clone();
    if chosen.width == 0 || chosen.height == 0 {
        return Err("ffprobe reported zero dimensions".to_string());
    }
    let timings = probe_frame_timings(path, chosen.video_ordinal)?;
    let (raw, ffmpeg_spawn_ms) = extract_raw_frames(path, chosen.index, chosen.width, chosen.height)?;
    let frame_bytes = chosen.width * chosen.height * 4;
    let frame_count = raw.len() / frame_bytes;
    let total_frames = frame_count.max(timings.len()).max(1);
    let mut notes = vec![
        format!(
            "ffmpeg stream index={} codec={} avg_frame_rate={} ffmpeg_decode_process_ms={:.2} ffprobe_timing_entries={} raw_frames={}",
            chosen.index,
            chosen.codec_name,
            chosen.avg_frame_rate,
            ffmpeg_spawn_ms,
            timings.len(),
            frame_count
        ),
        "ffmpeg/ffprobe do not expose animation loop count".to_string(),
    ];
    // ffmpeg's APNG demuxer rewrites a 0/1 fcTL delay to ~66.67 ms (1/15 s),
    // whereas image/rune-codecs report 0 ms (legacy -> 100 ms). Parse fcTL
    // delays directly for APNG files so timing matches the container.
    let mut apng_delays: Vec<f64> = Vec::new();
    if let Ok(bytes) = std::fs::read(path) {
        if crate::sniff_format(&bytes) == Some(crate::Format::Png) {
            let delays = crate::apng_frame_delays_ms(&bytes);
            if delays.len() == frame_count {
                let ffprobe_zero_delay = timings
                    .iter()
                    .zip(delays.iter())
                    .find(|(t, d)| {
                        **d == 0.0
                            && t.duration_sec
                                .is_some_and(|s| (s * 1000.0 - 66.667).abs() < 0.5)
                    })
                    .map(|(t, _)| t.duration_sec.unwrap_or(0.0) * 1000.0);
                if let Some(ffmpeg_ms) = ffprobe_zero_delay {
                    notes.push(format!(
                        "ffprobe reported {ffmpeg_ms:.3} ms for a 0 ms fcTL delay; using raw fcTL delays parsed from PNG"
                    ));
                }
                apng_delays = delays;
            }
        }
    }
    let meta = SourceMeta {
        width: chosen.width,
        height: chosen.height,
        total_frames,
        loop_info: LoopInfo::Unknown,
        raw_loop: None,
        notes,
    };
    let mut index = 0usize;
    collect_animation("ffmpeg", meta, started, opts, || {
        if index >= frame_count {
            return Ok(None);
        }
        let offset = index * frame_bytes;
        let pixels = raw[offset..offset + frame_bytes].to_vec();
        let raw_duration_ms = apng_delays.get(index).copied().unwrap_or_else(|| {
            timings
                .get(index)
                .and_then(|t| t.duration_sec)
                .map(|s| s * 1000.0)
                .unwrap_or(0.0)
        });
        index += 1;
        Ok(Some(RawFrame {
            width: chosen.width,
            height: chosen.height,
            pixels,
            raw_duration_ms,
            rect: None,
            blend: None,
            dispose: None,
        }))
    })
}

pub fn decode_static(path: &Path) -> Result<RgbaFrame, String> {
    let streams = probe_streams(path)?;
    let chosen = &streams[0];
    if chosen.width == 0 || chosen.height == 0 {
        return Err("ffprobe reported zero dimensions".to_string());
    }
    let (raw, _) = extract_raw_frames(path, chosen.index, chosen.width, chosen.height)?;
    let frame_bytes = chosen.width * chosen.height * 4;
    if raw.len() < frame_bytes {
        return Err("ffmpeg produced no frame data".to_string());
    }
    RgbaFrame::new(
        chosen.width,
        chosen.height,
        raw[..frame_bytes].to_vec(),
    )
}
