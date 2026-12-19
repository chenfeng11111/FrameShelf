//! Automated verification for the animated-formats spike.
//!
//! Test media is generated outside the repository:
//!   cargo run --bin make_assets -- <DIR>
//! Tests read `ANIMATED_FORMATS_MEDIA` or default to
//! `C:\Users\chenf\AppData\Local\Temp\opencode\animated-formats-media`.
//! If the directory/assets are missing, tests print SKIP and return.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use animated_formats::backends::{Backend, decode_animation, decode_static};
use animated_formats::rgba::diff_rgba;
use animated_formats::{
    DecodeOptions, LoopInfo, apng_frame_delays_ms, normalize_duration_ms, target_size,
};

fn media_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("ANIMATED_FORMATS_MEDIA")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(r"C:\Users\chenf\AppData\Local\Temp\opencode\animated-formats-media")
        });
    if !dir.join("anim_mixed.apng").exists() {
        eprintln!(
            "SKIP: test media missing at {} (run: cargo run --bin make_assets -- {})",
            dir.display(),
            dir.display()
        );
        return None;
    }
    Some(dir)
}

fn path(dir: &Path, name: &str) -> PathBuf {
    dir.join(name)
}

fn decode(backend: Backend, file: &Path, native: bool) -> animated_formats::Animation {
    let opts = if native {
        DecodeOptions::native()
    } else {
        DecodeOptions::legacy_default()
    };
    decode_animation(backend, file, &opts).unwrap_or_else(|e| panic!("{} {:?}: {e}", backend.name(), file))
}

fn max_delta_vs(a: &animated_formats::Animation, b: &animated_formats::Animation) -> (usize, usize, usize) {
    assert_eq!(a.kept_frames, b.kept_frames, "frame count mismatch");
    let mut differing = 0usize;
    let mut mismatch = 0usize;
    let mut max_delta = 0usize;
    for (fa, fb) in a.frames.iter().zip(b.frames.iter()) {
        assert_eq!((fa.width, fa.height), (fb.width, fb.height));
        let st = diff_rgba(&fa.pixels, &fb.pixels, 0).unwrap();
        differing += st.differing_pixels;
        mismatch += st.mismatched_pixels;
        max_delta = max_delta.max(st.max_channel_delta);
    }
    (differing, mismatch, max_delta)
}

fn normalized_durations(a: &animated_formats::Animation) -> Vec<i64> {
    a.frames.iter().map(|f| f.duration_ms).collect()
}

fn raw_durations(a: &animated_formats::Animation) -> Vec<f64> {
    a.frames.iter().map(|f| f.raw_duration_ms).collect()
}

#[test]
fn duration_normalization_rules() {
    assert_eq!(normalize_duration_ms(0.0), 100);
    assert_eq!(normalize_duration_ms(10.0), 100);
    assert_eq!(normalize_duration_ms(19.0), 100);
    assert_eq!(normalize_duration_ms(20.0), 20);
    assert_eq!(normalize_duration_ms(200.0), 200);
    assert_eq!(normalize_duration_ms(60_000.0), 60_000);
    assert_eq!(normalize_duration_ms(61_000.0), 60_000);
}

#[test]
fn legacy_target_size_math() {
    // 2400x1600 x 3 frames: long edge capped to 2048, no budget shrink.
    let t = target_size(2400, 1600, 2048, 3);
    assert_eq!((t.width, t.height, t.shrink_steps), (2048, 1365, 0));
    assert!(!t.budget_exceeded_after_min_scale);

    // 1024x1024 x 70 frames: 280 MiB RGBA > 256 MiB -> one 0.75 step to 768x768 (157.5 MiB).
    let t = target_size(1024, 1024, 2048, 70);
    assert_eq!((t.width, t.height, t.shrink_steps), (768, 768, 1));
    assert!(!t.budget_exceeded_after_min_scale);

    // 1024x1024 x 50 frames: 200 MiB RGBA fits legacy budget (Rune's mip-inclusive
    // 16/3 bytes/px budget would reject it; see budget_anim.webp test for 70 frames).
    let t = target_size(1024, 1024, 2048, 50);
    assert_eq!((t.width, t.height, t.shrink_steps), (1024, 1024, 0));
}

