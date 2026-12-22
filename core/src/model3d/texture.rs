//! Decoding of texture images, kept out of `load` so the mesh can be shown first.

use rayon::prelude::*;

use super::error::ModelError;
use super::scene::{Texture, TextureSource};

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

/// A texture as 8-bit RGBA, rows top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes a PNG or JPEG texture. The format comes from the bytes, not from the extension or the
/// mime type, which files get wrong.
pub fn decode_texture(source: &TextureSource) -> Result<DecodedTexture, ModelError> {
    match source {
        TextureSource::File(path) => decode_bytes(&std::fs::read(path)?),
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

fn decode_png(bytes: &[u8]) -> Result<DecodedTexture, ModelError> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(bad_texture)?;
    let mut buf = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or_else(|| bad_texture("too large"))?
    ];
    let info = reader.next_frame(&mut buf).map_err(bad_texture)?;
    buf.truncate(info.buffer_size());
    let pixels = (info.width as usize) * (info.height as usize);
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

fn decode_jpeg(bytes: &[u8]) -> Result<DecodedTexture, ModelError> {
    let image = ::image::load_from_memory_with_format(bytes, ::image::ImageFormat::Jpeg)
        .map_err(bad_texture)?
        .into_rgba8();
    Ok(DecodedTexture {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

#[cfg(test)]
mod tests;
