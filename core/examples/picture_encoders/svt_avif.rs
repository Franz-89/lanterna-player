//! AVIF made by the SVT-AV1 of the bundled `ffmpeg`: pixels go in through one pipe, the AV1 data
//! comes back through another and `avif-serialize` writes the file around it.
//!
//! SVT-AV1 writes 4:2:0 only, so the alpha channel, which AVIF wants monochrome, comes from `rav1e`
//! or from SVT-AV1 with neutral chroma ([`Alpha`]).

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use avif_serialize::Aviffy;
use avif_serialize::constants::{ColorPrimaries, MatrixCoefficients, TransferCharacteristics};

#[derive(Clone, Copy, PartialEq)]
pub enum Primaries {
    Srgb,
    /// The trial pictures are all sRGB.
    #[cfg_attr(not(test), allow(dead_code))]
    DisplayP3,
}

/// Who encodes the transparency.
#[derive(Clone, Copy, PartialEq)]
pub enum Alpha {
    /// `rav1e`, one gray plane, as the AVIF specification asks.
    Monochrome,
    /// SVT-AV1: a gray picture with two flat chroma planes, against the specification.
    Svt,
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub preset: u8,
    pub crf: u8,
    /// `lp=1`; else SVT-AV1 takes the threads it likes.
    pub one_thread: bool,
    /// SVT-AV1's mode for still pictures, which has no preset above 9.
    pub still: bool,
    /// 0 to 4: VQ, PSNR, SSIM, still pictures (IQ), MS-SSIM.
    pub tune: Option<u8>,
    pub ten_bit: bool,
    pub primaries: Primaries,
    pub alpha: Alpha,
}

/// Pixels as they come: 8 bit, or 16 bit big-endian.
pub struct Source<'a> {
    pub width: usize,
    pub height: usize,
    /// 3 or 4.
    pub channels: usize,
    pub data: &'a [u8],
    pub deep: bool,
}

impl Source<'_> {
    fn sample_bytes(&self) -> usize {
        if self.deep { 2 } else { 1 }
    }

    /// A PPM of the colours or a PGM of the alpha channel: header and samples.
    fn netpbm(&self, alpha: bool) -> Vec<u8> {
        let size = self.sample_bytes();
        let (magic, kept) = if alpha { ("P5", 3..4) } else { ("P6", 0..3) };
        let max = if self.deep { 65_535 } else { 255 };
        let mut out = format!("{magic}\n{} {}\n{max}\n", self.width, self.height).into_bytes();
        if self.channels == kept.len() {
            out.extend_from_slice(self.data);
        } else {
            out.reserve(self.width * self.height * kept.len() * size);
            for pixel in self.data.chunks_exact(self.channels * size) {
                out.extend_from_slice(&pixel[kept.start * size..kept.end * size]);
            }
        }
        out
    }
}

/// The arguments of one encode: netpbm on the standard input, an MP4 of one frame on the output.
pub fn arguments(settings: &Settings, alpha: bool) -> Vec<String> {
    let primaries = match settings.primaries {
        Primaries::Srgb => "bt709",
        Primaries::DisplayP3 => "smpte432",
    };
    let format = if settings.ten_bit {
        "yuv420p10le"
    } else {
        "yuv420p"
    };
    let input_range = if alpha { ":in_range=full" } else { "" };
    let filter = format!(
        "scale=out_color_matrix=bt709:out_range=full{input_range},format={format},\
         setparams=range=pc:color_primaries={primaries}:color_trc=iec61966-2-1:colorspace=bt709"
    );
    let mut svt = Vec::new();
    if settings.one_thread {
        svt.push("lp=1".to_string());
    }
    if settings.still {
        svt.push("avif=1".to_string());
    }
    if let Some(tune) = settings.tune {
        svt.push(format!("tune={tune}"));
    }
    let demuxer = if alpha { "pgm_pipe" } else { "ppm_pipe" };
    let mut out: Vec<String> = [
        "-hide_banner",
        "-v",
        "error",
        "-filter_threads",
        "1",
        "-threads",
        "1",
        "-f",
        demuxer,
        "-i",
        "pipe:0",
        "-vf",
        &filter,
        "-c:v",
        "libsvtav1",
        "-preset",
        &settings.preset.to_string(),
        "-crf",
        &settings.crf.to_string(),
    ]
    .map(str::to_owned)
    .into();
    if !svt.is_empty() {
        out.extend(["-svtav1-params".into(), svt.join(":")]);
    }
    out.extend(
        [
            "-f",
            "mp4",
            "-movflags",
            "+frag_keyframe+empty_moov",
            "pipe:1",
        ]
        .map(str::to_owned),
    );
    out
}