#[test]
fn webp_lossless_animation_matches_ffmpeg() {
    let Some(dir) = media_dir() else { return };
    let file = path(&dir, "anim_lossless.webp");
    let reference = decode(Backend::Ffmpeg, &file, true);
    assert_eq!(reference.kept_frames, 10);
    assert_eq!(normalized_durations(&reference), vec![200; 10]);

    // rune-codecs (rune-webp), image (image-webp), webp-ffi (libwebp) are
    // bit-identical to the ffmpeg reference on lossless VP8L frames.
    for backend in [Backend::RuneCodecs, Backend::Image, Backend::WebpFfi] {
        let anim = decode(backend, &file, true);
        assert_eq!(anim.kept_frames, 10);
        assert_eq!(normalized_durations(&anim), vec![200; 10], "{}", backend.name());
        let (differing, _, max_delta) = max_delta_vs(&anim, &reference);
        assert_eq!(differing, 0, "{} differs from ffmpeg (max delta {max_delta})", backend.name());
        assert_eq!(anim.loop_info, LoopInfo::Infinite, "{}", backend.name());
    }

    // rune-image returns premul-mip-roundtripped straight RGBA: translucent
    // pixels (alpha 128 in the left 80 columns) differ by at most 1..2.
    let ri = decode(Backend::RuneImage, &file, true);
    assert_eq!(ri.kept_frames, 10);
    assert_eq!(normalized_durations(&ri), vec![200; 10]);
    let (differing, _, max_delta) = max_delta_vs(&ri, &reference);
    assert!(differing > 0, "rune-image translucent round-trip unexpectedly exact");
    assert!(max_delta <= 2, "rune-image max delta {max_delta}");
    assert_eq!(ri.loop_info, LoopInfo::Unknown, "Image API does not expose loop count");
}

#[test]
fn webp_lossy_animation_image_equals_libwebp() {
    let Some(dir) = media_dir() else { return };
    let file = path(&dir, "anim_lossy.webp");
    let reference = decode(Backend::Ffmpeg, &file, true);
    assert_eq!(reference.kept_frames, 10);
    assert_eq!(normalized_durations(&reference), vec![200; 10]);

    // image-webp (pure Rust) and libwebp FFI agree bit-for-bit on lossy VP8
    // (including alpha) for this sample.
    let image = decode(Backend::Image, &file, true);
    let ffi = decode(Backend::WebpFfi, &file, true);
    let (differing, _, max_delta) = max_delta_vs(&image, &ffi);
    assert_eq!(differing, 0, "image-webp vs libwebp max delta {max_delta}");

    // rune-webp tracks ffmpeg's native WebP decoder closely (<=4 LSBs on this
    // sample), while libwebp/image-webp use a different YUV->RGB/chroma
    // upsampling convention (measured max delta > 150 on sharp testsrc2 edges).
    let rune = decode(Backend::RuneCodecs, &file, true);
    assert_eq!(normalized_durations(&rune), vec![200; 10]);
    let (differing_rune_ff, _, max_delta_rune_ff) = max_delta_vs(&rune, &reference);
    assert!(max_delta_rune_ff <= 4, "rune-webp vs ffmpeg max delta {max_delta_rune_ff}");
    assert!(differing_rune_ff > 0, "rune-webp expected small rounding differences vs ffmpeg");
    let (_, _, max_delta_rune_libwebp) = max_delta_vs(&rune, &ffi);
    assert!(max_delta_rune_libwebp > 50, "expected chroma upsampling family difference");

    let (differing_ff, _, max_delta_ff) = max_delta_vs(&image, &reference);
    assert!(differing_ff > 0 && max_delta_ff > 50, "expected ffmpeg vs libwebp conversion differences");
}

