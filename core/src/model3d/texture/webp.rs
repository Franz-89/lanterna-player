//! WebP textures: lossy, lossless and with alpha; an animated file gives its first frame.

use std::io::Cursor;

use image_webp::WebPDecoder;

use super::{DECODER_BYTES, DecodedTexture, bad_texture, check_size, spread_to_rgba};
use crate::model3d::error::ModelError;

pub(super) fn is_webp(bytes: &[u8]) -> bool {
    bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

/// The size the header states, without decoding.
pub(super) fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    WebPDecoder::new(Cursor::new(bytes))
        .ok()
        .map(|d| d.dimensions())
}

pub(super) fn decode(bytes: &[u8]) -> Result<DecodedTexture, ModelError> {
    let mut decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(bad_texture)?;
    let (width, height) = decoder.dimensions();
    let pixels = check_size(width, height)?;
    decoder.set_memory_limit(DECODER_BYTES);
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    // One buffer of the final size: the decoder fills the first `channels` bytes of each pixel, which
    // are then spread to RGBA in place.
    let mut rgba = vec![0u8; pixels * 4];
    decoder
        .read_image(&mut rgba[..pixels * channels])
        .map_err(bad_texture)?;
    spread_to_rgba(&mut rgba, pixels, channels);
    Ok(DecodedTexture {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests;
