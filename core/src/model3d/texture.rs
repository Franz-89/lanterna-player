//! Decoding of texture images, kept out of `load` so the mesh can be shown first.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};

use rayon::prelude::*;

use super::error::ModelError;
use super::resource::{self, TEXTURE_LIMIT};
use super::scene::{Combine, Texture, TextureRole, TextureSource};

mod bump;
mod combine;
mod ktx2;
mod webp;

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Images with more pixels than an 8192 x 8192 one are refused before they are decoded: a few
/// bytes of header can promise gigabytes of pixels.
const MAX_PIXELS: u64 = 8192 * 8192;
/// What a decoder may allocate for itself besides the output.
const DECODER_BYTES: usize = 128 << 20;

/// Bytes the textures being decoded at one moment may take (the finished pixels and what the
/// decoder needs besides); one image alone may exceed it.
const IN_FLIGHT_BYTES: usize = 1 << 30;
/// Bytes of pixels `decode_all` keeps in total; textures past it are refused.
const TOTAL_BYTES: usize = 3 << 30;

/// A texture as 8-bit RGBA, rows top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes a PNG, JPEG, WebP or KTX2 texture. The format comes from the bytes, not from the
/// extension or the mime type, which files get wrong. Images above 8192 x 8192 pixels are refused.
pub fn decode_texture(source: &TextureSource) -> Result<DecodedTexture, ModelError> {
    match source {
        TextureSource::File(path) => decode_bytes(&resource::read(path, TEXTURE_LIMIT)?),
        TextureSource::Embedded { bytes, .. } => decode_bytes(bytes),
        TextureSource::Choice(choices) => first_that_decodes(choices, decode_texture),
        TextureSource::Combined(c) => Ok(combine::gather(c, decode_texture)?.build()),
    }
}

/// The result of `decode` for the first of `choices` that gives one; when none does, the error of
/// the first (the one the file preferred).
fn first_that_decodes<T>(
    choices: &[TextureSource],
    mut decode: impl FnMut(&TextureSource) -> Result<T, ModelError>,
) -> Result<T, ModelError> {
    let mut first_error = None;
    for choice in choices {
        match decode(choice) {
            Ok(done) => return Ok(done),
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    Err(first_error.unwrap_or_else(|| bad_texture("the texture has no image")))
}

/// Decodes a texture of a scene as its role says: a bump map becomes a normal map (see [`bump`]), the
/// rest is the decoded image as it is.
pub fn decode_scene_texture(texture: &Texture) -> Result<DecodedTexture, ModelError> {
    decode_texture(&texture.source).map(|decoded| for_role(decoded, texture))
}

fn for_role(decoded: DecodedTexture, texture: &Texture) -> DecodedTexture {
    match texture.role {
        TextureRole::Bump { strength } => {
            bump::to_normal_map(decoded, strength, (texture.wrap_s, texture.wrap_t))
        }
        _ => decoded,
    }
}

/// Decodes all textures on all cores; the results are in the order of `textures`.
///
/// Big images wait for each other: no more than [`IN_FLIGHT_BYTES`] are being decoded at once, and
/// the pixels of all results together stay under [`TOTAL_BYTES`] (a texture past that is an error).
pub fn decode_all(textures: &[Texture]) -> Vec<Result<DecodedTexture, ModelError>> {
    let budget = Budget::default();
    let kept = AtomicUsize::new(0);
    textures
        .par_iter()
        .map(|t| decode_then(&t.source, &budget, &kept, &|decoded| for_role(decoded, t)))
        .collect()
}

/// Bytes of decoding work in flight for [`decode_reduced`]: a thumbnail must not take much memory.
const REDUCED_IN_FLIGHT_BYTES: usize = 256 << 20;

/// Decodes the textures that a still picture needs and hands each over already reduced by `reduce`
/// (which sees the full-size pixels and returns a small copy), so only the small ones are kept.
/// At most [`REDUCED_IN_FLIGHT_BYTES`] of full-size pixels are being decoded at once (one bigger image
/// runs alone); the results are in the order of `sources`.
pub(super) fn decode_reduced<T: Send>(
    sources: &[&TextureSource],
    reduce: impl Fn(DecodedTexture) -> T + Sync,
) -> Vec<Result<T, ModelError>> {
    let budget = Budget::new(REDUCED_IN_FLIGHT_BYTES);
    sources
        .par_iter()
        .map(|source| {
            // Each image counts alone against the total: only its reduced copy outlives the call.
            let kept = AtomicUsize::new(0);
            decode_then(source, &budget, &kept, &reduce)
        })
        .collect()
}

/// Bytes of decoding work in flight, with the threads that wait for room.
struct Budget {
    limit: usize,
    used: Mutex<usize>,
    freed: Condvar,
    /// The most that was reserved at one moment.
    peak: AtomicUsize,
}

impl Default for Budget {
    fn default() -> Self {
        Self::new(IN_FLIGHT_BYTES)
    }
}

impl Budget {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            used: Mutex::new(0),
            freed: Condvar::new(),
            peak: AtomicUsize::new(0),
        }
    }

    fn acquire(&self, bytes: usize) {
        let mut used = self.used.lock().unwrap_or_else(|e| e.into_inner());
        // An image bigger than the whole budget still runs, alone.
        while *used > 0 && *used + bytes > self.limit {
            used = self.freed.wait(used).unwrap_or_else(|e| e.into_inner());
        }
        *used += bytes;
        self.peak.fetch_max(*used, Relaxed);
    }

    fn release(&self, bytes: usize) {
        *self.used.lock().unwrap_or_else(|e| e.into_inner()) -= bytes;
        self.freed.notify_all();
    }
}