#[test]
fn webp_mixed_disposal_blend_and_timing() {
    let Some(dir) = media_dir() else { return };
    let file = path(&dir, "anim_mixed.webp");
    let reference = decode(Backend::Ffmpeg, &file, true);

    let expected_raw = vec![200.0, 10.0, 60001.0, 15.0, 0.0, 200.0, 200.0, 200.0, 200.0, 200.0];
    let expected_norm = vec![200, 100, 60000, 100, 100, 200, 200, 200, 200, 200];
    assert_eq!(raw_durations(&reference), expected_raw);
    assert_eq!(normalized_durations(&reference), expected_norm);

    for backend in [Backend::RuneCodecs, Backend::Image, Backend::WebpFfi] {
        let anim = decode(backend, &file, true);
        assert_eq!(raw_durations(&anim), expected_raw, "{} raw durations", backend.name());
        assert_eq!(normalized_durations(&anim), expected_norm, "{} normalized", backend.name());
        assert_eq!(anim.loop_info, LoopInfo::Plays(2), "{} loop count", backend.name());
    }

    // libwebp FFI matches ffmpeg (ffmpeg's lossless+blend path matches libwebp here).
    let ffi = decode(Backend::WebpFfi, &file, true);
    assert_eq!(max_delta_vs(&ffi, &reference).0, 0);

    // Pure-Rust compositors differ only in alpha-blend rounding: image-webp <=1,
    // rune-webp <=2.
    let image = decode(Backend::Image, &file, true);
    let (diff_img, _, max_img) = max_delta_vs(&image, &reference);
    assert!(diff_img > 0, "mixed asset should exercise blending/disposal differences");
    assert!(max_img <= 1, "image-webp blend max delta {max_img}");
    let rune = decode(Backend::RuneCodecs, &file, true);
    let (diff_rune, _, max_rune) = max_delta_vs(&rune, &reference);
    assert!(diff_rune > 0);
    assert!(max_rune <= 2, "rune-webp blend max delta {max_rune}");

    // rune-image normalizes identically (Rune pre-clamps <=10ms to 100ms).
    let ri = decode(Backend::RuneImage, &file, true);
    assert_eq!(normalized_durations(&ri), expected_norm);
    let (diff_ri, _, max_ri) = max_delta_vs(&ri, &reference);
    assert!(diff_ri > 0);
    assert!(max_ri <= 3, "rune-image max delta {max_ri}");

    // The patched asset differs from the unpatched ffmpeg-generated asset
    // (proves blend/dispose flags actually change the composed pixels).
    let original = decode(Backend::RuneCodecs, &path(&dir, "anim_lossless.webp"), true);
    let (differing, _, _) = max_delta_vs(&rune, &original);
    assert!(differing > 0, "mixed WebP asset did not exercise blend/dispose");
}

#[test]
fn rune_webp_default_background_color_pitfall() {
    let Some(dir) = media_dir() else { return };
    let file = path(&dir, "anim_mixed_bgwhite.webp");
    let reference = decode(Backend::Ffmpeg, &file, true);

    // Our rune-codecs backend overrides the ANIM background to transparent and
    // stays within blending-rounding tolerance of ffmpeg/libwebp.
    let backend = decode(Backend::RuneCodecs, &file, true);
    let (_, _, max_backend) = max_delta_vs(&backend, &reference);
    assert!(max_backend <= 2, "rune-codecs bgwhite max delta {max_backend}");

    // Direct rune_webp::AnimDecoder without set_background_color uses the
    // file's opaque-white ANIM background for dispose-background clearing,
    // diverging massively from libwebp (which zero-fills transparent).
    let bytes = fs::read(&file).unwrap();
    let mut decoder =
        rune_webp::AnimDecoder::new(&bytes, rune_webp::DecodeLimits::default()).unwrap();
    let mut first: Option<Vec<u8>> = None;
    let mut max_vs_ref = 0usize;
    let mut index = 0usize;
    while let Some(frame) = decoder.next_composited(rune_webp::AlphaMode::Straight) {
        let frame = frame.unwrap();
        let ref_frame = &reference.frames[index];
        assert_eq!(ref_frame.pixels.len(), frame.pixels.len());
        let st = diff_rgba(&frame.pixels, &ref_frame.pixels, 0).unwrap();
        max_vs_ref = max_vs_ref.max(st.max_channel_delta);
        if index == 0 {
            first = Some(frame.pixels);
        }
        index += 1;
    }
    assert_eq!(index, 10);
    assert!(first.is_some());
    assert!(
        max_vs_ref >= 100,
        "expected opaque-white background clear divergence, got max delta {max_vs_ref}"
    );
}

