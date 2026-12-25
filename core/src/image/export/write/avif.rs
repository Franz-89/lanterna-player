//! AVIF. The colours of an opaque picture go through the SVT-AV1 of `ffmpeg` (4:2:0, the pixels
//! through a pipe) and `avif-serialize` writes the file around them; the transparency, which AVIF
//! wants monochrome and SVT-AV1 cannot write so, is a second picture made by `rav1e`. Without
//! SVT-AV1, or for sizes it does not take, `ravif` makes the whole file.
//!
//! `rav1e` and `ravif` encode in one call that cannot be stopped: they run on a thread of their own,
//! which a cancel leaves.

use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use avif_serialize::Aviffy;
use avif_serialize::constants::{ColorPrimaries, MatrixCoefficients, TransferCharacteristics};

use crate::common::priority;
use crate::common::process::{self, CANCELLED};
use crate::convert::{Failure, Quality};
use crate::image::edit::ColorSpace;

use super::super::Picture;
use super::{Encoders, Raster, Want, running, same_space};

/// The smallest side and the widest and tallest picture SVT-AV1 is given.
const SVT_SMALLEST: u32 = 4;
const SVT_WIDEST: u32 = 16_384;
const SVT_TALLEST: u32 = 8_704;
/// The most `ravif` is given: about 25 seconds, and a third of the memory of a batch of pictures.
const RAVIF_PIXELS: u64 = 24_000_000;
/// The quantizer of the `rav1e` alpha, 0 to 255, at every level.
const ALPHA_QUANTIZER: u8 = 56;
/// Far longer than the largest picture takes.
const TIMEOUT: Duration = Duration::from_secs(600);

#[cfg(test)]
thread_local! {
    /// Told when this thread is about to start `ffmpeg`.
    pub(super) static STARTING_FFMPEG: std::cell::RefCell<Option<mpsc::Sender<()>>> =
        const { std::cell::RefCell::new(None) };
}

pub(super) fn svt_takes((width, height): (u32, u32)) -> bool {
    width.min(height) >= SVT_SMALLEST && width <= SVT_WIDEST && height <= SVT_TALLEST
}

/// Whether a picture of this size can be written with what `encoders` has.
pub(super) fn fits((width, height): (u32, u32), encoders: &Encoders) -> bool {
    encoders.svt_av1.is_some() && svt_takes((width, height))
        || u64::from(width) * u64::from(height) <= RAVIF_PIXELS
}

