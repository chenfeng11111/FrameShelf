//! Spike: skia-safe image / animated image decoding and dHash fingerprints.

mod animated;
mod codecs;
mod fingerprint;
mod mem;
mod rgba;
mod static_image;

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
image-preview - skia-safe image preview spike (static decode, animated frames, dHash)

USAGE:
    image-preview info <FILE>
    image-preview static <FILE> [--out <PNG>] [--max-edge <N>]
    image-preview dhash <FILE> [<FILE>...]
    image-preview animate <FILE> [--out-dir <DIR>] [--max-edge <N>]
    image-preview diff <PNG_A> <PNG_B> [--tolerance <N>]
    image-preview bench <FILE> [--iters <N>]
    image-preview --help

COMMANDS:
    info      Show codec info, EXIF origin, frame count and frame metadata.
    static    Decode a still image with long-edge downsampling (default 4096)
              and EXIF orientation correction; print stats and optionally write
              the resulting straight-alpha RGBA8 pixels as a PNG.
    dhash     Compute the legacy ThumbnailFingerprint dHash (9x8 grayscale,
              64-bit, left>right neighbour) for each file; with 2+ files print
              pairwise Hamming distance, similarity percent and similar flag.
    animate   Decode GIF / animated WebP frames, compose them according to each
              frame's disposal method, apply the legacy limits (300 frames,
              256 MB frame budget, long edge 2048) and print stats; optionally
              write every kept frame as an upright RGBA PNG to --out-dir.
    diff      Compare two images pixel by pixel (RGBA, fully transparent pixels
              compare equal regardless of their RGB values). Used to cross-check
              composed frames against ffmpeg's decoder.
    bench     Run dHash, static decode and animated decode in-process N times
              (default 10) and print min/avg/max timing.

OPTIONS:
    --out <PNG>       (static) Write decoded RGBA pixels to this PNG path.
    --out-dir <DIR>   (animate) Write composed frames as frame_0000.png, ...
    --max-edge <N>    Long-edge limit in pixels (static default 4096, animate
                      default/max 2048).
    --tolerance <N>   (diff) Allowed per-channel difference, default 0.
    --iters <N>       (bench) Iteration count, default 10.
    --help, -h        Show this help.
";

struct Parsed {
    command: String,
    positional: Vec<PathBuf>,
    out: Option<PathBuf>,
    out_dir: Option<PathBuf>,
    max_edge: Option<usize>,
    tolerance: usize,
    iters: Option<usize>,
    help: bool,
}