#[test]
fn apng_plain_and_mixed_frames_and_timing() {
    let Some(dir) = media_dir() else { return };

    // Plain APNG: 10 frames, 200 ms, no blend/dispose.
    let plain = path(&dir, "anim.apng");
    let reference = decode(Backend::Ffmpeg, &plain, true);
    assert_eq!(reference.kept_frames, 10);
    assert_eq!(normalized_durations(&reference), vec![200; 10]);
    for backend in [Backend::RuneCodecs, Backend::Image] {
        let anim = decode(backend, &plain, true);
        assert_eq!(normalized_durations(&anim), vec![200; 10]);
        let (differing, _, max_delta) = max_delta_vs(&anim, &reference);
        assert_eq!(differing, 0, "{} APNG differs (max {max_delta})", backend.name());
        assert_eq!(anim.loop_info, LoopInfo::Infinite);
    }
    let ri = decode(Backend::RuneImage, &plain, true);
    assert_eq!(normalized_durations(&ri), vec![200; 10]);
    let (diff_ri, _, max_ri) = max_delta_vs(&ri, &reference);
    assert!(diff_ri > 0 && max_ri <= 1, "rune-image APNG max delta {max_ri}");

    // Mixed APNG: blend over, dispose background, dispose previous, clamped delays.
    let mixed = path(&dir, "anim_mixed.apng");
    let reference = decode(Backend::Ffmpeg, &mixed, true);
    let expected_raw = vec![200.0, 10.0, 15.0, 61000.0, 0.0, 200.0, 200.0, 200.0, 200.0, 200.0];
    let expected_norm = vec![200, 100, 100, 60000, 100, 200, 200, 200, 200, 200];
    assert_eq!(raw_durations(&reference), expected_raw);
    assert_eq!(normalized_durations(&reference), expected_norm);
    // The mixed APNG uses raw fcTL delays (ffprobe alone would report ~66.67ms
    // for the 0ms frame; the backend corrects it and notes this).
    assert!(
        reference.notes.iter().any(|n| n.contains("raw fcTL delays")),
        "expected ffmpeg backend APNG zero-delay correction note"
    );
    // Parsing helper agrees with the raw delays.
    let bytes = fs::read(&mixed).unwrap();
    assert_eq!(
        apng_frame_delays_ms(&bytes),
        vec![200.0, 10.0, 15.0, 61000.0, 0.0, 200.0, 200.0, 200.0, 200.0, 200.0]
    );

    for backend in [Backend::RuneCodecs, Backend::Image] {
        let anim = decode(backend, &mixed, true);
        assert_eq!(raw_durations(&anim), expected_raw, "{}", backend.name());
        assert_eq!(normalized_durations(&anim), expected_norm, "{}", backend.name());
        assert_eq!(anim.loop_info, LoopInfo::Plays(3), "{}", backend.name());
        let (differing, _, max_delta) = max_delta_vs(&anim, &reference);
        // APNG OVER blending rounding differs from ffmpeg's integer blend by <= 1.
        assert!(differing > 0, "{} unexpectedly bit-identical on blend frames", backend.name());
        assert!(max_delta <= 1, "{} APNG blend max delta {max_delta}", backend.name());
        // Frame 0 (source blend, no previous canvas) is bit-exact.
        let st0 = diff_rgba(&anim.frames[0].pixels, &reference.frames[0].pixels, 0).unwrap();
        assert_eq!(st0.differing_pixels, 0, "{} frame 0", backend.name());
    }
    let ri = decode(Backend::RuneImage, &mixed, true);
    assert_eq!(normalized_durations(&ri), expected_norm);
    let (_, _, max_ri) = max_delta_vs(&ri, &reference);
    assert!(max_ri <= 2, "rune-image mixed APNG max delta {max_ri}");

    // Patched APNG differs from the plain APNG (blend/dispose actually applied).
    let plain_rune = decode(Backend::RuneCodecs, &plain, true);
    let mixed_rune = decode(Backend::RuneCodecs, &mixed, true);
    let (differing, _, _) = max_delta_vs(&mixed_rune, &plain_rune);
    assert!(differing > 0);
}