/// Runs `ffmpeg` with `input` on its standard input and returns its output.
fn pipe(ffmpeg: &Path, args: &[String], input: &[u8]) -> Result<Vec<u8>, String> {
    let mut child = Command::new(ffmpeg)
        .args(args)
        .env("SVT_LOG", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start ffmpeg: {e}"))?;
    let mut stdin = child.stdin.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");
    let (mut output, mut errors) = (Vec::new(), Vec::new());
    std::thread::scope(|scope| {
        // A broken pipe is `ffmpeg` giving up; its status and messages say why.
        scope.spawn(move || stdin.write_all(input));
        scope.spawn(|| stderr.read_to_end(&mut errors));
        child.stdout.take().expect("piped").read_to_end(&mut output)
    })
    .map_err(|e| format!("reading ffmpeg: {e}"))?;
    let status = child.wait().map_err(|e| format!("ffmpeg: {e}"))?;
    if status.success() {
        Ok(output)
    } else {
        Err(String::from_utf8_lossy(&errors).trim().to_string())
    }
}

/// The payload of the `mdat` box: the AV1 data of the only frame, without temporal delimiter.
pub fn media_data(mp4: &[u8]) -> Option<&[u8]> {
    let mut at = 0;
    while let Some(header) = mp4.get(at..at + 8) {
        let size = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
        if &header[4..] == b"mdat" {
            return mp4.get(at + 8..at + size);
        }
        if size < 8 {
            break;
        }
        at += size;
    }
    None
}

/// The alpha channel as one gray plane from `rav1e`, on one thread.
fn monochrome(source: &Source, crf: u8, ten_bit: bool) -> Result<Vec<u8>, String> {
    let size = source.sample_bytes();
    let samples = source.data.chunks_exact(source.channels * size).map(|p| {
        if source.deep {
            u16::from_be_bytes([p[3 * size], p[3 * size + 1]])
        } else {
            u16::from(p[3]) * 257
        }
    });
    let scaled =
        |depth: u32| samples.map(move |v| (u32::from(v) * ((1 << depth) - 1) + 32_767) / 65_535);
    if ten_bit {
        let plane: Vec<u8> = scaled(10).flat_map(|v| (v as u16).to_le_bytes()).collect();
        gray_frame::<u16>(source, &plane, 10, crf)
    } else {
        let plane: Vec<u8> = scaled(8).map(|v| v as u8).collect();
        gray_frame::<u8>(source, &plane, 8, crf)
    }
}

fn gray_frame<T: rav1e::prelude::Pixel>(
    source: &Source,
    plane: &[u8],
    depth: usize,
    crf: u8,
) -> Result<Vec<u8>, String> {
    use rav1e::prelude::*;
    // `crf` runs from 0 to 63 and the quantizer of `rav1e` from 0 to 255.
    let quantizer = usize::from(crf) * 4;
    let config = Config::new()
        .with_threads(1)
        .with_encoder_config(EncoderConfig {
            width: source.width,
            height: source.height,
            bit_depth: depth,
            chroma_sampling: ChromaSampling::Cs400,
            pixel_range: PixelRange::Full,
            still_picture: true,
            quantizer,
            min_quantizer: quantizer as u8,
            speed_settings: SpeedSettings::from_preset(10),
            ..Default::default()
        });
    let fail = |e: EncoderStatus| format!("rav1e: {e}");
    let mut context: Context<T> = config.new_context().map_err(|e| e.to_string())?;
    let mut frame = context.new_frame();
    let sample = depth.div_ceil(8);
    frame.planes[0].copy_from_raw_u8(plane, source.width * sample, sample);
    context.send_frame(frame).map_err(fail)?;
    context.flush();
    let mut out = Vec::new();
    loop {
        match context.receive_packet() {
            Ok(packet) => out.extend(packet.data),
            Err(EncoderStatus::Encoded) => {}
            Err(EncoderStatus::LimitReached) => return Ok(out),
            Err(e) => return Err(fail(e)),
        }
    }
}

/// Encodes one picture. The colours and the alpha channel are encoded one after the other.
pub fn encode(
    ffmpeg: &Path,
    source: &Source,
    settings: &Settings,
    exif: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    let run = |alpha: bool| -> Result<Vec<u8>, String> {
        let mp4 = pipe(ffmpeg, &arguments(settings, alpha), &source.netpbm(alpha))?;
        media_data(&mp4)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| "ffmpeg wrote no picture".into())
    };
    let colour = run(false)?;
    let alpha = if source.channels == 4 {
        Some(match settings.alpha {
            Alpha::Monochrome => monochrome(source, settings.crf, settings.ten_bit)?,
            Alpha::Svt => run(true)?,
        })
    } else {
        None
    };
    let mut container = Aviffy::new();
    container
        .set_seq_profile(0)
        .set_chroma_subsampling((true, true))
        .set_color_primaries(match settings.primaries {
            Primaries::Srgb => ColorPrimaries::Bt709,
            Primaries::DisplayP3 => ColorPrimaries::DisplayP3,
        })
        .set_transfer_characteristics(TransferCharacteristics::Srgb)
        // Not BT.601, the default of the crate, which would leave the `colr` box out for sRGB.
        .set_matrix_coefficients(MatrixCoefficients::Bt709)
        .set_full_color_range(true);
    if let Some(exif) = exif {
        // With the offset of the TIFF header in front, the crate writes one extent; `ffmpeg`
        // cannot open a file whose item has two, which is what a bare TIFF block gives.
        container.set_exif([&[0; 4], exif].concat());
    }
    let mut out = Vec::new();
    container
        .write(
            &mut out,
            &colour,
            alpha.as_deref(),
            source.width as u32,
            source.height as u32,
            if settings.ten_bit { 10 } else { 8 },
        )
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// What the tests read back and compare against.
#[cfg(test)]
pub mod checks {
    /// The widest and the tallest picture SVT-AV1 takes.
    pub const MAX_WIDTH: usize = 16_384;
    pub const MAX_HEIGHT: usize = 8_704;

    /// The fields of an AV1 sequence header that the container repeats.
    #[derive(Debug, PartialEq)]
    pub struct SequenceHeader {
        pub still_picture: bool,
        pub monochrome: bool,
        /// Primaries, transfer characteristics, matrix coefficients.
        pub colour: (u8, u8, u8),
        pub full_range: bool,
    }

    struct Bits<'a> {
        data: &'a [u8],
        at: usize,
    }

    impl Bits<'_> {
        fn read(&mut self, count: usize) -> Option<u32> {
            let mut value = 0;
            for _ in 0..count {
                let byte = self.data.get(self.at / 8)?;
                value = value << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
                self.at += 1;
            }
            Some(value)
        }

        fn flag(&mut self) -> Option<bool> {
            Some(self.read(1)? == 1)
        }
    }

    /// Reads the first sequence header of a run of OBUs. Gives up on timing information, which neither
    /// encoder writes for a still picture.
    pub fn sequence_header(obus: &[u8]) -> Option<SequenceHeader> {
        let mut at = 0;
        loop {
            let first = *obus.get(at)?;
            at += 1 + usize::from(first >> 2 & 1);
            let (mut size, mut shift) = (0usize, 0);
            loop {
                let byte = *obus.get(at)?;
                at += 1;
                size |= usize::from(byte & 0x7f) << shift;
                shift += 7;
                if byte & 0x80 == 0 {
                    break;
                }
            }
            if first >> 3 & 0xf == 1 {
                return sequence_payload(obus.get(at..at + size)?);
            }
            at += size;
        }
    }

    fn sequence_payload(data: &[u8]) -> Option<SequenceHeader> {
        let mut b = Bits { data, at: 0 };
        let profile = b.read(3)?;
        let still_picture = b.flag()?;
        let reduced = b.flag()?;
        if reduced {
            b.read(5)?;
        } else {
            if b.flag()? {
                return None;
            }
            let display_delay = b.flag()?;
            for _ in 0..=b.read(5)? {
                b.read(12)?;
                if b.read(5)? > 7 {
                    b.read(1)?;
                }
                if display_delay && b.flag()? {
                    b.read(4)?;
                }
            }
        }
        let (width_bits, height_bits) = (b.read(4)?, b.read(4)?);
        b.read(width_bits as usize + 1)?;
        b.read(height_bits as usize + 1)?;
        if !reduced && b.flag()? {
            b.read(7)?;
        }
        // Superblock size, filter intra, intra edge filter.
        b.read(3)?;
        if !reduced {
            // Inter-intra, masked compound, warped motion, dual filter.
            b.read(4)?;
            let order_hint = b.flag()?;
            if order_hint {
                b.read(2)?;
            }
            let screen_tools = if b.flag()? { 2 } else { b.read(1)? };
            if screen_tools > 0 && !b.flag()? {
                b.read(1)?;
            }
            if order_hint {
                b.read(3)?;
            }
        }
        // Superresolution, CDEF, restoration.
        b.read(3)?;
        if b.flag()? && profile == 2 {
            b.read(1)?;
        }
        let monochrome = profile != 1 && b.flag()?;
        let colour = if b.flag()? {
            (b.read(8)? as u8, b.read(8)? as u8, b.read(8)? as u8)
        } else {
            (2, 2, 2)
        };
        // Identity matrix with sRGB curve has no range bit.
        let full_range = colour == (1, 13, 0) || b.flag()?;
        Some(SequenceHeader {
            still_picture,
            monochrome,
            colour,
            full_range,
        })
    }
}
