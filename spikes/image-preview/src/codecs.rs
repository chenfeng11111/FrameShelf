//! Skia decoder registry and codec opening helper.

use std::path::Path;

use skia_safe::Codec;
use skia_safe::Data;
use skia_safe::codec::codecs::Decoder;
#[cfg(feature = "webp")]
use skia_safe::codec::webp_decoder;
use skia_safe::codec::{
    bmp_decoder, gif_decoder, ico_decoder, jpeg_decoder, png_decoder, wbmp_decoder,
};

#[allow(unused_mut)]
pub fn all_decoders() -> Vec<Decoder> {
    let mut decoders = vec![
        png_decoder::decoder(),
        gif_decoder::decoder(),
        jpeg_decoder::decoder(),
        bmp_decoder::decoder(),
        wbmp_decoder::decoder(),
        ico_decoder::decoder(),
    ];
    #[cfg(feature = "webp")]
    decoders.push(webp_decoder::decoder());
    decoders
}

/// Open an image codec from an in-memory copy of the file.
///
/// `Codec::from_stream(&mut File, ...)` returned `frame_count == 1` and
/// `is_animated == Unknown` for animated GIFs in skia-safe 0.159.0 (the Rust
/// stream adapter reports an unknown length); `from_data_with_decoders` parses
/// all frames correctly.
pub fn open_codec(path: &Path) -> Result<Codec<'static>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let data = Data::new_copy(&bytes);
    let decoders = all_decoders();
    Codec::from_data_with_decoders(data, &decoders)
        .ok_or_else(|| format!("unsupported or undecodable image: {}", path.display()))
}