/// Decodes `source` with `then` applied to the pixels while their room is still reserved.
fn decode_then<T>(
    source: &TextureSource,
    budget: &Budget,
    kept: &AtomicUsize,
    then: &dyn Fn(DecodedTexture) -> T,
) -> Result<T, ModelError> {
    match source {
        TextureSource::Choice(choices) => {
            first_that_decodes(choices, |choice| decode_then(choice, budget, kept, then))
        }
        TextureSource::Combined(c) => decode_combined(c, budget, kept, then),
        _ => decode_one(source, budget, kept, then),
    }
}

/// A combined texture: its images come one at a time, each under the budget, and the finished
/// image is reserved when they are all gathered, so the budget never holds more than one image.
fn decode_combined<T>(
    combine: &Combine,
    budget: &Budget,
    kept: &AtomicUsize,
    then: &dyn Fn(DecodedTexture) -> T,
) -> Result<T, ModelError> {
    let gathered = combine::gather(combine, |part| {
        decode_then(part, budget, &AtomicUsize::new(0), &|decoded| decoded)
    })?;
    let output = gathered.output_bytes();
    if kept.fetch_add(output, Relaxed).saturating_add(output) > TOTAL_BYTES {
        kept.fetch_sub(output, Relaxed);
        return Err(bad_texture("the textures together are too large"));
    }
    budget.acquire(output);
    let done = then(gathered.build());
    budget.release(output);
    Ok(done)
}

fn decode_one<T>(
    source: &TextureSource,
    budget: &Budget,
    kept: &AtomicUsize,
    then: impl FnOnce(DecodedTexture) -> T,
) -> Result<T, ModelError> {
    let file;
    let bytes: &[u8] = match source {
        TextureSource::File(path) => {
            file = resource::read(path, TEXTURE_LIMIT)?;
            &file
        }
        TextureSource::Embedded { bytes, .. } => bytes,
        TextureSource::Choice(_) | TextureSource::Combined(_) => {
            unreachable!("a choice or a combination is resolved by decode_then")
        }
    };
    // The header says what the pixels will take; a header that cannot be read is the decoder's error.
    let pixels = header_pixels(bytes).unwrap_or(0);
    let output = pixels.saturating_mul(4);
    // What a decoder holds besides the pixels counts in the room it reserves, not in what is kept.
    let working = output.saturating_add(if ktx2::is_ktx2(bytes) {
        ktx2::extra_bytes(bytes)
    } else {
        0
    });
    if kept.fetch_add(output, Relaxed).saturating_add(output) > TOTAL_BYTES {
        kept.fetch_sub(output, Relaxed);
        return Err(bad_texture("the textures together are too large"));
    }
    budget.acquire(working);
    let decoded = decode_bytes(bytes).map(then);
    budget.release(working);
    if decoded.is_err() {
        kept.fetch_sub(output, Relaxed);
    }
    decoded
}

/// The pixel count a PNG, JPEG, WebP or KTX2 header states.
fn header_pixels(bytes: &[u8]) -> Option<usize> {
    let (w, h) = if bytes.starts_with(PNG_MAGIC) {
        let ihdr = bytes.get(12..24)?;
        if &ihdr[..4] != b"IHDR" {
            return None;
        }
        let be = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        (be(&ihdr[4..8]), be(&ihdr[8..12]))
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        use ::image::ImageDecoder;
        ::image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(bytes))
            .ok()?
            .dimensions()
    } else if webp::is_webp(bytes) {
        webp::dimensions(bytes)?
    } else if ktx2::is_ktx2(bytes) {
        ktx2::dimensions(bytes)?
    } else {
        return None;
    };
    let pixels = u64::from(w) * u64::from(h);
    (pixels <= MAX_PIXELS).then_some(pixels as usize)
}

fn decode_bytes(bytes: &[u8]) -> Result<DecodedTexture, ModelError> {
    if bytes.starts_with(PNG_MAGIC) {
        decode_png(bytes)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        decode_jpeg(bytes)
    } else if webp::is_webp(bytes) {
        guarded(|| webp::decode(bytes))
    } else if ktx2::is_ktx2(bytes) {
        guarded(|| ktx2::decode(bytes))
    } else {
        Err(ModelError::Unsupported("this texture image format".into()))
    }
}

/// Runs a decoder that is not ours: a panic inside it (a bug a damaged file reached) becomes an
/// error of this one texture instead of taking the thread, and with it the app, down.
fn guarded(
    decode: impl FnOnce() -> Result<DecodedTexture, ModelError>,
) -> Result<DecodedTexture, ModelError> {
    catch_unwind(AssertUnwindSafe(decode))
        .unwrap_or_else(|_| Err(bad_texture("the decoder failed on this image")))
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
    // One buffer of the final size: the frame is written at its start and spread to RGBA in place.
    let frame = reader
        .output_buffer_size()
        .ok_or_else(|| bad_texture("too large"))?;
    let mut rgba = vec![0u8; frame.max(pixels * 4)];
    let info = reader.next_frame(&mut rgba[..frame]).map_err(bad_texture)?;
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(bad_texture("palette was not expanded")),
    };
    let pixels = info.width as usize * info.height as usize;
    if info.buffer_size() < pixels * channels {
        return Err(bad_texture("the frame is shorter than its size"));
    }
    rgba.truncate(pixels * 4);
    spread_to_rgba(&mut rgba, pixels, channels);
    Ok(DecodedTexture {
        width: info.width,
        height: info.height,
        rgba,
    })
}

/// Turns `pixels` pixels of `channels` bytes each, at the start of `rgba`, into RGBA. It works from
/// the last pixel backwards: a pixel is read before its place (or one after it) is written.
fn spread_to_rgba(rgba: &mut [u8], pixels: usize, channels: usize) {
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
    spread_to_rgba(&mut rgba, pixels, channels);
    Ok(DecodedTexture {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests;