#[test]
fn avif_animation_and_color_conversion() {
    let Some(dir) = media_dir() else { return };
    let file = path(&dir, "anim.avif");
    let reference = decode(Backend::Ffmpeg, &file, true);
    assert_eq!(reference.kept_frames, 10, "ffmpeg must pick the animation track, not the still stream");
    assert_eq!(normalized_durations(&reference), vec![200; 10]);

    let avif = decode(Backend::Av1oxide, &file, true);
    assert_eq!(avif.kept_frames, 10);
    assert_eq!(normalized_durations(&avif), vec![200; 10]);
    assert_eq!(avif.loop_info, LoopInfo::Infinite);
    let (differing, _, max_delta) = max_delta_vs(&avif, &reference);
    // AVIF stores YUV; av1oxide and ffmpeg use different YUV->RGB/chroma
    // upsampling conventions on untagged (nclx unspecified) testsrc2 edges.
    assert!(differing > 0);
    assert!(max_delta <= 220, "av1oxide vs ffmpeg max delta {max_delta}");

    // Smooth gradient content removes sharp chroma edges: differences shrink to
    // small conversion rounding (<= 10).
    let gradient = path(&dir, "anim_gradient.avif");
    if gradient.exists() {
        let ff = decode(Backend::Ffmpeg, &gradient, true);
        let av = decode(Backend::Av1oxide, &gradient, true);
        assert_eq!(av.kept_frames, ff.kept_frames);
        let (_, _, max_grad) = max_delta_vs(&av, &ff);
        assert!(max_grad <= 10, "gradient AVIF max delta {max_grad}");
    }

    // Rune's AVIF decoder rejects animated AVIF explicitly.
    let err = decode_animation(Backend::RuneImage, &file, &DecodeOptions::native()).unwrap_err();
    assert!(
        err.contains("animated AVIF is not supported"),
        "unexpected rune-image error: {err}"
    );

    // Still AVIF: rune-image (Windows WIC/HEIF extension on this machine) and
    // av1oxide both decode 160x120.
    let still = path(&dir, "still.avif");
    let ff_still = decode_static(Backend::Ffmpeg, &still).unwrap();
    let ri_still = decode_static(Backend::RuneImage, &still).unwrap();
    let av_still = decode_static(Backend::Av1oxide, &still).unwrap();
    assert_eq!((ff_still.width, ff_still.height), (160, 120));
    assert_eq!((ri_still.width, ri_still.height), (160, 120));
    assert_eq!((av_still.width, av_still.height), (160, 120));
    let ri_diff = diff_rgba(&ri_still.pixels, &ff_still.pixels, 0).unwrap();
    let av_diff = diff_rgba(&av_still.pixels, &ff_still.pixels, 0).unwrap();
    assert!(ri_diff.differing_pixels > 0);
    assert!(av_diff.differing_pixels > 0);
}

