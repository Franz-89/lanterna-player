//! JPEG XL to PNG / APNG converter using the pure-Rust `jxl` decoder.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use jxl::api::{
    AlphaMode, Endianness, Event, ExtraChannel, JxlBitDepth, JxlColorEncoding, JxlColorProfile,
    JxlColorType, JxlDataFormat, JxlDecoder, JxlDecoderOptions, JxlOutputBuffer, JxlPixelFormat,
    JxlPrimaries, JxlTransferFunction, JxlWhitePoint, ProfileLevel,
};

use crate::error::{CoreError, Result};

use super::png_out::{Animation, ColorProfile, PngSpec, PngWriter};
use super::{MAX_SOURCE_BYTES, check_dimensions, check_file_size};

/// Most bytes read to find the header: it may follow a profile or a preview.
const MAX_HEADER_BYTES: u64 = 4 * 1024 * 1024;

pub(super) fn header(source: &Path) -> Result<super::JxlHeader> {
    let mut data = Vec::new();
    File::open(source)?
        .take(MAX_HEADER_BYTES)
        .read_to_end(&mut data)?;
    let mut input = data.as_slice();
    let mut options = JxlDecoderOptions::default();
    options.adjust_orientation = true;
    options.skip_preview = true;
    options.max_profile_level = ProfileLevel::Main10;
    let mut decoder = JxlDecoder::new(options);
    advance(&mut decoder, &mut input, None)?;
    let info = decoder
        .basic_info()
        .ok_or_else(|| CoreError::Io("missing JPEG XL basic info".into()))?;
    let side = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    Ok(super::JxlHeader {
        size: (side(info.size.0), side(info.size.1)),
        alpha: info
            .extra_channels
            .iter()
            .any(|c| c.ec_type == ExtraChannel::Alpha),
        deep: !matches!(info.bit_depth, JxlBitDepth::Int { bits_per_sample } if bits_per_sample <= 8),
        animated: info.animation.is_some(),
    })
}

