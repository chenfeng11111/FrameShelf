//! Decoder backends evaluated by this spike.

pub mod av1oxide;
pub mod ffmpeg;
pub mod image_crate;
pub mod rune_codecs;
pub mod rune_image;
pub mod webp_ffi;

use std::path::Path;

use crate::rgba::RgbaFrame;
use crate::{Animation, DecodeOptions};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// Rune high-level `rune-image` (`ImageCache` / `Image`) public API.
    RuneImage,
    /// Rune first-party low-level codec crates (`rune-webp`, `rune-codecs` PNG/APNG).
    RuneCodecs,
    /// `image` crate (`image-webp`, `png` APNG; `avif-native` behind a feature).
    Image,
    /// `webp` crate / libwebp FFI (`libwebp-sys`).
    WebpFfi,
    /// Pure-Rust `av1oxide` AVIF/AVIS decoder.
    Av1oxide,
    /// ffmpeg + ffprobe subprocess fallback.
    Ffmpeg,
}

impl Backend {
    pub fn parse(name: &str) -> Result<Self, String> {
        match name {
            "rune-image" | "rune_image" => Ok(Backend::RuneImage),
            "rune-codecs" | "rune_codecs" | "rune" => Ok(Backend::RuneCodecs),
            "image" => Ok(Backend::Image),
            "webp-ffi" | "webp_ffi" | "libwebp" => Ok(Backend::WebpFfi),
            "av1oxide" | "avif" => Ok(Backend::Av1oxide),
            "ffmpeg" => Ok(Backend::Ffmpeg),
            other => Err(format!(
                "unknown backend {other:?} (expected rune-image, rune-codecs, image, webp-ffi, av1oxide, ffmpeg)"
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Backend::RuneImage => "rune-image",
            Backend::RuneCodecs => "rune-codecs",
            Backend::Image => "image",
            Backend::WebpFfi => "webp-ffi",
            Backend::Av1oxide => "av1oxide",
            Backend::Ffmpeg => "ffmpeg",
        }
    }

    pub const ALL: [Backend; 6] = [
        Backend::RuneImage,
        Backend::RuneCodecs,
        Backend::Image,
        Backend::WebpFfi,
        Backend::Av1oxide,
        Backend::Ffmpeg,
    ];
}

pub fn decode_animation(
    backend: Backend,
    path: &Path,
    opts: &DecodeOptions,
) -> Result<Animation, String> {
    match backend {
        Backend::RuneImage => rune_image::decode_animation(path, opts),
        Backend::RuneCodecs => rune_codecs::decode_animation(path, opts),
        Backend::Image => image_crate::decode_animation(path, opts),
        Backend::WebpFfi => webp_ffi::decode_animation(path, opts),
        Backend::Av1oxide => av1oxide::decode_animation(path, opts),
        Backend::Ffmpeg => ffmpeg::decode_animation(path, opts),
    }
}

pub fn decode_static(backend: Backend, path: &Path) -> Result<RgbaFrame, String> {
    match backend {
        Backend::RuneImage => rune_image::decode_static(path),
        Backend::RuneCodecs => rune_codecs::decode_static(path),
        Backend::Image => image_crate::decode_static(path),
        Backend::WebpFfi => webp_ffi::decode_static(path),
        Backend::Av1oxide => av1oxide::decode_static(path),
        Backend::Ffmpeg => ffmpeg::decode_static(path),
    }
}
