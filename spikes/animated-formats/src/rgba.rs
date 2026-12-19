//! Straight-alpha RGBA helpers: premultiplied bilinear downscale, PNG output and
//! pixel-exact frame comparison (ignoring RGB of fully transparent pixels).

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct RgbaFrame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl RgbaFrame {
    pub fn new(width: usize, height: usize, pixels: Vec<u8>) -> Result<Self, String> {
        if pixels.len() != width.saturating_mul(height).saturating_mul(4) {
            return Err(format!(
                "RGBA buffer length {} does not match {}x{}x4",
                pixels.len(),
                width,
                height
            ));
        }
        Ok(Self { width, height, pixels })
    }

    pub fn byte_len(&self) -> usize {
        self.pixels.len()
    }
}

/// Converts packed RGB8 (3 bytes per pixel) to straight RGBA8 with alpha 255.
pub fn rgb_to_rgba(rgb: &[u8], width: usize, height: usize) -> Result<Vec<u8>, String> {
    if rgb.len() != width * height * 3 {
        return Err(format!(
            "RGB buffer length {} does not match {}x{}x3",
            rgb.len(),
            width,
            height
        ));
    }
    let mut out = Vec::with_capacity(width * height * 4);
    for px in rgb.chunks_exact(3) {
        out.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    Ok(out)
}

/// Scales a straight-alpha RGBA8 buffer to `(dw, dh)` with bilinear sampling in
/// premultiplied-alpha space, returning straight-alpha RGBA8.
///
/// The legacy implementation scales with Skia in premultiplied space; this
/// pure-Rust helper is only used by the limit-policy tests/CLI (not for the
/// pixel-diff comparisons, which compare native-resolution frames).
pub fn scale_rgba_premul(
    src: &[u8],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
) -> Result<Vec<u8>, String> {
    if src.len() != sw * sh * 4 {
        return Err(format!(
            "source RGBA buffer length {} does not match {}x{}x4",
            src.len(),
            sw,
            sh
        ));
    }
    if sw == dw && sh == dh {
        return Ok(src.to_vec());
    }
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return Err("cannot scale zero-sized image".to_string());
    }

    let sample = |x: isize, y: isize| -> [f32; 4] {
        let x = x.clamp(0, sw as isize - 1) as usize;
        let y = y.clamp(0, sh as isize - 1) as usize;
        let o = (y * sw + x) * 4;
        let a = src[o + 3] as f32;
        let af = a / 255.0;
        [
            src[o] as f32 * af,
            src[o + 1] as f32 * af,
            src[o + 2] as f32 * af,
            a,
        ]
    };

    let mut out = vec![0u8; dw * dh * 4];
    let sx = sw as f32 / dw as f32;
    let sy = sh as f32 / dh as f32;
    for dy in 0..dh {
        let fy = (dy as f32 + 0.5) * sy - 0.5;
        let y0 = fy.floor() as isize;
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);
        for dx in 0..dw {
            let fx = (dx as f32 + 0.5) * sx - 0.5;
            let x0 = fx.floor() as isize;
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);
            let p00 = sample(x0, y0);
            let p10 = sample(x0 + 1, y0);
            let p01 = sample(x0, y0 + 1);
            let p11 = sample(x0 + 1, y0 + 1);
            let mut acc = [0.0f32; 4];
            for c in 0..4 {
                let top = p00[c] * (1.0 - wx) + p10[c] * wx;
                let bot = p01[c] * (1.0 - wx) + p11[c] * wx;
                acc[c] = top * (1.0 - wy) + bot * wy;
            }
            let a = acc[3].clamp(0.0, 255.0);
            let o = (dy * dw + dx) * 4;
            out[o + 3] = a.round() as u8;
            if a <= 0.0 {
                out[o] = 0;
                out[o + 1] = 0;
                out[o + 2] = 0;
            } else {
                for c in 0..3 {
                    out[o + c] = ((acc[c] / (a / 255.0)).clamp(0.0, 255.0)).round() as u8;
                }
            }
        }
    }
    Ok(out)
}

/// Write a straight-alpha RGBA8 image as an 8-bit RGBA PNG.
pub fn write_png(path: &Path, frame: &RgbaFrame) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
        }
    }
    let file = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, frame.width as u32, frame.height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder
        .write_header()
        .map_err(|e| format!("png header: {e}"))?;
    png_writer
        .write_image_data(&frame.pixels)
        .map_err(|e| format!("png data: {e}"))?;
    png_writer
        .finish()
        .map_err(|e| format!("png finish: {e}"))?;
    Ok(())
}

#[derive(Clone, Debug, Default)]
pub struct DiffStats {
    pub total_pixels: usize,
    /// Pixels with any channel delta > 0 (ignoring RGB when both alphas are 0).
    pub differing_pixels: usize,
    /// Pixels with any channel delta > tolerance.
    pub mismatched_pixels: usize,
    pub max_channel_delta: usize,
    pub first_mismatch: Option<(usize, [u8; 4], [u8; 4])>,
}

/// Compare two equally sized straight-alpha RGBA8 frames. Fully transparent
/// pixels compare equal regardless of RGB (WebP/APNG decoders may leave garbage
/// or zeroed RGB under alpha 0).
pub fn diff_rgba(a: &[u8], b: &[u8], tolerance: usize) -> Result<DiffStats, String> {
    if a.len() != b.len() {
        return Err(format!(
            "buffer length mismatch: {} vs {} bytes",
            a.len(),
            b.len()
        ));
    }
    if a.len() % 4 != 0 {
        return Err("RGBA buffer length is not a multiple of 4".to_string());
    }
    let total_pixels = a.len() / 4;
    let mut stats = DiffStats {
        total_pixels,
        ..Default::default()
    };
    for index in 0..total_pixels {
        let o = index * 4;
        let pa = [a[o], a[o + 1], a[o + 2], a[o + 3]];
        let pb = [b[o], b[o + 1], b[o + 2], b[o + 3]];
        let mut delta = 0usize;
        if !(pa[3] == 0 && pb[3] == 0) {
            for c in 0..4 {
                delta = delta.max(pa[c].abs_diff(pb[c]) as usize);
            }
        }
        stats.max_channel_delta = stats.max_channel_delta.max(delta);
        if delta > 0 {
            stats.differing_pixels += 1;
        }
        if delta > tolerance {
            stats.mismatched_pixels += 1;
            if stats.first_mismatch.is_none() {
                stats.first_mismatch = Some((index, pa, pb));
            }
        }
    }
    Ok(stats)
}
