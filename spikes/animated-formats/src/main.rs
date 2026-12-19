//! CLI for the animated-formats spike: decode, static decode, and
//! pixel-by-pixel comparison against another backend (e.g. ffmpeg).

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use animated_formats::backends::{Backend, decode_animation, decode_static};
use animated_formats::mem;
use animated_formats::rgba::{diff_rgba, write_png};
use animated_formats::{Animation, DecodeOptions, apng_header, sniff_format, webp_header};

const HELP: &str = "\
animated-formats - WebP / APNG / AVIF animated decoding spike

USAGE:
    animated-formats decode <BACKEND> <FILE> [--max-edge <N>] [--native] [--out-dir <DIR>] [--iters <N>]
    animated-formats static <BACKEND> <FILE> [--out <PNG>] [--iters <N>]
    animated-formats compare <BACKEND_A> <BACKEND_B> <FILE> [--tolerance <N>] [--legacy] [--max-edge <N>]
    animated-formats info <FILE>
    animated-formats --help

BACKENDS:
    rune-image   rune-image ImageCache/Image public API (pinned Rune revision)
    rune-codecs  rune-webp + rune-codecs PNG/APNG directly (pinned Rune revision)
    image        image 0.25.10 (image-webp + png APNG)
    webp-ffi     webp 0.3.1 / libwebp-sys 0.9.x FFI (WebP only)
    av1oxide     av1oxide 0.6.2 pure-Rust AVIF/AVIS (AVIF only)
    ffmpeg       ffmpeg/ffprobe subprocess (rawvideo rgba + ffprobe timings)

OPTIONS:
    --max-edge <N>  Legacy long-edge limit (clamped to 2048; default 2048).
    --native        Disable legacy 300-frame cap, 256 MiB budget shrink and
                    long-edge scaling (compare at native resolution).
    --out-dir <DIR> Write decoded frames as frame_0000.png ...
    --out <PNG>     (static) Write decoded RGBA8 pixels to PNG.
    --tolerance <N> (compare) allowed per-channel difference, default 0.
    --legacy        (compare) apply legacy limits instead of --native.
    --iters <N>     Repeat decode N times in-process and print min/avg/max.
    --help, -h      Show this help.
";

struct Parsed {
    command: String,
    positional: Vec<PathBuf>,
    max_edge: Option<usize>,
    out: Option<PathBuf>,
    out_dir: Option<PathBuf>,
    tolerance: usize,
    iters: Option<usize>,
    native: bool,
    legacy: bool,
    help: bool,
}

fn parse_args() -> Result<Parsed, String> {
    let mut it = env::args_os().skip(1);
    let command = match it.next() {
        Some(c) => c.to_string_lossy().into_owned(),
        None => {
            return Ok(Parsed {
                command: String::new(),
                positional: Vec::new(),
                max_edge: None,
                out: None,
                out_dir: None,
                tolerance: 0,
                iters: None,
                native: false,
                legacy: false,
                help: true,
            });
        }
    };
    let mut parsed = Parsed {
        command: command.clone(),
        positional: Vec::new(),
        max_edge: None,
        out: None,
        out_dir: None,
        tolerance: 0,
        iters: None,
        native: false,
        legacy: false,
        help: command == "--help" || command == "-h",
    };
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        match text.as_str() {
            "--help" | "-h" => parsed.help = true,
            "--native" => parsed.native = true,
            "--legacy" => parsed.legacy = true,
            "--out" => {
                let value = it.next().ok_or("--out requires a path")?;
                parsed.out = Some(PathBuf::from(value));
            }
            "--out-dir" => {
                let value = it.next().ok_or("--out-dir requires a path")?;
                parsed.out_dir = Some(PathBuf::from(value));
            }
            "--max-edge" => {
                let value = it.next().ok_or("--max-edge requires a number")?;
                let number = value
                    .to_string_lossy()
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --max-edge: {value:?}"))?;
                parsed.max_edge = Some(number);
            }
            _ if text.starts_with("--max-edge=") => {
                let number = text["--max-edge=".len()..]
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --max-edge: {text}"))?;
                parsed.max_edge = Some(number);
            }
            "--tolerance" => {
                let value = it.next().ok_or("--tolerance requires a number")?;
                parsed.tolerance = value
                    .to_string_lossy()
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --tolerance: {value:?}"))?;
            }
            "--iters" => {
                let value = it.next().ok_or("--iters requires a number")?;
                parsed.iters = Some(
                    value
                        .to_string_lossy()
                        .parse::<usize>()
                        .map_err(|_| format!("invalid --iters: {value:?}"))?,
                );
            }
            _ if text.starts_with('-') => return Err(format!("unknown option: {text}")),
            _ => parsed.positional.push(PathBuf::from(arg)),
        }
    }
    Ok(parsed)
}

