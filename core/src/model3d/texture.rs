//! Decoding of texture images, kept out of `load` so the mesh can be shown first.

use rayon::prelude::*;

use super::error::ModelError;
use super::resource::{self, TEXTURE_LIMIT};
use super::scene::{Texture, TextureSource};

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Images with more pixels than an 8192 x 8192 one are refused before they are decoded: a few
/// bytes of header can promise gigabytes of pixels.
const MAX_PIXELS: u64 = 8192 * 8192;
/// What a decoder may allocate for itself besides the output.
const DECODER_BYTES: usize = 128 << 20;

/// A texture as 8-bit RGBA, rows top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes a PNG or JPEG texture. The format comes from the bytes, not from the extension or the
/// mime type, which files get wrong. Images above 8192 x 8192 pixels are refused.
pub fn decode_texture(source: &TextureSource) -> Result<DecodedTexture, ModelError> {
    match source {
        TextureSource::File(path) => decode_bytes(&resource::read(path, TEXTURE_LIMIT)?),
        TextureSource::Embedded { bytes, .. } => decode_bytes(bytes),
    }
}

/// Decodes all textures on all cores; the results are in the order of `textures`.
pub fn decode_all(textures: &[Texture]) -> Vec<Result<DecodedTexture, ModelError>> {
    textures
        .par_iter()
        .map(|t| decode_texture(&t.source))
        .collect()
}

fn decode_bytes(bytes: &[u8]) -> Result<DecodedTexture, ModelError> {
    if bytes.starts_with(PNG_MAGIC) {
        decode_png(bytes)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        decode_jpeg(bytes)
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Err(ModelError::Unsupported("WebP textures".into()))
    } else if bytes.starts_with(b"\xABKTX 20\xBB\r\n\x1A\n") {
        Err(ModelError::Unsupported("KTX2 textures".into()))
    } else {
        Err(ModelError::Unsupported("this texture image format".into()))
    }
}

fn bad_texture(e: impl std::fmt::Display) -> ModelError {
    ModelError::Malformed(format!("texture image: {e}"))
}

/// The pixel count of an image of this size, or an error when it is empty or too large.
fn check_size(width: u32, height: u32) -> Result<usize, ModelError> {
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 {
        return Err(bad_texture("it is empty"));
    }
    if pixels > MAX_PIXELS {
        return Err(bad_texture(format!(
            "{width} x {height} pixels is more than 8192 x 8192"
        )));
    }
    Ok(pixels as usize)
}

fn decode_png(bytes: &[u8]) -> Result<DecodedTexture, ModelError> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    decoder.set_limits(png::Limits {
        bytes: DECODER_BYTES,
    });
    let mut reader = decoder.read_info().map_err(bad_texture)?;
    let (width, height) = reader.info().size();
    let pixels = check_size(width, height)?;
    let mut buf = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or_else(|| bad_texture("too large"))?
    ];
    let info = reader.next_frame(&mut buf).map_err(bad_texture)?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(pixels * 4);
            for p in buf.as_chunks::<3>().0 {
                out.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
            out
        }
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Indexed => return Err(bad_texture("palette was not expanded")),
    };
    Ok(DecodedTexture {
        width: info.width,
        height: info.height,
        rgba,
    })
}

/// Decodes into one buffer of the final size: the decoder writes 1, 2, 3 or 4 bytes per pixel at
/// its start and they are spread to RGBA from the last pixel backwards, in place.
fn decode_jpeg(bytes: &[u8]) -> Result<DecodedTexture, ModelError> {
    use ::image::{ColorType, ImageDecoder, Limits, codecs::jpeg::JpegDecoder};
    let mut decoder = JpegDecoder::new(std::io::Cursor::new(bytes)).map_err(bad_texture)?;
    let (width, height) = decoder.dimensions();
    let pixels = check_size(width, height)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192 * 8192);
    limits.max_image_height = Some(8192 * 8192);
    limits.max_alloc = Some(DECODER_BYTES as u64 + MAX_PIXELS * 4);
    decoder.set_limits(limits).map_err(bad_texture)?;
    let channels = match decoder.color_type() {
        ColorType::L8 => 1,
        ColorType::La8 => 2,
        ColorType::Rgb8 => 3,
        ColorType::Rgba8 => 4,
        other => return Err(bad_texture(format!("unsupported colour type {other:?}"))),
    };
    let mut rgba = vec![0u8; pixels * 4];
    decoder
        .read_image(&mut rgba[..pixels * channels])
        .map_err(bad_texture)?;
    // From the last pixel: a pixel is read before its place (or one after it) is written.
    match channels {
        1 => {
            for i in (0..pixels).rev() {
                let g = rgba[i];
                rgba[i * 4..i * 4 + 4].copy_from_slice(&[g, g, g, 255]);
            }
        }
        2 => {
            for i in (0..pixels).rev() {
                let (g, a) = (rgba[i * 2], rgba[i * 2 + 1]);
                rgba[i * 4..i * 4 + 4].copy_from_slice(&[g, g, g, a]);
            }
        }
        3 => {
            for i in (0..pixels).rev() {
                let (r, g, b) = (rgba[i * 3], rgba[i * 3 + 1], rgba[i * 3 + 2]);
                rgba[i * 4..i * 4 + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
        _ => {}
    }
    Ok(DecodedTexture {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests;