#[test]
fn avif_yuv_planes_match_ffmpeg_reference() {
    let Some(dir) = media_dir() else { return };
    let file = path(&dir, "anim.avif");
    let bytes = fs::read(&file).unwrap();
    let info = av1oxide::avif::parse_sequence_info(&bytes).unwrap();
    assert_eq!(info.frame_count, 10);
    let width = info.width as usize;
    let height = info.height as usize;
    let output = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-i",
            file.to_str().unwrap(),
            "-map",
            "0:v:1",
            "-fps_mode",
            "passthrough",
            "-c:v",
            "rawvideo",
            "-pix_fmt",
            "yuv420p",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .output()
        .expect("spawn ffmpeg for yuv420p reference");
    assert!(output.status.success(), "ffmpeg yuv420p failed: {}", String::from_utf8_lossy(&output.stderr));
    let frame_bytes = width * height + 2 * (width / 2) * (height / 2);
    assert_eq!(output.stdout.len(), frame_bytes * 10);

    let mut decoder = av1oxide::avif::AvifSequenceDecoder::new(&bytes).unwrap();
    let mut max_delta = 0usize;
    let mut differing = 0usize;
    for frame_index in 0..10 {
        let frame = decoder.next_frame().unwrap().unwrap();
        let img = &frame.image;
        let raw = &output.stdout[frame_index * frame_bytes..(frame_index + 1) * frame_bytes];
        let y_ref = &raw[..width * height];
        let cw = width / 2;
        let ch = height / 2;
        let u_ref = &raw[width * height..width * height + cw * ch];
        let v_ref = &raw[width * height + cw * ch..];
        for y in 0..height {
            let row = img.y_row_u8(y).unwrap();
            for x in 0..width {
                let d = row[x].abs_diff(y_ref[y * width + x]) as usize;
                if d > 0 {
                    differing += 1;
                }
                max_delta = max_delta.max(d);
            }
        }
        for y in 0..ch {
            let urow = img.u_row_u8(y).unwrap();
            let vrow = img.v_row_u8(y).unwrap();
            for x in 0..cw {
                let du = urow[x].abs_diff(u_ref[y * cw + x]) as usize;
                let dv = vrow[x].abs_diff(v_ref[y * cw + x]) as usize;
                if du > 0 {
                    differing += 1;
                }
                if dv > 0 {
                    differing += 1;
                }
                max_delta = max_delta.max(du).max(dv);
            }
        }
    }
    eprintln!("avif YUV plane comparison vs ffmpeg: differing_samples={differing} max_delta={max_delta}");
    assert_eq!(max_delta, 0, "av1oxide YUV planes should match the AV1 bitstream bit-for-bit");
}

#[test]
fn limits_and_300_frame_truncation() {
    let Some(dir) = media_dir() else { return };

    // 320-frame assets: keep first 300 frames, cycle_ms only counts kept frames.
    for (name, backends) in [
        ("long.webp", vec![Backend::RuneCodecs, Backend::Image, Backend::RuneImage]),
        ("long.apng", vec![Backend::RuneCodecs, Backend::Image, Backend::RuneImage]),
    ] {
        let file = path(&dir, name);
        for backend in backends {
            let anim = decode(backend, &file, false);
            assert_eq!(anim.total_frames_on_disk, 320, "{name} {}", backend.name());
            assert_eq!(anim.kept_frames, 300, "{name} {}", backend.name());
            assert!(anim.truncated_at_300, "{name} {}", backend.name());
            assert_eq!(anim.cycle_ms, 15_000, "{name} {}", backend.name());
            assert_eq!(anim.total_frame_bytes, 300 * 120 * 90 * 4);
        }
    }

    // Long-edge 2048 cap: 2400x1600 x 3 -> 2048x1365.
    for (name, backends) in [
        ("big_edge.webp", vec![Backend::RuneCodecs, Backend::Image, Backend::RuneImage]),
        ("big_edge.apng", vec![Backend::RuneCodecs, Backend::Image, Backend::RuneImage]),
    ] {
        let file = path(&dir, name);
        for backend in backends {
            let anim = decode(backend, &file, false);
            assert_eq!((anim.source_width, anim.source_height), (2400, 1600));
            assert_eq!((anim.target_width, anim.target_height), (2048, 1365));
            assert_eq!(anim.kept_frames, 3);
            assert_eq!(anim.output_width, 2048);
            assert_eq!(anim.output_height, 1365);
            assert_eq!(anim.shrink_steps, 0);
            assert_eq!(anim.total_frame_bytes, 2048 * 1365 * 4 * 3);
        }
    }

    // 1024x1024 x 70 frames: legacy RGBA budget 280 MiB > 256 MiB -> one 0.75
    // shrink step to 768x768 (157.5 MiB), keeping all 70 frames.
    let budget_file = path(&dir, "budget_anim.webp");
    for backend in [Backend::RuneCodecs, Backend::Image] {
        let anim = decode(backend, &budget_file, false);
        assert_eq!((anim.source_width, anim.source_height), (1024, 1024));
        assert_eq!((anim.target_width, anim.target_height), (768, 768));
        assert_eq!(anim.shrink_steps, 1);
        assert_eq!(anim.kept_frames, 70);
        assert!(!anim.budget_exceeded_after_min_scale);
        assert_eq!(anim.total_frame_bytes, 768 * 768 * 4 * 70);
    }

    // rune-image evaluates its own eager budget using w*h*16/3 per frame
    // (mip chain) up to 256 MiB and falls back to a single still frame instead
    // of shrinking the animation to fit the legacy 256 MiB RGBA budget.
    let ri = decode(Backend::RuneImage, &budget_file, false);
    assert_eq!(ri.total_frames_on_disk, 70);
    assert_eq!(ri.kept_frames, 1);
    assert!(
        ri.notes.iter().any(|n| n.contains("returned only 1 of 70 frames")),
        "expected budget fallback note, got {:?}",
        ri.notes
    );

    // Native mode disables all legacy caps/scaling.
    let native = decode(Backend::RuneCodecs, &path(&dir, "big_edge.webp"), true);
    assert_eq!((native.output_width, native.output_height), (2400, 1600));
    let native_long = decode(Backend::RuneCodecs, &path(&dir, "long.webp"), true);
    assert_eq!(native_long.kept_frames, 320);
}