fn format_durations(raw: &[f64], norm: &[i64]) -> String {
    let raw_s: Vec<String> = raw
        .iter()
        .map(|v| {
            if (v - v.round()).abs() < 1e-6 {
                format!("{:.0}", v)
            } else {
                format!("{v:.3}")
            }
        })
        .collect();
    let norm_s: Vec<String> = norm.iter().map(|v| v.to_string()).collect();
    format!("raw=[{}] normalized=[{}]", raw_s.join(","), norm_s.join(","))
}

fn print_animation(anim: &Animation, out_dir: Option<&Path>) -> Result<(), String> {
    println!("backend: {}", anim.backend);
    println!(
        "source: {}x{}  target: {}x{} (scale={:.4}, shrink_steps={})  output: {}x{}",
        anim.source_width,
        anim.source_height,
        anim.target_width,
        anim.target_height,
        anim.scale,
        anim.shrink_steps,
        anim.output_width,
        anim.output_height
    );
    println!(
        "frames_on_disk: {}  kept: {}  truncated_at_300: {}  cycle_ms: {}  loop: {}  budget_exceeded_after_min_scale: {}",
        anim.total_frames_on_disk,
        anim.kept_frames,
        anim.truncated_at_300,
        anim.cycle_ms,
        anim.loop_info.label(),
        anim.budget_exceeded_after_min_scale
    );
    if let Some(raw_loop) = &anim.raw_loop {
        println!("raw_loop: {raw_loop}");
    }
    println!(
        "memory: total={} bytes ({:.2} MiB)  frame_bytes={}  budget={} bytes ({:.0} MiB)",
        anim.total_frame_bytes,
        mem::mib(anim.total_frame_bytes),
        anim.frames.first().map(|f| f.pixels.len()).unwrap_or(0),
        animated_formats::FRAME_MEMORY_BUDGET,
        mem::mib(animated_formats::FRAME_MEMORY_BUDGET)
    );
    println!("decode_ms: {:.3}", anim.decode_ms);
    let raw: Vec<f64> = anim.frames.iter().map(|f| f.raw_duration_ms).collect();
    let norm: Vec<i64> = anim.frames.iter().map(|f| f.duration_ms).collect();
    println!("frame_durations_ms: {}", format_durations(&raw, &norm));
    for (i, frame) in anim.frames.iter().enumerate() {
        let extra = match (&frame.rect, &frame.blend, &frame.dispose) {
            (Some(rect), blend, dispose) => format!(
                " rect=({},{},{},{}) blend={} dispose={}",
                rect.0,
                rect.1,
                rect.2,
                rect.3,
                blend.as_deref().unwrap_or("?"),
                dispose.as_deref().unwrap_or("?")
            ),
            _ => String::new(),
        };
        println!(
            "  frame {:03}: raw={:.3}ms -> {}ms size={}x{}{}",
            i,
            frame.raw_duration_ms,
            frame.duration_ms,
            frame.width,
            frame.height,
            extra
        );
    }
    for note in &anim.notes {
        println!("note: {note}");
    }
    if let Some(dir) = out_dir {
        std::fs::create_dir_all(dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
        for (index, frame) in anim.frames.iter().enumerate() {
            let out = dir.join(format!("frame_{index:04}.png"));
            let image = animated_formats::rgba::RgbaFrame::new(frame.width, frame.height, frame.pixels.clone())?;
            write_png(&out, &image)?;
        }
        println!("frames_written: {} PNG files to {}", anim.frames.len(), dir.display());
    }
    Ok(())
}

fn summarize_times(label: &str, times: &mut [f64]) {
    if times.is_empty() {
        return;
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let min = times[0];
    let max = *times.last().unwrap();
    let avg = times.iter().sum::<f64>() / times.len() as f64;
    println!(
        "bench {label}: iters={} min={:.3}ms avg={:.3}ms max={:.3}ms",
        times.len(),
        min,
        avg,
        max
    );
}

fn cmd_decode(parsed: &Parsed) -> Result<(), String> {
    let [backend_s, file] = parsed.positional.as_slice() else {
        return Err("decode requires <BACKEND> <FILE>".to_string());
    };
    let backend = Backend::parse(&backend_s.to_string_lossy())?;
    let opts = if parsed.native {
        DecodeOptions::native()
    } else {
        DecodeOptions::legacy(parsed.max_edge.unwrap_or(animated_formats::MAX_FRAME_EDGE))
    };
    let anim = decode_animation(backend, file, &opts)?;
    print_animation(&anim, parsed.out_dir.as_deref())?;
    if let Some(iters) = parsed.iters {
        let iters = iters.max(1);
        let mut times = Vec::with_capacity(iters);
        for _ in 0..iters {
            let t = Instant::now();
            let _ = decode_animation(backend, file, &opts)?;
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        summarize_times("decode (wall, incl. file read)", &mut times);
    }
    println!("{}", mem::memory_peak_line());
    Ok(())
}

fn cmd_static(parsed: &Parsed) -> Result<(), String> {
    let [backend_s, file] = parsed.positional.as_slice() else {
        return Err("static requires <BACKEND> <FILE>".to_string());
    };
    let backend = Backend::parse(&backend_s.to_string_lossy())?;
    let t = Instant::now();
    let frame = decode_static(backend, file)?;
    let decode_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!("backend: {}", backend.name());
    println!(
        "output: {}x{} straight-alpha RGBA8 bytes={} ({:.2} MiB)",
        frame.width,
        frame.height,
        frame.byte_len(),
        mem::mib(frame.byte_len())
    );
    println!("decode_ms: {decode_ms:.3}");
    println!("{}", mem::memory_peak_line());
    if let Some(out) = &parsed.out {
        write_png(out, &frame)?;
        println!("png_out: {}", out.display());
    }
    if let Some(iters) = parsed.iters {
        let iters = iters.max(1);
        let mut times = Vec::with_capacity(iters);
        for _ in 0..iters {
            let t = Instant::now();
            let _ = decode_static(backend, file)?;
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        summarize_times("static decode (wall, incl. file read)", &mut times);
    }
    Ok(())
}

fn cmd_compare(parsed: &Parsed) -> Result<(), String> {
    let [a_s, b_s, file] = parsed.positional.as_slice() else {
        return Err("compare requires <BACKEND_A> <BACKEND_B> <FILE>".to_string());
    };
    let a_backend = Backend::parse(&a_s.to_string_lossy())?;
    let b_backend = Backend::parse(&b_s.to_string_lossy())?;
    let opts = if parsed.legacy {
        DecodeOptions::legacy(parsed.max_edge.unwrap_or(animated_formats::MAX_FRAME_EDGE))
    } else {
        DecodeOptions::native()
    };
    let a = decode_animation(a_backend, file, &opts)?;
    let b = decode_animation(b_backend, file, &opts)?;
    println!(
        "compare: file={} a={} b={} tolerance={} mode={}",
        file.display(),
        a_backend.name(),
        b_backend.name(),
        parsed.tolerance,
        if parsed.legacy { "legacy" } else { "native" }
    );
    println!(
        "frames: a={} (disk {}) b={} (disk {})",
        a.kept_frames, a.total_frames_on_disk, b.kept_frames, b.total_frames_on_disk
    );
    let a_norm: Vec<i64> = a.frames.iter().map(|f| f.duration_ms).collect();
    let b_norm: Vec<i64> = b.frames.iter().map(|f| f.duration_ms).collect();
    println!("durations_normalized: a={:?} b={:?} equal={}", a_norm, b_norm, a_norm == b_norm);
    let a_raw: Vec<f64> = a.frames.iter().map(|f| f.raw_duration_ms).collect();
    let b_raw: Vec<f64> = b.frames.iter().map(|f| f.raw_duration_ms).collect();
    println!("durations_raw_ms: a={:?} b={:?}", a_raw, b_raw);
    println!(
        "loop: a={} b={}  raw_a={:?} raw_b={:?}",
        a.loop_info.label(),
        b.loop_info.label(),
        a.raw_loop,
        b.raw_loop
    );
    let common = a.kept_frames.min(b.kept_frames);
    let mut total_pixels = 0usize;
    let mut total_diff = 0usize;
    let mut total_mismatch = 0usize;
    let mut max_delta = 0usize;
    let mut frame_mismatches = 0usize;
    for i in 0..common {
        let fa = &a.frames[i];
        let fb = &b.frames[i];
        if fa.width != fb.width || fa.height != fb.height {
            println!(
                "  frame {i:03}: SIZE_DIFF a={}x{} b={}x{}",
                fa.width, fa.height, fb.width, fb.height
            );
            frame_mismatches += 1;
            continue;
        }
        let stats = diff_rgba(&fa.pixels, &fb.pixels, parsed.tolerance)?;
        total_pixels += stats.total_pixels;
        total_diff += stats.differing_pixels;
        total_mismatch += stats.mismatched_pixels;
        max_delta = max_delta.max(stats.max_channel_delta);
        if stats.mismatched_pixels > 0 {
            frame_mismatches += 1;
        }
        println!(
            "  frame {i:03}: pixels={} differing={} mismatched(>tol)={} max_delta={}",
            stats.total_pixels,
            stats.differing_pixels,
            stats.mismatched_pixels,
            stats.max_channel_delta
        );
        if let Some((idx, pa, pb)) = stats.first_mismatch {
            println!(
                "    first_mismatch pixel={idx} ({},{}) a={pa:?} b={pb:?}",
                idx % fa.width,
                idx / fa.width
            );
        }
    }
    let identical = a.kept_frames == b.kept_frames
        && frame_mismatches == 0
        && total_mismatch == 0
        && a_norm == b_norm;
    println!(
        "summary: frames_compared={} total_pixels={} differing_pixels={} mismatched_pixels(>tol)={} max_channel_delta={} duration_equal={} identical={} ",
        common, total_pixels, total_diff, total_mismatch, max_delta, a_norm == b_norm, identical
    );
    Ok(())
}

fn cmd_info(file: &Path) -> Result<(), String> {
    let bytes = std::fs::read(file).map_err(|e| format!("read {}: {e}", file.display()))?;
    println!("file: {} ({} bytes)", file.display(), bytes.len());
    let fmt = sniff_format(&bytes);
    println!("sniffed_format: {fmt:?}");
    if let Some(h) = webp_header(&bytes) {
        println!(
            "webp: {}x{} animated={} anim_frames={} loop_count={:?} background_rgba={:?}",
            h.width, h.height, h.animated, h.frames, h.loop_count, h.background_rgba
        );
    }
    if let Some(h) = apng_header(&bytes) {
        println!(
            "apng: {}x{} frames={} num_plays={}",
            h.width, h.height, h.frames, h.num_plays
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    let parsed = match parse_args() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    if parsed.help || parsed.command.is_empty() {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let result = match parsed.command.as_str() {
        "decode" => cmd_decode(&parsed),
        "static" => cmd_static(&parsed),
        "compare" => cmd_compare(&parsed),
        "info" => match parsed.positional.as_slice() {
            [file] => cmd_info(file),
            _ => Err("info requires exactly one file".to_string()),
        },
        other => Err(format!("unknown command: {other}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}