fn parse_args() -> Result<Parsed, String> {
    let mut it = env::args_os().skip(1);
    let command = match it.next() {
        Some(c) => c.to_string_lossy().into_owned(),
        None => {
            return Ok(Parsed {
                command: String::new(),
                positional: vec![],
                out: None,
                out_dir: None,
                max_edge: None,
                tolerance: 0,
                iters: None,
                help: true,
            });
        }
    };
    let mut parsed = Parsed {
        command,
        positional: vec![],
        out: None,
        out_dir: None,
        max_edge: None,
        tolerance: 0,
        iters: None,
        help: false,
    };
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        match text.as_str() {
            "--help" | "-h" => parsed.help = true,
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

fn memory_line() -> String {
    match mem::process_memory() {
        Some((working, peak)) => format!(
            "working_set={:.1} MiB peak_working_set={:.1} MiB",
            mem::mib(working),
            mem::mib(peak)
        ),
        None => "working_set=unknown".to_string(),
    }
}

fn cmd_info(path: &Path) -> Result<(), String> {
    let decoders = codecs::all_decoders();
    let mut codec = codecs::open_codec(path)?;
    let info = codec.info();
    let origin = codec.origin();
    let frame_count = codec.get_frame_count();
    let is_animated = codec.is_animated();
    let repetition = codec.get_repetition_count();
    let half = codec.get_scaled_dimensions(0.5);
    let double = codec.get_scaled_dimensions(2.0);
    let format = codec.encoded_format();
    let decoders_available: Vec<&'static str> = decoders.iter().map(|d| d.id()).collect();

    println!("file: {}", path.display());
    println!("format: {format:?}");
    println!(
        "dimensions: {}x{}  color_type={:?} alpha_type={:?}",
        info.width(),
        info.height(),
        info.color_type(),
        info.alpha_type()
    );
    println!(
        "exif_origin: {origin:?}  swaps_width_height={}",
        origin.swaps_width_height()
    );
    println!(
        "frame_count: {frame_count}  is_animated: {is_animated:?}  repetition_count: {repetition:?}"
    );
    println!(
        "scaled_dimensions(0.5): {}x{}  scaled_dimensions(2.0): {}x{}",
        half.width, half.height, double.width, double.height
    );
    println!("decoders: {}", decoders_available.join(", "));
    for index in 0..frame_count {
        if let Some(fi) = codec.get_frame_info(index) {
            println!(
                "  frame {index}: rect=({},{},{},{}) duration={}ms blend={:?} disposal={:?} required_frame={}",
                fi.rect.left,
                fi.rect.top,
                fi.rect.right,
                fi.rect.bottom,
                fi.duration,
                fi.blend,
                fi.disposal_method,
                fi.required_frame
            );
        }
    }
    Ok(())
}

fn cmd_static(path: &Path, out: Option<&Path>, max_edge: usize) -> Result<(), String> {
    let decoded = static_image::decode_static(path, max_edge)?;
    println!("file: {}", path.display());
    println!(
        "source: {}x{}  exif_origin: {:?}  max_edge: {}",
        decoded.source_width, decoded.source_height, decoded.origin, max_edge
    );
    println!(
        "codec_sample_size: {}  decoded_dimensions: {}x{}  resized_to: {:?}",
        decoded.sample_size, decoded.decoded_width, decoded.decoded_height, decoded.resized_to
    );
    println!(
        "output: {}x{} RGBA8 straight_alpha bytes={} ({} MiB)",
        decoded.image.width,
        decoded.image.height,
        decoded.image.byte_len(),
        mem::mib(decoded.image.byte_len())
    );
    println!("decode_ms: {:.3}", decoded.decode_ms);
    if let Some(out) = out {
        rgba::write_png(out, &decoded.image)?;
        let size = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
        println!("png_out: {} ({} bytes)", out.display(), size);
    } else {
        println!("png_out: (skipped; pass --out <PNG>)");
    }
    println!("{}", memory_line());
    Ok(())
}

fn cmd_dhash(files: &[PathBuf]) -> Result<(), String> {
    if files.is_empty() {
        return Err("dhash requires at least one file".to_string());
    }
    let mut hashes: Vec<Option<u64>> = Vec::with_capacity(files.len());
    for file in files {
        let hash = fingerprint::try_compute_file(file);
        match hash {
            Some(h) => println!("dhash {} = 0x{h:016x}", file.display()),
            None => println!("dhash {} = <undecodable or missing>", file.display()),
        }
        hashes.push(hash);
    }
    println!(
        "bits={} max_similar_distance={} similarity_threshold={}%",
        fingerprint::HASH_BITS,
        fingerprint::MAX_SIMILAR_DISTANCE_BITS,
        fingerprint::similarity_threshold_percent()
    );
    for i in 0..files.len() {
        for j in (i + 1)..files.len() {
            if let (Some(a), Some(b)) = (hashes[i], hashes[j]) {
                let d = fingerprint::distance(a, b);
                let p = fingerprint::similarity_percent(a, b);
                let s = fingerprint::is_similar(a, b);
                println!(
                    "pair: {} vs {}: distance={} similarity={}% similar={}",
                    files[i].display(),
                    files[j].display(),
                    d,
                    p,
                    s
                );
            }
        }
    }
    Ok(())
}

fn cmd_animate(path: &Path, out_dir: Option<&Path>, max_edge: usize) -> Result<(), String> {
    let animated = animated::decode_animated(path, max_edge)?;
    println!("file: {}", path.display());
    println!(
        "format: {}  is_animated: {}  exif_origin: {:?}",
        animated.format, animated.is_animated, animated.origin
    );
    println!(
        "source: {}x{}  target: {}x{} (scale={:.4}, shrink_steps={})  output: {}x{}",
        animated.source_width,
        animated.source_height,
        animated.target_width,
        animated.target_height,
        animated.display_scale,
        animated.shrink_steps,
        animated.output_width,
        animated.output_height
    );
    println!(
        "frames_on_disk: {}  kept: {}  truncated_at_300: {}  cycle_ms: {}  repetition_count: {:?}  play_count: {}",
        animated.total_frames_on_disk,
        animated.kept_frames,
        animated.truncated,
        animated.cycle_ms,
        animated.repetition_count,
        match animated.play_count {
            Some(n) => n.to_string(),
            None => "infinite".to_string(),
        }
    );
    println!(
        "memory: frame={} bytes  total={} bytes ({:.2} MiB)  budget={} bytes ({:.0} MiB)  budget_exceeded_after_min_scale={}",
        animated.frames.first().map(|f| f.byte_len()).unwrap_or(0),
        animated.total_frame_bytes,
        mem::mib(animated.total_frame_bytes),
        animated::FRAME_MEMORY_BUDGET,
        mem::mib(animated::FRAME_MEMORY_BUDGET),
        animated.budget_exceeded_after_min_scale
    );
    println!(
        "composition: restore_bg_frames={} restore_previous_frames={} prior_frame_used={} skia_required_frame_used={}",
        animated.restore_bg_frames,
        animated.restore_previous_frames,
        animated.used_prior_frame,
        animated.used_skia_required_frame
    );
    println!("decode_ms: {:.3}", animated.decode_ms);
    for meta in &animated.metas {
        println!(
            "  frame {:02}: rect=({},{},{},{}) duration={}ms (raw={}ms) blend={} disposal={} required_frame={}",
            meta.index,
            meta.rect.0,
            meta.rect.1,
            meta.rect.2,
            meta.rect.3,
            meta.duration_ms,
            meta.raw_duration_ms,
            meta.blend,
            meta.disposal,
            meta.required_frame
        );
    }
    if let Some(dir) = out_dir {
        std::fs::create_dir_all(dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
        for (index, frame) in animated.frames.iter().enumerate() {
            let out = dir.join(format!("frame_{index:04}.png"));
            rgba::write_png(&out, frame)?;
        }
        println!(
            "frames_written: {} PNG files to {} ({}x{} RGBA8)",
            animated.frames.len(),
            dir.display(),
            animated.output_width,
            animated.output_height
        );
    }
    println!("{}", memory_line());
    Ok(())
}

fn cmd_diff(a: &Path, b: &Path, tolerance: usize) -> Result<(), String> {
    let left = static_image::decode_static(a, usize::MAX / 2)?;
    let right = static_image::decode_static(b, usize::MAX / 2)?;
    let (la, lb) = (&left.image, &right.image);
    println!(
        "diff: {} ({}x{}) vs {} ({}x{}) tolerance={}",
        a.display(),
        la.width,
        la.height,
        b.display(),
        lb.width,
        lb.height,
        tolerance
    );
    if la.width != lb.width || la.height != lb.height {
        return Err("dimension mismatch".to_string());
    }
    let mut mismatched = 0usize;
    let mut max_delta = 0usize;
    let mut first_mismatch: Option<(usize, [u8; 4], [u8; 4])> = None;
    for index in 0..la.width * la.height {
        let offset = index * 4;
        let pa = &la.pixels[offset..offset + 4];
        let pb = &lb.pixels[offset..offset + 4];
        let both_transparent = pa[3] == 0 && pb[3] == 0;
        let mut delta = 0usize;
        if !both_transparent {
            for c in 0..4 {
                delta = delta.max(pa[c].abs_diff(pb[c]) as usize);
            }
        }
        max_delta = max_delta.max(delta);
        if delta > tolerance {
            mismatched += 1;
            if first_mismatch.is_none() {
                first_mismatch = Some((
                    index,
                    [pa[0], pa[1], pa[2], pa[3]],
                    [pb[0], pb[1], pb[2], pb[3]],
                ));
            }
        }
    }
    let total = la.width * la.height;
    println!(
        "result: mismatched_pixels={mismatched}/{total} max_channel_delta={max_delta} identical={}",
        mismatched == 0
    );
    if let Some((index, pa, pb)) = first_mismatch {
        println!(
            "first_mismatch: pixel={} ({},{}) a={:?} b={:?}",
            index,
            index % la.width,
            index / la.width,
            pa,
            pb
        );
    }
    if mismatched > 0 {
        return Err(format!("{mismatched} differing pixels"));
    }
    Ok(())
}

fn summarize_times(label: &str, times: &mut Vec<f64>) {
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

fn cmd_bench(path: &Path, iters: usize) -> Result<(), String> {
    let iters = iters.max(1);
    let mut dhash_times = Vec::new();
    let mut dhash_ok = 0usize;
    for _ in 0..iters {
        let t = std::time::Instant::now();
        if fingerprint::try_compute_file(path).is_some() {
            dhash_ok += 1;
        }
        dhash_times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    println!("bench file: {}", path.display());
    println!("bench dhash: success={dhash_ok}/{iters}");
    summarize_times("dhash", &mut dhash_times);

    let mut static_times = Vec::new();
    let mut static_pixels = 0usize;
    for _ in 0..iters {
        let t = std::time::Instant::now();
        match static_image::decode_static(path, 4096) {
            Ok(d) => {
                static_pixels = d.image.width * d.image.height * 4;
                static_times.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            Err(_) => {}
        }
    }
    summarize_times(
        &format!("static_decode ({:.1} MiB output)", mem::mib(static_pixels)),
        &mut static_times,
    );

    let mut anim_times = Vec::new();
    let mut anim_info = String::new();
    for _ in 0..iters {
        let t = std::time::Instant::now();
        if let Ok(a) = animated::decode_animated(path, 2048) {
            anim_info = format!(
                "{} frames, {:.1} MiB frames",
                a.kept_frames,
                mem::mib(a.total_frame_bytes)
            );
            anim_times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    if !anim_times.is_empty() {
        summarize_times(&format!("animate_decode ({anim_info})"), &mut anim_times);
    }
    println!("{}", memory_line());
    Ok(())
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    if args.help || args.command.is_empty() {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }

    let result = match args.command.as_str() {
        "info" => match args.positional.as_slice() {
            [path] => cmd_info(path),
            _ => Err("info requires exactly one file".to_string()),
        },
        "static" => match args.positional.as_slice() {
            [path] => cmd_static(path, args.out.as_deref(), args.max_edge.unwrap_or(4096)),
            _ => Err("static requires exactly one file".to_string()),
        },
        "dhash" => cmd_dhash(&args.positional),
        "animate" => match args.positional.as_slice() {
            [path] => cmd_animate(path, args.out_dir.as_deref(), args.max_edge.unwrap_or(2048)),
            _ => Err("animate requires exactly one file".to_string()),
        },
        "diff" => match args.positional.as_slice() {
            [a, b] => cmd_diff(a, b, args.tolerance),
            _ => Err("diff requires exactly two files".to_string()),
        },
        "bench" => match args.positional.as_slice() {
            [path] => cmd_bench(path, args.iters.unwrap_or(10)),
            _ => Err("bench requires exactly one file".to_string()),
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