#[test]
fn static_webp_backends() {
    let Some(dir) = media_dir() else { return };

    for name in ["still_lossless.webp"] {
        let file = path(&dir, name);
        let reference = decode_static(Backend::Ffmpeg, &file).unwrap();
        for backend in [Backend::RuneImage, Backend::RuneCodecs, Backend::Image, Backend::WebpFfi] {
            let frame = decode_static(backend, &file).unwrap();
            assert_eq!((frame.width, frame.height), (160, 120));
            let st = diff_rgba(&frame.pixels, &reference.pixels, 0).unwrap();
            assert_eq!(st.differing_pixels, 0, "{name} {}", backend.name());
        }
    }

    // Lossless with alpha: rune-webp/image-webp/libwebp exact; rune-image
    // premul round-trip error on translucent pixels.
    let alpha_file = path(&dir, "still_alpha.webp");
    let reference = decode_static(Backend::Ffmpeg, &alpha_file).unwrap();
    for backend in [Backend::RuneCodecs, Backend::Image, Backend::WebpFfi] {
        let frame = decode_static(backend, &alpha_file).unwrap();
        let st = diff_rgba(&frame.pixels, &reference.pixels, 0).unwrap();
        assert_eq!(st.differing_pixels, 0, "still_alpha {}", backend.name());
    }
    let ri = decode_static(Backend::RuneImage, &alpha_file).unwrap();
    let st = diff_rgba(&ri.pixels, &reference.pixels, 0).unwrap();
    assert!(st.differing_pixels > 0);
    assert!(st.max_channel_delta <= 2);

    // Lossy: image-webp == libwebp exactly; rune-webp tracks ffmpeg's native
    // decoder within a few LSBs; libwebp/image-webp use a different chroma
    // upsampling/YUV->RGB convention than ffmpeg/rune-webp on testsrc2 edges.
    let lossy_file = path(&dir, "still_lossy.webp");
    let image = decode_static(Backend::Image, &lossy_file).unwrap();
    let ffi = decode_static(Backend::WebpFfi, &lossy_file).unwrap();
    let rune = decode_static(Backend::RuneCodecs, &lossy_file).unwrap();
    let ffmpeg = decode_static(Backend::Ffmpeg, &lossy_file).unwrap();
    let st_if = diff_rgba(&image.pixels, &ffi.pixels, 0).unwrap();
    assert_eq!(st_if.differing_pixels, 0, "image-webp vs libwebp");
    let st_rf = diff_rgba(&rune.pixels, &ffmpeg.pixels, 0).unwrap();
    assert!(st_rf.max_channel_delta <= 4, "rune-webp vs ffmpeg max {}", st_rf.max_channel_delta);
    let st_fr = diff_rgba(&rune.pixels, &ffi.pixels, 0).unwrap();
    assert!(st_fr.max_channel_delta > 50, "expected chroma upsampling family difference");
    let st_ff = diff_rgba(&ffi.pixels, &ffmpeg.pixels, 0).unwrap();
    assert!(st_ff.max_channel_delta > 50, "expected ffmpeg conversion differences");
}