pub(super) fn convert(source: &Path, out: &Path) -> Result<()> {
    check_file_size(source, MAX_SOURCE_BYTES)?;
    let mut data = Vec::new();
    File::open(source)?
        .take(MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_SOURCE_BYTES {
        return Err(CoreError::Io("JPEG XL file exceeds size limit".into()));
    }

    let mut input = data.as_slice();
    let mut options = JxlDecoderOptions::default();
    options.adjust_orientation = true;
    options.coalescing = true;
    options.skip_preview = true;
    options.alpha_mode = AlphaMode::Unpremultiplied;
    options.max_profile_level = ProfileLevel::Main10;
    let mut decoder = JxlDecoder::new(options);

    match advance(&mut decoder, &mut input, None)? {
        Event::BasicInfo => {}
        _ => return Err(CoreError::Io("truncated JPEG XL header".into())),
    }

    let info = decoder
        .basic_info()
        .ok_or_else(|| CoreError::Io("missing JPEG XL basic info".into()))?
        .clone();
    let width = u32::try_from(info.size.0)
        .map_err(|_| CoreError::Io("JPEG XL width exceeds limit".into()))?;
    let height = u32::try_from(info.size.1)
        .map_err(|_| CoreError::Io("JPEG XL height exceeds limit".into()))?;
    check_dimensions(width, height)?;

    let is_gray = decoder
        .current_pixel_format()
        .is_some_and(|p| p.color_type.is_grayscale());
    let has_alpha = info
        .extra_channels
        .iter()
        .any(|ec| ec.ec_type == ExtraChannel::Alpha);
    let use_16bit = match info.bit_depth {
        JxlBitDepth::Int { bits_per_sample } => bits_per_sample > 8,
        JxlBitDepth::Float { .. } => true,
    };

    let (jxl_color, png_color) = match (is_gray, has_alpha) {
        (true, false) => (JxlColorType::Grayscale, png::ColorType::Grayscale),
        (true, true) => (JxlColorType::GrayscaleAlpha, png::ColorType::GrayscaleAlpha),
        (false, false) => (JxlColorType::Rgb, png::ColorType::Rgb),
        (false, true) => (JxlColorType::Rgba, png::ColorType::Rgba),
    };
    let (data_format, png_depth, bytes_per_sample) = if use_16bit {
        (
            JxlDataFormat::U16 {
                endianness: Endianness::BigEndian,
                bit_depth: 16,
            },
            png::BitDepth::Sixteen,
            2usize,
        )
    } else {
        (
            JxlDataFormat::U8 { bit_depth: 8 },
            png::BitDepth::Eight,
            1usize,
        )
    };

    decoder
        .set_pixel_format(JxlPixelFormat {
            color_type: jxl_color,
            color_data_format: Some(data_format),
            extra_channel_format: vec![None; info.extra_channels.len()],
        })
        .map_err(|e| CoreError::Io(e.to_string()))?;

    let (cicp, icc_owned) = resolve_color_profile(decoder.output_color_profile(), is_gray);
    let profile = match (cicp, icc_owned.as_deref()) {
        (Some(c), _) => ColorProfile::Cicp(c),
        (None, Some(icc)) => ColorProfile::Icc(icc),
        (None, None) => ColorProfile::None,
    };

    let animation = if let Some(anim) = &info.animation {
        let count = count_frames(&data)?;
        if count == 0 {
            return Err(CoreError::Io("JPEG XL has no visible frames".into()));
        }
        if count > 1 {
            let frames = u32::try_from(count)
                .map_err(|_| CoreError::Io("JPEG XL frame count overflow".into()))?;
            Some(Animation {
                frames,
                loops: anim.num_loops,
            })
        } else {
            None
        }
    } else {
        None
    };
    let expected_frames = animation.as_ref().map_or(1, |a| a.frames);
    let is_animated = animation.is_some();

    let bytes_per_row = (width as usize)
        .checked_mul(jxl_color.samples_per_pixel())
        .and_then(|n| n.checked_mul(bytes_per_sample))
        .ok_or_else(|| CoreError::Io("JPEG XL row size overflow".into()))?;
    let frame_bytes = bytes_per_row
        .checked_mul(height as usize)
        .ok_or_else(|| CoreError::Io("JPEG XL frame size overflow".into()))?;

    // Guarantee 2-byte alignment for 16-bit output without unsafe code.
    // A header can promise gigabytes: the pages come lazily, and a refused size is an error.
    let mut storage = crate::common::util::zeroed_bytes(frame_bytes + 1)
        .ok_or_else(|| CoreError::Io("JPEG XL picture is too large for the memory".into()))?;
    let offset = if use_16bit {
        storage.as_ptr().align_offset(2).min(1)
    } else {
        0
    };
    let pixels = &mut storage[offset..offset + frame_bytes];

    let mut writer = PngWriter::create(
        out,
        PngSpec {
            width,
            height,
            color: png_color,
            depth: png_depth,
            profile,
            exif: None,
            animation,
        },
    )?;

    let mut frames_written = 0u32;
    loop {
        match advance(&mut decoder, &mut input, None)? {
            Event::FrameHeader => {
                let delay = if is_animated {
                    let ms = decoder
                        .frame_header()
                        .and_then(|h| h.duration)
                        .unwrap_or(0.0);
                    Some(delay_fraction(ms))
                } else {
                    None
                };
                let mut out_bufs = [JxlOutputBuffer::new(pixels, height as usize, bytes_per_row)];
                match advance(&mut decoder, &mut input, Some(&mut out_bufs))? {
                    Event::FrameComplete { .. } => {}
                    _ => return Err(CoreError::Io("truncated JPEG XL frame".into())),
                }
                if frames_written >= expected_frames {
                    return Err(CoreError::Io("unexpected extra JPEG XL frame".into()));
                }
                writer.write_frame(pixels, delay)?;
                frames_written += 1;
            }
            Event::Complete => break,
            _ => return Err(CoreError::Io("unexpected JPEG XL decoder state".into())),
        }
    }

    if frames_written != expected_frames {
        return Err(CoreError::Io("truncated JPEG XL animation".into()));
    }
    writer.finish()
}

/// Counts visible frames in an animated JPEG XL without decoding pixel sections.
fn count_frames(data: &[u8]) -> Result<usize> {
    let mut input = data;
    let mut options = JxlDecoderOptions::default();
    options.scan_frames_only = true;
    options.skip_preview = true;
    options.max_profile_level = ProfileLevel::Main10;
    let mut decoder = JxlDecoder::new(options);

    loop {
        match advance(&mut decoder, &mut input, None)? {
            Event::Complete => return Ok(decoder.scanned_frames().len()),
            Event::BasicInfo | Event::FrameHeader | Event::FrameComplete { .. } => {}
            Event::NeedMoreInput { .. } => {
                return Err(CoreError::Io("truncated JPEG XL file".into()));
            }
        }
    }
}

/// Steps `decoder` until a non-`NeedMoreInput` event arrives, treating EOF on `NeedMoreInput` as
/// a truncation error.
fn advance(
    decoder: &mut JxlDecoder,
    input: &mut &[u8],
    mut buffers: Option<&mut [JxlOutputBuffer]>,
) -> Result<Event> {
    loop {
        let before = input.len();
        let event = decoder
            .process(input, buffers.as_deref_mut(), None)
            .map_err(|e| CoreError::Io(e.to_string()))?;
        match event {
            Event::NeedMoreInput { .. } => {
                if input.len() == before {
                    return Err(CoreError::Io("truncated JPEG XL file".into()));
                }
            }
            other => return Ok(other),
        }
    }
}

/// Maps the decoder's output colour profile to a PNG `cICP` 4-tuple when PNG can name it,
/// or falls back to an ICC profile for `iCCP`.
fn resolve_color_profile(
    profile: Option<&JxlColorProfile>,
    is_gray: bool,
) -> (Option<[u8; 4]>, Option<Vec<u8>>) {
    let Some(profile) = profile else {
        return (None, None);
    };
    if !is_gray && let Some(cicp) = profile_to_cicp(profile) {
        return (Some(cicp), None);
    }
    let icc = profile.try_as_icc().map(|c| c.into_owned());
    (None, icc)
}

fn profile_to_cicp(profile: &JxlColorProfile) -> Option<[u8; 4]> {
    let JxlColorProfile::Simple(JxlColorEncoding::RgbColorSpace {
        white_point,
        primaries,
        transfer_function,
        ..
    }) = profile
    else {
        return None;
    };
    let primaries_code: u8 = match (white_point, primaries) {
        (JxlWhitePoint::D65, JxlPrimaries::SRGB) => 1,
        (JxlWhitePoint::D65, JxlPrimaries::BT2100) => 9,
        (JxlWhitePoint::D65, JxlPrimaries::P3) => 12,
        (JxlWhitePoint::DCI, JxlPrimaries::P3) => 11,
        _ => return None,
    };
    let tf_code: u8 = match transfer_function {
        JxlTransferFunction::BT709 => 1,
        JxlTransferFunction::Linear => 8,
        JxlTransferFunction::SRGB => 13,
        JxlTransferFunction::PQ => 16,
        JxlTransferFunction::DCI => 17,
        JxlTransferFunction::HLG => 18,
        JxlTransferFunction::Gamma(_) => return None,
    };
    // Matrix coefficients = 0 (RGB identity), full range = 1.
    Some([primaries_code, tf_code, 0, 1])
}

/// Turns a frame duration in milliseconds into an APNG `(numerator, denominator)` fraction.
pub(super) fn delay_fraction(duration_ms: f64) -> (u16, u16) {
    if !duration_ms.is_finite() || duration_ms <= 0.0 {
        return (0, 1000);
    }
    let max = f64::from(u16::MAX);
    let ms = duration_ms.round();
    if ms <= max {
        return (ms as u16, 1000);
    }
    let cs = (duration_ms / 10.0).round();
    if cs <= max {
        return (cs as u16, 100);
    }
    let ds = (duration_ms / 100.0).round();
    if ds <= max {
        return (ds as u16, 10);
    }
    let s = (duration_ms / 1000.0).round().min(max);
    (s as u16, 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/image")
            .join(name)
    }

    #[test]
    fn still_jxl_converts_to_png_with_expected_size_and_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("still.png");
        convert(&fixture("still.jxl"), &out).unwrap();

        let decoder = png::Decoder::new(std::io::BufReader::new(File::open(&out).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let info = reader.info();
        let (width, height) = (info.width, info.height);
        assert!(width > 0 && height > 0);
        assert!(info.animation_control.is_none());
        let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut buf).unwrap();
        assert_eq!((frame.width, frame.height), (width, height));
        assert!(buf[..frame.buffer_size()].iter().any(|&b| b != 0));
    }

    #[test]
    fn animated_jxl_converts_to_apng_with_frames_and_duration() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("anim.png");
        convert(&fixture("animated.jxl"), &out).unwrap();

        let sniffed = crate::image::sniff(&out).unwrap();
        assert_eq!(sniffed.format, crate::image::ImageFormat::Png);
        assert!(sniffed.animated);
        assert_eq!(sniffed.frame_count, Some(3));
        assert!((sniffed.duration.unwrap_or(0.0) - 0.6).abs() < 1e-3);
    }

    #[test]
    fn truncated_jxl_returns_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let raw = std::fs::read(fixture("still.jxl")).unwrap();
        let truncated = dir.path().join("cut.jxl");
        std::fs::write(&truncated, &raw[..raw.len().min(64)]).unwrap();
        let out = dir.path().join("cut.png");
        assert!(convert(&truncated, &out).is_err());
    }
}