pub(super) fn encode(
    picture: &Picture,
    quality: Quality,
    encoders: &Encoders,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Failure> {
    let size = (picture.pixels.width(), picture.pixels.height());
    match &encoders.svt_av1 {
        Some(ffmpeg) if svt_takes(size) => with_svt(picture, quality, ffmpeg, cancel),
        // `fits` was asked: the picture is small enough.
        _ => with_ravif(picture, quality, cancel),
    }
}

/// An EXIF block as the container has to be given it: behind the offset of its TIFF header. A bare
/// TIFF block is written as an item of two extents, which `ffmpeg` cannot open.
fn tiff_item(exif: &[u8]) -> Vec<u8> {
    [&[0; 4], exif].concat()
}

/// The arguments of one encode: a PPM on the standard input, an MP4 of one frame on the output.
fn arguments(crf: u8, p3: bool) -> Vec<OsString> {
    let primaries = if p3 { "smpte432" } else { "bt709" };
    // Without the two flags the fast conversion is one level off: a grey 128 comes back 126.
    let filter = format!(
        "scale=out_color_matrix=bt709:out_range=full:flags=accurate_rnd+full_chroma_int,\
         format=yuv420p,\
         setparams=range=pc:color_primaries={primaries}:color_trc=iec61966-2-1:colorspace=bt709"
    );
    let crf = crf.to_string();
    [
        "-hide_banner",
        "-v",
        "error",
        "-filter_threads",
        "1",
        "-threads",
        "1",
        "-f",
        "ppm_pipe",
        "-i",
        "pipe:0",
        "-vf",
        &filter,
        "-c:v",
        "libsvtav1",
        "-preset",
        "7",
        "-crf",
        &crf,
        "-svtav1-params",
        "lp=1:avif=1",
        "-f",
        "mp4",
        "-movflags",
        "+frag_keyframe+empty_moov",
        "pipe:1",
    ]
    .map(OsString::from)
    .into()
}

/// The payload of the `mdat` box: the AV1 data of the only frame.
fn media_data(mp4: &[u8]) -> Option<&[u8]> {
    let mut at = 0;
    while let Some(header) = mp4.get(at..at + 8) {
        let size = u32::from_be_bytes(header[..4].try_into().ok()?) as usize;
        if &header[4..] == b"mdat" {
            return mp4.get(at + 8..at.checked_add(size)?);
        }
        if size < 8 {
            break;
        }
        at = at.checked_add(size)?;
    }
    None
}

fn with_svt(
    picture: &Picture,
    quality: Quality,
    ffmpeg: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Failure> {
    let crf = match quality {
        Quality::High => 20,
        Quality::Medium => 28,
        Quality::Small => 35,
    };
    // Display P3 is marked as such; any other space becomes sRGB.
    let p3 = same_space(&picture.space, &ColorSpace::display_p3());
    let mut raster = Raster::of(
        picture,
        Want {
            srgb: !p3,
            ..Want::default()
        },
        cancel,
    )?;
    raster.fill_hidden(cancel)?;
    let (width, height, channels) = (raster.width, raster.height, raster.channels);
    let data = raster.bytes();
    let mut ppm = format!("P6\n{width} {height}\n255\n").into_bytes();
    ppm.reserve(width as usize * height as usize * 3);
    for row in data.chunks_exact(width as usize * channels) {
        running(cancel)?;
        for pixel in row.chunks_exact(channels) {
            ppm.extend_from_slice(&pixel[..3]);
        }
    }
    let alpha: Option<Vec<u8>> =
        (channels == 4).then(|| data.iter().skip(3).step_by(4).copied().collect());
    drop(raster);
    #[cfg(test)]
    STARTING_FFMPEG.with_borrow(|told| told.as_ref().map(|told| told.send(())));
    let run = process::run_fed(
        ffmpeg,
        &arguments(crf, p3),
        ("SVT_LOG", "1"),
        ppm,
        TIMEOUT,
        cancel,
    );
    let mp4 = match run {
        Ok(mp4) => mp4,
        Err(why) if why == CANCELLED => return Err(Failure::Cancelled),
        Err(why) => return Err(Failure::Tool(why)),
    };
    let colour = media_data(&mp4)
        .ok_or_else(|| Failure::Tool("ffmpeg wrote no picture".into()))?
        .to_vec();
    let alpha = match alpha {
        Some(plane) => Some(abandonable(cancel, move || {
            monochrome(plane, width as usize, height as usize)
        })??),
        None => None,
    };
    let mut container = Aviffy::new();
    container
        .set_seq_profile(0)
        .set_chroma_subsampling((true, true))
        .set_color_primaries(if p3 {
            ColorPrimaries::DisplayP3
        } else {
            ColorPrimaries::Bt709
        })
        .set_transfer_characteristics(TransferCharacteristics::Srgb)
        // Not BT.601, the default of the crate, which would leave the `colr` box out for sRGB.
        .set_matrix_coefficients(MatrixCoefficients::Bt709)
        .set_full_color_range(true);
    if let Some(exif) = &picture.exif {
        container.set_exif(tiff_item(exif));
    }
    let mut out = Vec::new();
    container
        .write(&mut out, &colour, alpha.as_deref(), width, height, 8)
        .map_err(|e| Failure::Tool(e.to_string()))?;
    Ok(out)
}

/// The alpha channel as one gray plane from `rav1e`, on one thread.
fn monochrome(plane: Vec<u8>, width: usize, height: usize) -> Result<Vec<u8>, Failure> {
    use rav1e::prelude::*;
    let config = Config::new()
        .with_threads(1)
        .with_encoder_config(EncoderConfig {
            width,
            height,
            bit_depth: 8,
            chroma_sampling: ChromaSampling::Cs400,
            pixel_range: PixelRange::Full,
            still_picture: true,
            quantizer: usize::from(ALPHA_QUANTIZER),
            min_quantizer: ALPHA_QUANTIZER,
            speed_settings: SpeedSettings::from_preset(10),
            ..Default::default()
        });
    let fail = |e: EncoderStatus| Failure::Tool(format!("rav1e: {e}"));
    let mut context: Context<u8> = config
        .new_context()
        .map_err(|e| Failure::Tool(format!("rav1e: {e}")))?;
    let mut frame = context.new_frame();
    frame.planes[0].copy_from_raw_u8(&plane, width, 1);
    drop(plane);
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

fn with_ravif(
    picture: &Picture,
    quality: Quality,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Failure> {
    use rgb::FromSlice;
    let quality = match quality {
        Quality::High => 85.0,
        Quality::Medium => 70.0,
        Quality::Small => 55.0,
    };
    let mut raster = Raster::of(picture, Want::srgb(), cancel)?;
    raster.fill_hidden(cancel)?;
    let (width, height) = (raster.width as usize, raster.height as usize);
    let channels = raster.channels;
    let data = raster.bytes().to_vec();
    drop(raster);
    let exif = picture.exif.as_deref().map(tiff_item);
    abandonable(cancel, move || {
        let mut encoder = ravif::Encoder::new()
            .with_quality(quality)
            .with_alpha_quality(quality)
            .with_speed(10)
            .with_bit_depth(ravif::BitDepth::Eight)
            .with_num_threads(Some(1));
        if let Some(exif) = exif {
            encoder = encoder.with_exif(exif);
        }
        let done = if channels == 4 {
            encoder.encode_rgba(imgref::Img::new(data.as_rgba(), width, height))
        } else {
            encoder.encode_rgb(imgref::Img::new(data.as_rgb(), width, height))
        };
        done.map(|file| file.avif_file)
            .map_err(|e| Failure::Tool(format!("ravif: {e}")))
    })?
}

/// What `work` gives, from a thread of its own that a cancel leaves to end by itself.
pub(super) fn abandonable<T: Send + 'static>(
    cancel: &AtomicBool,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Failure> {
    running(cancel)?;
    let (done, ended) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("av1-encoder".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            priority::lower_thread();
            // Nobody waits for one that was cancelled.
            let _ = done.send(work());
        })
        .map_err(|e| Failure::Tool(e.to_string()))?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Failure::Cancelled);
        }
        match ended.recv_timeout(Duration::from_millis(20)) {
            Ok(value) => return Ok(value),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Failure::Tool("the AV1 encoder stopped".into()));
            }
        }
    }
}
