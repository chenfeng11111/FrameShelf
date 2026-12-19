//! Generates test media with ffmpeg into a directory outside the repository
//! and patches APNG/WebP headers to exercise disposal/blend/timing clamping.
//!
//! Usage: cargo run --bin make-assets -- <OUTPUT_DIR>

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn run_ffmpeg(out_dir: &Path, args: &[&str]) -> Result<(), String> {
    println!("ffmpeg {}", args.join(" "));
    let status = Command::new("ffmpeg")
        .arg("-y")
        .arg("-v")
        .arg("error")
        .arg("-nostdin")
        .args(args)
        .current_dir(out_dir)
        .status()
        .map_err(|e| format!("failed to spawn ffmpeg: {e}"))?;
    if !status.success() {
        return Err(format!("ffmpeg failed with status {status}: args={args:?}"));
    }
    Ok(())
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn write_webp_mixed(src: &[u8], bg: [u8; 4]) -> Result<Vec<u8>, String> {
    let mut out = src.to_vec();
    if out.len() < 12 || &out[0..4] != b"RIFF" || &out[8..12] != b"WEBP" {
        return Err("not a WebP".to_string());
    }
    let mut pos = 12usize;
    let mut anmf_index = 0usize;
    while pos + 8 <= out.len() {
        let fourcc = out[pos..pos + 4].to_vec();
        let size = u32::from_le_bytes(out[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let data = pos + 8;
        let end = data + size;
        if end > out.len() {
            break;
        }
        match fourcc.as_slice() {
            b"ANIM" if size >= 6 => {
                // Wire order is [B, G, R, A]; caller passes [R, G, B, A]-like bytes
                // already in wire order for simplicity (bg=0 is all zeros).
                out[data..data + 4].copy_from_slice(&bg);
                out[data + 4..data + 6].copy_from_slice(&2u16.to_le_bytes());
            }
            b"ANMF" if size >= 16 => {
                let (duration, flags) = match anmf_index {
                    0 => (200u32, 0x02u8),
                    1 => (10, 0x00),      // blend over, no dispose; 10 ms -> 100 ms
                    2 => (60_001, 0x01),  // blend over, dispose background; 60001 -> 60000
                    3 => (15, 0x03),      // overwrite, dispose background; 15 ms -> 100 ms
                    4 => (0, 0x00),       // blend over, no dispose; 0 ms -> 100 ms
                    _ => (200, 0x02),
                };
                out[data + 12] = (duration & 0xFF) as u8;
                out[data + 13] = ((duration >> 8) & 0xFF) as u8;
                out[data + 14] = ((duration >> 16) & 0xFF) as u8;
                out[data + 15] = flags;
                anmf_index += 1;
            }
            _ => {}
        }
        pos = end + (size & 1);
    }
    if anmf_index < 5 {
        return Err(format!("expected >=5 ANMF frames, found {anmf_index}"));
    }
    Ok(out)
}

fn write_apng_mixed(src: &[u8]) -> Result<Vec<u8>, String> {
    if !src.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("not a PNG".to_string());
    }
    let mut out = src.to_vec();
    let mut pos = 8usize;
    let mut fctl_index = 0usize;
    while pos + 12 <= out.len() {
        let len = u32::from_be_bytes(out[pos..pos + 4].try_into().unwrap()) as usize;
        let kind = out[pos + 4..pos + 8].to_vec();
        let data = pos + 8;
        let end = data + len;
        if end + 4 > out.len() {
            break;
        }
        let modified = match kind.as_slice() {
            b"acTL" if len >= 8 => {
                out[data + 4..data + 8].copy_from_slice(&3u32.to_be_bytes());
                true
            }
            b"fcTL" if len >= 26 => {
                let settings: Option<(u16, u16, u8, u8)> = match fctl_index {
                    0 => Some((1, 5, 0, 0)),
                    1 => Some((1, 100, 0, 1)),      // 10 ms -> 100 ms; blend over
                    2 => Some((15, 1000, 1, 0)),    // 15 ms -> 100 ms; dispose background
                    3 => Some((61, 1, 2, 1)),       // 61000 -> 60000; dispose previous; blend over
                    4 => Some((0, 1, 0, 0)),        // 0 ms -> 100 ms
                    _ => None,
                };
                if let Some((num, den, dispose, blend)) = settings {
                    out[data + 20..data + 22].copy_from_slice(&num.to_be_bytes());
                    out[data + 22..data + 24].copy_from_slice(&den.to_be_bytes());
                    out[data + 24] = dispose;
                    out[data + 25] = blend;
                    fctl_index += 1;
                    true
                } else {
                    fctl_index += 1;
                    false
                }
            }
            b"IEND" => break,
            _ => false,
        };
        if modified {
            let crc = crc32(&out[pos + 4..end]);
            out[end..end + 4].copy_from_slice(&crc.to_be_bytes());
        }
        pos = end + 4;
    }
    if fctl_index < 5 {
        return Err(format!("expected >=5 fcTL chunks, found {fctl_index}"));
    }
    Ok(out)
}

fn main() -> Result<(), String> {
    let out_dir = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\chenf\AppData\Local\Temp\opencode\animated-formats-media"));
    fs::create_dir_all(&out_dir).map_err(|e| format!("create {}: {e}", out_dir.display()))?;
    println!("output dir: {}", out_dir.display());

    let alpha_filter = "format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='if(lt(X,80),128,255)'";

    // Static images.
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=1", "-frames:v", "1",
            "-c:v", "libwebp", "-lossless", "1", "still_lossless.webp",
        ],
    )?;
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=1", "-frames:v", "1",
            "-c:v", "libwebp", "-quality", "80", "still_lossy.webp",
        ],
    )?;
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=1", "-frames:v", "1",
            "-vf", alpha_filter, "-c:v", "libwebp", "-lossless", "1", "-pix_fmt", "rgba",
            "still_alpha.webp",
        ],
    )?;
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=1", "-frames:v", "1",
            "-c:v", "libaom-av1", "-cpu-used", "8", "-crf", "35", "-still-picture", "1",
            "-f", "avif", "still.avif",
        ],
    )?;

    // Animated 160x120, 10 frames, 200 ms each, with alpha in the left 80 columns.
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=5:duration=2",
            "-vf", alpha_filter,
            "-c:v", "libwebp_anim", "-lossless", "1", "-loop", "0", "anim_lossless.webp",
        ],
    )?;
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=5:duration=2",
            "-vf", alpha_filter,
            "-c:v", "libwebp_anim", "-lossless", "0", "-quality", "75", "-loop", "0",
            "anim_lossy.webp",
        ],
    )?;
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=5:duration=2",
            "-vf", alpha_filter,
            "-c:v", "apng", "-plays", "0", "anim.apng",
        ],
    )?;
    // ffmpeg's AVIF muxer writes a still primary item stream (v:0) + an
    // animation track (v:1, 10 frames @ 5 fps) for multi-frame input.
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=5:duration=2",
            "-c:v", "libaom-av1", "-cpu-used", "8", "-crf", "40", "-b:v", "0",
            "-pix_fmt", "yuv420p", "-f", "avif", "anim.avif",
        ],
    )?;

    // Smooth gradient AVIF (low-frequency chroma: isolates YUV->RGB rounding
    // from sharp-edge chroma upsampling differences).
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i",
            "gradients=size=160x120:rate=5:duration=2:c0=red:c1=blue:c2=green:c3=white:speed=0",
            "-c:v", "libaom-av1", "-cpu-used", "8", "-crf", "30", "-b:v", "0",
            "-pix_fmt", "yuv420p", "-f", "avif", "anim_gradient.avif",
        ],
    )?;
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i",
            "gradients=size=160x120:rate=1:duration=1:c0=red:c1=blue:c2=green:c3=white",
            "-frames:v", "1", "-c:v", "libaom-av1", "-cpu-used", "8", "-crf", "30",
            "-still-picture", "1", "-f", "avif", "still_gradient.avif",
        ],
    )?;

    // Limit-policy assets.
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=120x90:rate=20:duration=16",
            "-c:v", "libwebp_anim", "-lossless", "1", "-loop", "0", "long.webp",
        ],
    )?;
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=120x90:rate=20:duration=16",
            "-c:v", "apng", "-plays", "0", "long.apng",
        ],
    )?;
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=2400x1600:rate=1:duration=3",
            "-c:v", "libwebp_anim", "-lossless", "1", "-loop", "0", "big_edge.webp",
        ],
    )?;
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=2400x1600:rate=1:duration=3",
            "-c:v", "apng", "-plays", "0", "big_edge.apng",
        ],
    )?;
    // 1024x1024 x 70 frames: legacy RGBA budget 280 MiB > 256 MiB -> shrink to
    // 768x768 (165 MiB), while Rune's mip-inclusive 16/3 bytes/px budget
    // (~391 MiB) exceeds 256 MiB and falls back to a still frame.
    run_ffmpeg(
        &out_dir,
        &[
            "-f", "lavfi", "-i", "testsrc2=size=1024x1024:rate=35:duration=2",
            "-c:v", "libwebp_anim", "-lossless", "0", "-quality", "50", "-loop", "0",
            "budget_anim.webp",
        ],
    )?;

    // Patched mixed disposal/blend/timing assets.
    let anim_lossless = fs::read(out_dir.join("anim_lossless.webp"))
        .map_err(|e| format!("read anim_lossless.webp: {e}"))?;
    let mixed_webp = write_webp_mixed(&anim_lossless, [0, 0, 0, 0])?;
    fs::write(out_dir.join("anim_mixed.webp"), &mixed_webp)
        .map_err(|e| format!("write anim_mixed.webp: {e}"))?;
    let mixed_bg = write_webp_mixed(&anim_lossless, [0xFF, 0xFF, 0xFF, 0xFF])?;
    fs::write(out_dir.join("anim_mixed_bgwhite.webp"), &mixed_bg)
        .map_err(|e| format!("write anim_mixed_bgwhite.webp: {e}"))?;

    let anim_apng = fs::read(out_dir.join("anim.apng")).map_err(|e| format!("read anim.apng: {e}"))?;
    let mixed_apng = write_apng_mixed(&anim_apng)?;
    fs::write(out_dir.join("anim_mixed.apng"), &mixed_apng)
        .map_err(|e| format!("write anim_mixed.apng: {e}"))?;

    println!("done");
    Ok(())
}
