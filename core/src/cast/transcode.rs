//! Remux and Convert: a live MPEG-TS stream made by `ffmpeg.exe`.
//!
//! * [`EncoderCaps::probe`] tests every hardware encoder once with a tiny encode.
//! * [`FfmpegArgs::build`] turns a [`CastPlan`] into an `ffmpeg` command line (pure, unit tested).
//! * [`estimate_len`] gives the `Content-Length` of the stream, which is not known in advance.
//! * [`FfmpegSource`] is the [`LiveSource`] the HTTP server calls on every request: it starts `ffmpeg` at the
//!   requested time and kills it when the TV closes the connection.
//!
//! Why the stream looks the way it does (decided with a trial on an LG webOS TV): MPEG-TS over HTTP with an
//! estimated length and `206` answers; the TV asks for a byte, the server maps it linearly to a time and
//! restarts `ffmpeg` there with `-ss <t> -i ... -copyts`, so the TV shows the right time. Timestamps are kept
//! (`-copyts`), so burnt-in subtitles, read at the same original times, stay in sync after a seek.
//!
//! ## HDR to SDR
//! This FFmpeg build has no `zscale`, `libplacebo` or `tonemap_opencl`. `vpp_amf` (AMD video processor)
//! converts the transfer curve and colors from PQ/BT.2020 to BT.709 (checked on a PQ ramp: blacks and mid
//! tones come out as they should), but it clips the highlights instead of rolling them off. It is used on AMD
//! (`Reason::HdrToneMapClipped`). With any other encoder the frames are only re-tagged BT.709 and look flat
//! (`Reason::HdrToneMapFlat`).
//!
//! ## Linux
//! The same command lines run with the system `ffmpeg` (or the Flatpak's `/app/bin/ffmpeg`). Decoding and
//! the GPU pipeline follow the encoder instead of D3D11 (`Host`): VA-API keeps the frames on the GPU
//! (`scale_vaapi`, and `tonemap_vaapi` for HDR to SDR where the driver has it, Intel; elsewhere the safe
//! pipeline takes over with the flat conversion), and the software encoders (`libx264`, `libopenh264`,
//! H.264 only) decode on the CPU and take `yuv420p`. Auto quality stops at 720p with a software encoder.

use std::collections::HashSet;
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::controller::run_capture;
use super::http::LiveSource;
use super::media::{AudioCodec, CastMedia, Hdr, SubtitleStream, VideoCodec};
use super::plan::{AudioAction, CastError, CastPlan, EncoderCaps, HwEncoder, HwSupport, OutAudio, OutVideo, SubAction, VideoAction};

/// MIME type of a live video stream (MPEG-TS).
pub const MIME_VIDEO: &str = "video/mpeg";
/// MIME type of a live audio stream (AAC in ADTS).
pub const MIME_AUDIO: &str = "audio/vnd.dlna.adts";

/// Longest a probe encode may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// Output AAC bitrate (stereo).
const AAC_BPS: u64 = 192_000;
/// Output AC-3 bitrate (5.1).
const AC3_BPS: u64 = 448_000;
/// HEVC needs this share of the H.264 bitrate for the same quality.
const HEVC_FACTOR: f64 = 0.6;
/// Share of the estimate added to the stream length for the MPEG-TS packaging of a copied video.
const REMUX_MARGIN: f64 = 1.08;
/// Margin of the estimate of a converted stream. A hardware encoder in CBR overshoots its target by a few
/// percent (measured: 8 Mb/s AMF gave 8.4 Mb/s of video plus 3 % of TS packaging on a 30 s clip), and a
/// stream longer than its `Content-Length` loses its end on the TV.
const CONVERT_MARGIN: f64 = 1.15;
/// Duration assumed when the file does not tell (3 hours).
const UNKNOWN_DURATION: f64 = 3.0 * 3600.0;
/// Bytes per second assumed for a copied video of unknown size (25 Mb/s).
const UNKNOWN_COPY_BYTES_PER_SEC: f64 = 25_000_000.0 / 8.0;

// ---------------------------------------------------------------------------------------------
// Encoder probe
// ---------------------------------------------------------------------------------------------

/// One probe: a tiny encode with one encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProbeCase {
    pub encoder: HwEncoder,
    pub codec: OutVideo,
    /// HEVC Main10 from `p010le` input.
    pub ten_bit: bool,
}

/// Encoder names from the output of `ffmpeg -encoders`.
pub(crate) fn parse_encoder_list(text: &str) -> HashSet<String> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let flags = words.next()?;
            let name = words.next()?;
            // " V....D h264_amf   description": six flag characters, the first is the media type.
            (flags.len() == 6 && flags.starts_with(['V', 'A', 'S']) && name != "=").then(|| name.to_string())
        })
        .collect()
}

/// The probes to run: every encoder the build has, 8-bit; HEVC also in 10-bit (the software encoders make
/// H.264 only).
pub(crate) fn probe_cases(available: &HashSet<String>) -> Vec<ProbeCase> {
    probe_cases_on(Host::CURRENT, available)
}

/// [`probe_cases`] for `host`. Windows and macOS never use the software encoders, even when its ffmpeg has them:
/// without a GPU encoder a cast there reports [`CastError::NoEncoder`](super::CastError::NoEncoder) as before.
pub(crate) fn probe_cases_on(host: Host, available: &HashSet<String>) -> Vec<ProbeCase> {
    let mut cases = Vec::new();
    for encoder in HwEncoder::PREFERRED {
        if host != Host::Linux && encoder.is_software() {
            continue;
        }
        for codec in [OutVideo::H264, OutVideo::Hevc] {
            if !encoder.makes(codec) || !available.contains(encoder.ffmpeg_name(codec)) {
                continue;
            }
            cases.push(ProbeCase { encoder, codec, ten_bit: false });
            if codec == OutVideo::Hevc {
                cases.push(ProbeCase { encoder, codec, ten_bit: true });
            }
        }
    }
    cases
}

/// Command line of one probe. The source is a filter (the Windows build has no `lavfi` input) and the output
/// a discarded MPEG-TS on stdout (it has no `null` muxer either). `nv12` is what every hardware encoder
/// takes; 10-bit goes in as `p010le`, and AMF H.264 would refuse it. VA-API takes GPU frames, so the
/// picture is uploaded to the default VA-API device (the first render node); the software encoders take
/// `yuv420p`. A VA-API driver without an encoder for the codec makes the probe fail, as it should.
pub(crate) fn probe_args(case: ProbeCase) -> Vec<String> {
    let format = pixel_format(case.encoder, case.ten_bit);
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-v", "error"].map(String::from).to_vec();
    let upload = if case.encoder == HwEncoder::Vaapi {
        a.extend(VAAPI_DEVICE.map(String::from));
        ",hwupload"
    } else {
        ""
    };
    a.push("-filter_complex".into());
    a.push(format!("color=c=black:s=256x144:r=25:d=0.2,format={format}{upload}[v]"));
    a.extend(["-map", "[v]", "-c:v"].map(String::from));
    a.push(case.encoder.ffmpeg_name(case.codec).to_string());
    if case.ten_bit {
        a.extend(["-profile:v", "main10"].map(String::from));
    }
    a.extend(["-f", "mpegts", "pipe:1"].map(String::from));
    a
}

/// Combines the probe results into the capabilities.
pub(crate) fn caps_from_results(results: &[(ProbeCase, bool)]) -> EncoderCaps {
    let mut support = [HwSupport::NONE; HwEncoder::PREFERRED.len()];
    for (case, _) in results.iter().filter(|(_, ok)| *ok) {
        let s = &mut support[HwEncoder::PREFERRED.iter().position(|e| *e == case.encoder).unwrap_or(0)];
        match (case.codec, case.ten_bit) {
            (OutVideo::H264, _) => s.h264 = true,
            (OutVideo::Hevc, false) => s.hevc = true,
            (OutVideo::Hevc, true) => s.hevc_10bit = true,
        }
    }
    // 10-bit HEVC means nothing without 8-bit HEVC on the same encoder.
    HwEncoder::PREFERRED.into_iter().zip(support).fold(EncoderCaps::default(), |caps, (encoder, mut s)| {
        s.hevc_10bit &= s.hevc;
        caps.with(encoder, s)
    })
}

/// The VA-API device of a probe or a conversion: the default one (the first render node), named `va`, and
/// the device of `hwupload`.
const VAAPI_DEVICE: [&str; 4] = ["-init_hw_device", "vaapi=va", "-filter_hw_device", "va"];

/// The pixel format the encoder takes from the CPU filters (VA-API uploads it afterwards).
fn pixel_format(encoder: HwEncoder, ten_bit: bool) -> &'static str {
    match (encoder.is_software(), ten_bit) {
        (true, _) => "yuv420p",
        (false, true) => "p010le",
        (false, false) => "nv12",
    }
}

impl EncoderCaps {
    /// Finds out which hardware encoders work on this PC: each one the build has is tried once with a tiny
    /// encode (timeout 10 s), all at the same time. Takes a fraction of a second; the UI should cache the
    /// result. An `ffmpeg` that cannot run gives no encoders at all.
    pub fn probe(ffmpeg: &Path) -> EncoderCaps {
        let list = match run_capture(ffmpeg, &["-hide_banner", "-encoders"].map(OsString::from), PROBE_TIMEOUT) {
            Ok(out) => String::from_utf8_lossy(&out).into_owned(),
            Err(e) => {
                log::warn!("cast: cannot list the encoders: {e}");
                return EncoderCaps::default();
            }
        };
        let cases = probe_cases(&parse_encoder_list(&list));
        let results: Vec<(ProbeCase, bool)> = thread::scope(|scope| {
            let handles: Vec<_> = cases
                .iter()
                .map(|case| {
                    scope.spawn(move || {
                        let args: Vec<OsString> = probe_args(*case).into_iter().map(OsString::from).collect();
                        let result = run_capture(ffmpeg, &args, PROBE_TIMEOUT);
                        if let Err(e) = &result {
                            log::debug!("cast: probe {:?} failed: {e}", case);
                        }
                        (*case, result.is_ok())
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let caps = caps_from_results(&results);
        log::info!("cast: encoders {caps:?}");
        caps
    }
}

// ---------------------------------------------------------------------------------------------
// Bitrates and length estimate
// ---------------------------------------------------------------------------------------------

/// Video bitrate (bits per second) of a converted stream: H.264 4.5 Mb/s at 720p, 8 at 1080p, 20 at 2160p
/// (3 up to 576p); HEVC needs 60 % of that.
pub fn video_bitrate(codec: OutVideo, height: u32) -> u64 {
    let h264 = match height {
        0..=576 => 3_000_000,
        577..=720 => 4_500_000,
        721..=1080 => 8_000_000,
        _ => 20_000_000,
    };
    match codec {
        OutVideo::H264 => h264,
        OutVideo::Hevc => (h264 as f64 * HEVC_FACTOR) as u64,
    }
}

/// Bitrate of a copied audio track when only its codec is known: the usual maximum, so the estimate errs high.
fn copied_audio_bps(codec: &AudioCodec) -> u64 {
    match codec {
        AudioCodec::Aac | AudioCodec::Mp3 | AudioCodec::Opus | AudioCodec::Vorbis => 320_000,
        AudioCodec::Ac3 => 640_000,
        AudioCodec::Eac3 => 1_024_000,
        AudioCodec::Dts | AudioCodec::DtsHd => 1_536_000,
        _ => 1_536_000,
    }
}

fn chosen_audio<'a>(plan: &CastPlan, media: &'a CastMedia) -> Option<&'a super::media::AudioStream> {
    let id = match &plan.audio {
        AudioAction::Copy { track_id } | AudioAction::Encode { track_id, .. } => *track_id,
        AudioAction::None => return None,
    };
    media.audio.iter().find(|a| a.id == id)
}

/// Bits per second of the audio in the output.
fn out_audio_bps(plan: &CastPlan, media: &CastMedia) -> u64 {
    match &plan.audio {
        AudioAction::None => 0,
        AudioAction::Encode { codec: OutAudio::Aac, .. } => AAC_BPS,
        AudioAction::Encode { codec: OutAudio::Ac3, .. } => AC3_BPS,
        AudioAction::Copy { .. } => chosen_audio(plan, media).map_or(1_536_000, |a| copied_audio_bps(&a.codec)),
    }
}

/// True when the output is audio only (a plain AAC stream in ADTS, not MPEG-TS).
pub fn is_audio_only(media: &CastMedia) -> bool {
    media.video.is_none()
}

/// MIME type of the live stream of `media`.
pub fn live_mime(media: &CastMedia) -> &'static str {
    if is_audio_only(media) { MIME_AUDIO } else { MIME_VIDEO }
}

/// Length announced for the stream (`Content-Length`). It must be larger than the real stream: a TV that is
/// promised fewer bytes than arrive drops the end, while one that is promised more just sees the connection
/// close early (and byte positions are mapped to times with this same number, so they stay consistent).
///
/// * Copied video: the whole file size (the video is most of it; the other audio tracks and subtitles it
///   contains only add margin), plus the audio we re-encode, plus 8 % for the TS packaging.
/// * Converted video: (video bitrate + audio bitrate) x duration, plus 15 % (see [`CONVERT_MARGIN`]).
/// * Audio only: audio bitrate x duration, plus 8 % for the ADTS headers.
pub fn estimate_len(plan: &CastPlan, media: &CastMedia, file_size: u64) -> u64 {
    let duration = media.duration.filter(|d| *d > 0.0).unwrap_or(UNKNOWN_DURATION);
    let audio_bytes = audio_only_bytes(plan, media, duration);
    let bytes = match &plan.video {
        _ if is_audio_only(media) => audio_bytes * REMUX_MARGIN,
        VideoAction::Copy => {
            let video = if file_size > 0 { file_size as f64 } else { duration * UNKNOWN_COPY_BYTES_PER_SEC };
            // A copied audio track is inside the file size already.
            let extra = if matches!(plan.audio, AudioAction::Encode { .. }) { audio_bytes } else { 0.0 };
            (video + extra) * REMUX_MARGIN
        }
        VideoAction::Encode { codec, height, .. } => {
            (duration * video_bitrate(*codec, *height) as f64 / 8.0 + audio_bytes) * CONVERT_MARGIN
        }
    };
    bytes.ceil().max(1.0) as u64
}

fn audio_only_bytes(plan: &CastPlan, media: &CastMedia, duration: f64) -> f64 {
    duration * out_audio_bps(plan, media) as f64 / 8.0
}

// ---------------------------------------------------------------------------------------------
// Command line
// ---------------------------------------------------------------------------------------------

/// How the frames reach the encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pipeline {
    /// Decoding, scaling and the HDR conversion all stay on the GPU (AMF on Windows, VA-API on Linux; very
    /// little CPU).
    Gpu,
    /// GPU decoding when possible, frames downloaded, filters on the CPU; works with every encoder, and for
    /// every source `ffmpeg` can decode.
    Safe,
}

/// The system `ffmpeg` runs on: it decides how frames are decoded on the GPU (D3D11VA on Windows;
/// VideoToolbox on a Mac; on Linux VA-API with the VA-API encoder, the first working method with NVENC,
/// the CPU otherwise).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Host {
    Windows,
    Mac,
    Linux,
}

impl Host {
    pub(crate) const CURRENT: Host = if cfg!(windows) {
        Host::Windows
    } else if cfg!(target_os = "macos") {
        Host::Mac
    } else {
        Host::Linux
    };
}

/// The decoder acceleration `ffmpeg` is asked for on Windows: Direct3D 11.
pub(crate) const HWACCEL: &str = "d3d11va";

/// Builds `ffmpeg` command lines.
pub struct FfmpegArgs;

impl FfmpegArgs {
    /// The command line for `plan`, reading `input` from `start` seconds, writing MPEG-TS (or ADTS for an
    /// audio-only file) to stdout. Uses the lightest pipeline that fits ([`FfmpegArgs::preferred_pipeline`]).
    pub fn build(plan: &CastPlan, media: &CastMedia, input: &Path, start: f64, caps: &EncoderCaps) -> Result<Vec<String>, CastError> {
        Self::build_with(plan, media, input, start, caps, Self::preferred_pipeline(plan, media, caps))
    }

    /// The pipeline to try first: the GPU one when the encoder is AMF on Windows or VA-API on Linux, the
    /// source is H.264/HEVC (decodable on the GPU) and nothing is burnt into the picture; otherwise the safe
    /// one.
    pub fn preferred_pipeline(plan: &CastPlan, media: &CastMedia, caps: &EncoderCaps) -> Pipeline {
        Self::preferred_pipeline_on(Host::CURRENT, plan, media, caps)
    }

    pub(crate) fn preferred_pipeline_on(host: Host, plan: &CastPlan, media: &CastMedia, caps: &EncoderCaps) -> Pipeline {
        let VideoAction::Encode { codec, bit_depth, .. } = &plan.video else { return Pipeline::Safe };
        let gpu_encoder = matches!(
            (host, caps.best(*codec, *bit_depth > 8)),
            (Host::Windows, Some(HwEncoder::Amf)) | (Host::Linux, Some(HwEncoder::Vaapi))
        );
        let burn = matches!(plan.subtitles, SubAction::BurnIn { .. });
        let decodable = media.video.as_ref().is_some_and(|v| matches!(v.codec, VideoCodec::H264 | VideoCodec::Hevc));
        if gpu_encoder && !burn && decodable { Pipeline::Gpu } else { Pipeline::Safe }
    }

    /// Like [`FfmpegArgs::build`] with the pipeline given. `Pipeline::Gpu` falls back to `Safe` where it does
    /// not apply.
    pub fn build_with(
        plan: &CastPlan,
        media: &CastMedia,
        input: &Path,
        start: f64,
        caps: &EncoderCaps,
        pipeline: Pipeline,
    ) -> Result<Vec<String>, CastError> {
        Self::build_on(Host::CURRENT, plan, media, input, start, caps, pipeline)
    }

    pub(crate) fn build_on(
        host: Host,
        plan: &CastPlan,
        media: &CastMedia,
        input: &Path,
        start: f64,
        caps: &EncoderCaps,
        pipeline: Pipeline,
    ) -> Result<Vec<String>, CastError> {
        let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-v", "error"].map(String::from).to_vec();
        let audio_only = is_audio_only(media);
        let gpu = pipeline == Pipeline::Gpu && Self::preferred_pipeline_on(host, plan, media, caps) == Pipeline::Gpu;
        if let (VideoAction::Encode { codec, bit_depth, .. }, false) = (&plan.video, audio_only) {
            a.extend(decode_args(host, caps.best(*codec, *bit_depth > 8), gpu));
        }
        if start > 0.0 {
            a.extend(["-ss".to_string(), format!("{start:.3}")]);
        }
        a.extend(["-i".to_string(), input.to_string_lossy().into_owned()]);

        // Video.
        if audio_only {
            a.push("-vn".into());
        } else if let (VideoAction::Encode { codec, width, height, bit_depth, hdr_out, tonemap }, Some(v)) = (&plan.video, &media.video) {
            let encoder = caps.best(*codec, *bit_depth > 8).ok_or(CastError::NoEncoder)?;
            let ten_bit = *bit_depth > 8;
            let target = Target { width: *width, height: *height, ten_bit, tonemap: *tonemap };
            let video_map = v.ff_index.map_or("0:v:0".to_string(), |i| format!("0:{i}"));
            match video_filters(plan, media, input, &video_map, &target, encoder, gpu) {
                Filters::Simple(vf) => {
                    a.extend(["-map".to_string(), video_map]);
                    a.extend(["-vf".to_string(), vf]);
                }
                Filters::Complex(fc) => {
                    a.extend(["-filter_complex".to_string(), fc, "-map".to_string(), "[vout]".to_string()]);
                }
            }
            a.extend(encoder_args(encoder, *codec, ten_bit, video_bitrate(*codec, *height), gop_for(v.fps)));
            // On the GPU pipeline the frames carry their tags (vpp_amf sets them); asking the encoder for
            // other ones makes ffmpeg insert a CPU scaler that cannot take GPU frames.
            if !gpu {
                a.extend(color_args(*hdr_out, *tonemap));
            }
        } else if let Some(v) = &media.video {
            a.extend(["-map".to_string(), v.ff_index.map_or("0:v:0".to_string(), |i| format!("0:{i}"))]);
            a.extend(["-c:v", "copy"].map(String::from));
        }

        // Audio.
        match (&plan.audio, chosen_audio(plan, media)) {
            (AudioAction::None, _) | (_, None) => a.push("-an".into()),
            (action, Some(track)) => {
                a.extend(["-map".to_string(), track.ff_index.map_or("0:a:0".to_string(), |i| format!("0:{i}"))]);
                a.extend(audio_args(action, &track.codec, audio_only));
            }
        }
        a.extend(["-sn", "-dn"].map(String::from));

        // Container.
        if audio_only {
            a.extend(["-f", "adts", "pipe:1"].map(String::from));
        } else {
            a.extend(["-copyts", "-muxdelay", "0", "-muxpreload", "0", "-f", "mpegts", "pipe:1"].map(String::from));
        }
        Ok(a)
    }
}

/// Output picture of a conversion.
struct Target {
    width: u32,
    height: u32,
    ten_bit: bool,
    tonemap: bool,
}

enum Filters {
    /// `-vf`
    Simple(String),
    /// `-filter_complex` ending in `[vout]`
    Complex(String),
}

/// Frames per GOP: 2 seconds.
fn gop_for(fps: Option<f64>) -> u32 {
    (fps.filter(|f| *f > 1.0).unwrap_or(30.0) * 2.0).round().clamp(24.0, 240.0) as u32
}

fn kbps(bps: u64) -> String {
    format!("{}k", bps / 1000)
}

/// Decoding on the GPU before the encoder; the decoder quietly falls back to the CPU for what it cannot do.
/// With `gpu` the frames stay on the GPU.
fn decode_args(host: Host, encoder: Option<HwEncoder>, gpu: bool) -> Vec<String> {
    let mut a: Vec<&str> = Vec::new();
    match (host, encoder) {
        (Host::Windows, _) => {
            a.extend(["-hwaccel", HWACCEL]);
            if gpu {
                a.extend(["-hwaccel_output_format", "d3d11"]);
            }
        }
        (Host::Mac, _) => a.extend(["-hwaccel", "videotoolbox"]),
        (Host::Linux, Some(HwEncoder::Vaapi)) => {
            a.extend(VAAPI_DEVICE);
            a.extend(["-hwaccel", "vaapi", "-hwaccel_device", "va"]);
            if gpu {
                a.extend(["-hwaccel_output_format", "vaapi"]);
            }
        }
        // NVENC on Linux: CUDA, VA-API or VDPAU, whichever works.
        (Host::Linux, Some(HwEncoder::Nvenc)) => a.extend(["-hwaccel", "auto"]),
        // The software encoders decode on the CPU as well: the GPU may have no driver at all.
        (Host::Linux, _) => {}
    }
    a.into_iter().map(String::from).collect()
}

/// The filter chain from the source picture to what the encoder takes.
fn video_filters(plan: &CastPlan, media: &CastMedia, input: &Path, video_map: &str, t: &Target, encoder: HwEncoder, gpu: bool) -> Filters {
    let pix = if t.ten_bit { "p010le" } else { "nv12" };
    if gpu && encoder == HwEncoder::Vaapi {
        // VA-API scales on the GPU; `tonemap_vaapi` (Intel's video processor; other drivers refuse it, and
        // the safe pipeline takes over) converts HDR to SDR first.
        let scale = format!("scale_vaapi=w={}:h={}:format={pix}", t.width, t.height);
        return Filters::Simple(if t.tonemap { format!("tonemap_vaapi=format=nv12:t=bt709:m=bt709:p=bt709,{scale}") } else { scale });
    }
    if gpu {
        // `vpp_amf` scales and converts on the GPU. Tone mapping to SDR is the conversion of the transfer
        // curve and the primaries to BT.709 (highlights are clipped).
        let mut f = format!("vpp_amf=w={}:h={}:format={pix}:scale_type=bicubic", t.width, t.height);
        if t.tonemap {
            f.push_str(":color_profile=bt709:out_trc=bt709:out_primaries=bt709");
        }
        return Filters::Simple(f);
    }
    // CPU filters: scale (no upscaling was asked for: the plan's size never exceeds the source), then
    // burn-in, then the pixel format the encoder takes.
    let mut scale = format!("scale={}:{}", t.width, t.height);
    if t.tonemap {
        // Without a tone mapping filter only the YCbCr matrix can be converted.
        scale.push_str(":out_color_matrix=bt709");
    }
    // The pixel format the encoder takes; VA-API then gets the frames uploaded.
    let upload = if encoder == HwEncoder::Vaapi { ",hwupload" } else { "" };
    let pix = format!("{}{upload}", pixel_format(encoder, t.ten_bit));
    match &plan.subtitles {
        SubAction::BurnIn { track_id } => match media.subtitles.iter().find(|s| s.id == *track_id) {
            Some(sub) if sub.is_text() => {
                let chain = match subtitles_filter(media, sub, input) {
                    Some(sf) => format!("{scale},{sf},format={pix}"),
                    None => format!("{scale},format={pix}"),
                };
                Filters::Simple(chain)
            }
            Some(sub) => match sub.ff_index {
                // Picture subtitles (PGS, DVD): the subtitle canvas is stretched to the scaled video and
                // overlaid on it.
                Some(index) if !sub.external => Filters::Complex(format!(
                    "[{video_map}]{scale}[v0];[0:{index}][v0]scale2ref[s0][v1];[v1][s0]overlay=eof_action=pass,format={pix}[vout]"
                )),
                _ => {
                    log::warn!("cast: picture subtitles of an external file cannot be burnt in");
                    Filters::Simple(format!("{scale},format={pix}"))
                }
            },
            None => Filters::Simple(format!("{scale},format={pix}")),
        },
        _ => Filters::Simple(format!("{scale},format={pix}")),
    }
}

/// `subtitles=<file>[:si=<n>]` for a text subtitle: an external file by its path, a track of the media by its
/// number among the media's subtitle streams.
fn subtitles_filter(media: &CastMedia, sub: &SubtitleStream, input: &Path) -> Option<String> {
    if sub.external {
        let path = sub.external_path.as_ref()?;
        Some(format!("subtitles={}", escape_filter_path(path)))
    } else {
        let si = media.subtitles.iter().filter(|s| !s.external).position(|s| s.id == sub.id)?;
        Some(format!("subtitles={}:si={si}", escape_filter_path(input)))
    }
}

/// A file name as the value of a filter option inside `-vf`/`-filter_complex`. Two levels of escaping: the
/// option parser (`\`, `'`, `:`) and the filtergraph parser (`\`, `'`, `,`, `;`, `[`, `]`), so `C:\a b\x.ass`
/// becomes `C\\:/a b/x.ass`. Backslashes in paths are turned into slashes first (Windows takes both).
pub(crate) fn escape_filter_path(path: &Path) -> String {
    fn escape(s: &str, special: &[char]) -> String {
        let mut out = String::with_capacity(s.len() + 8);
        for c in s.chars() {
            if special.contains(&c) {
                out.push('\\');
            }
            out.push(c);
        }
        out
    }
    let slashed = path.to_string_lossy().replace('\\', "/");
    escape(&escape(&slashed, &['\\', '\'', ':']), &['\\', '\'', ',', ';', '[', ']'])
}

/// Encoder options: constant-ish bitrate with a cap, a 2 s GOP and the low-latency settings.
fn encoder_args(encoder: HwEncoder, codec: OutVideo, ten_bit: bool, bps: u64, gop: u32) -> Vec<String> {
    let name = encoder.ffmpeg_name(codec).to_string();
    let rate = kbps(bps);
    let buffer = kbps(bps * 2);
    let mut a: Vec<String> = vec!["-c:v".into(), name];
    let mut push = |items: &[&str]| a.extend(items.iter().map(|s| s.to_string()));
    match encoder {
        HwEncoder::Amf => {
            push(&["-usage", "lowlatency", "-quality", "speed", "-rc", "cbr", "-b:v", &rate, "-maxrate", &rate, "-bufsize", &buffer]);
            push(&["-g", &gop.to_string(), "-bf", "0"]);
        }
        HwEncoder::Nvenc => {
            push(&["-preset", "p2", "-tune", "ll", "-rc", "cbr", "-b:v", &rate, "-maxrate", &rate, "-bufsize", &buffer]);
            push(&["-g", &gop.to_string(), "-bf", "0"]);
        }
        HwEncoder::MediaFoundation => {
            push(&["-rate_control", "cbr", "-b:v", &rate, "-g", &gop.to_string(), "-hw_encoding", "1"]);
        }
        HwEncoder::Vaapi => {
            push(&["-rc_mode", "CBR", "-b:v", &rate, "-maxrate", &rate, "-bufsize", &buffer]);
            push(&["-g", &gop.to_string(), "-bf", "0"]);
        }
        HwEncoder::Libx264 => {
            // The fastest presets lose little at these bitrates; zerolatency drops the look-ahead and the
            // B-frames, so the first picture after a seek comes out at once.
            push(&["-preset", "veryfast", "-tune", "zerolatency", "-b:v", &rate, "-maxrate", &rate, "-bufsize", &buffer]);
            push(&["-g", &gop.to_string(), "-bf", "0"]);
        }
        HwEncoder::OpenH264 => {
            push(&["-rc_mode", "bitrate", "-b:v", &rate, "-maxrate", &rate, "-g", &gop.to_string()]);
        }
        HwEncoder::VideoToolbox => {
            // Real time, no software fallback (the probe would otherwise pass on a Mac without the engine).
            push(&["-b:v", &rate, "-maxrate", &rate, "-bufsize", &buffer, "-g", &gop.to_string(), "-bf", "0"]);
            push(&["-realtime", "1", "-allow_sw", "0"]);
        }
    }
    if codec == OutVideo::Hevc && ten_bit {
        a.extend(["-profile:v", "main10"].map(String::from));
    }
    a
}

/// Colour tags of the output: HDR is kept as it was, a tone-mapped picture is BT.709; anything else keeps
/// what the source says.
fn color_args(hdr_out: Hdr, tonemap: bool) -> Vec<String> {
    let (primaries, trc, matrix) = match hdr_out {
        Hdr::Hdr10 | Hdr::DolbyVision => ("bt2020", "smpte2084", "bt2020nc"),
        Hdr::Hlg => ("bt2020", "arib-std-b67", "bt2020nc"),
        Hdr::Sdr if tonemap => ("bt709", "bt709", "bt709"),
        Hdr::Sdr => return Vec::new(),
    };
    ["-color_primaries", primaries, "-color_trc", trc, "-colorspace", matrix, "-color_range", "tv"].map(String::from).to_vec()
}

fn audio_args(action: &AudioAction, source: &AudioCodec, audio_only: bool) -> Vec<String> {
    let aac = || ["-c:a", "aac", "-b:a", "192k", "-ac", "2"].map(String::from).to_vec();
    match action {
        // ADTS carries AAC only.
        AudioAction::Copy { .. } if audio_only && *source != AudioCodec::Aac => aac(),
        AudioAction::Copy { .. } => ["-c:a", "copy"].map(String::from).to_vec(),
        AudioAction::Encode { codec: OutAudio::Aac, .. } => aac(),
        AudioAction::Encode { codec: OutAudio::Ac3, channels, .. } if !audio_only => {
            ["-c:a".to_string(), "ac3".into(), "-b:a".into(), "448k".into(), "-ac".into(), channels.to_string()].to_vec()
        }
        AudioAction::Encode { .. } => aac(),
        AudioAction::None => Vec::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// Live source
// ---------------------------------------------------------------------------------------------

/// What an open of the source did, for the observer.
#[derive(Debug, Clone)]
pub struct OpenInfo {
    /// Where the stream starts, in seconds.
    pub start: f64,
    pub pipeline: Pipeline,
    /// The `ffmpeg` command line.
    pub command_line: String,
}

type Observer = Arc<dyn Fn(&OpenInfo) + Send + Sync>;

/// The live stream of a plan: every `open(start)` starts `ffmpeg` at `start` seconds; dropping the reader
/// (the TV closed the connection, or seeked) kills it.
pub struct FfmpegSource {
    ffmpeg: PathBuf,
    input: PathBuf,
    plan: CastPlan,
    media: CastMedia,
    caps: EncoderCaps,
    observer: Option<Observer>,
    last_pid: AtomicU32,
}

impl FfmpegSource {
    pub fn new(ffmpeg: impl Into<PathBuf>, input: impl Into<PathBuf>, plan: CastPlan, media: CastMedia, caps: EncoderCaps) -> FfmpegSource {
        FfmpegSource { ffmpeg: ffmpeg.into(), input: input.into(), plan, media, caps, observer: None, last_pid: AtomicU32::new(0) }
    }

    /// Calls `f` every time `ffmpeg` is started (to print the command line).
    pub fn on_open(mut self, f: impl Fn(&OpenInfo) + Send + Sync + 'static) -> FfmpegSource {
        self.observer = Some(Arc::new(f));
        self
    }

    /// Process id of the last `ffmpeg` started (0 before the first).
    pub fn last_pid(&self) -> u32 {
        self.last_pid.load(Ordering::SeqCst)
    }

    fn start_process(&self, start: f64, pipeline: Pipeline) -> io::Result<FfmpegReader> {
        let args = FfmpegArgs::build_with(&self.plan, &self.media, &self.input, start, &self.caps, pipeline)
            .map_err(|e| io::Error::other(e.to_string()))?;
        let command_line = format!("{} {}", self.ffmpeg.display(), args.iter().map(|a| quote_for_display(a)).collect::<Vec<_>>().join(" "));
        log::info!("cast: ffmpeg from {start:.2}s: {command_line}");
        if let Some(observer) = &self.observer {
            let actual = if pipeline == Pipeline::Gpu && FfmpegArgs::preferred_pipeline(&self.plan, &self.media, &self.caps) == Pipeline::Gpu {
                Pipeline::Gpu
            } else {
                Pipeline::Safe
            };
            observer(&OpenInfo { start, pipeline: actual, command_line });
        }
        let reader = FfmpegReader::spawn(&self.ffmpeg, &args)?;
        self.last_pid.store(reader.child.id(), Ordering::SeqCst);
        Ok(reader)
    }
}

impl LiveSource for FfmpegSource {
    fn open(&self, start: f64) -> io::Result<Box<dyn Read + Send>> {
        let preferred = FfmpegArgs::preferred_pipeline(&self.plan, &self.media, &self.caps);
        let mut reader = self.start_process(start, preferred)?;
        // Wait for the first bytes: when the GPU pipeline cannot work for this file `ffmpeg` dies at once,
        // and the safe pipeline takes over.
        match reader.prime() {
            Ok(()) => Ok(Box::new(reader)),
            Err(first) if preferred == Pipeline::Gpu => {
                log::warn!("cast: the GPU pipeline failed ({first}); using the safe one");
                drop(reader);
                let mut reader = self.start_process(start, Pipeline::Safe)?;
                reader.prime()?;
                Ok(Box::new(reader))
            }
            Err(e) => Err(e),
        }
    }
}

/// The first line of a failure, for messages.
fn first_line(text: &str) -> &str {
    text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim()
}

fn quote_for_display(arg: &str) -> String {
    if arg.is_empty() || arg.contains([' ', '[', ']', ';']) { format!("\"{arg}\"") } else { arg.to_string() }
}

/// stdout of a running `ffmpeg`. Dropping it kills the process.
struct FfmpegReader {
    child: Child,
    stdout: ChildStdout,
    /// The first chunk, read while starting (served before anything else).
    primed: Vec<u8>,
    primed_pos: usize,
    stderr: Arc<Mutex<String>>,
    stderr_thread: Option<JoinHandle<()>>,
}

impl FfmpegReader {
    fn spawn(ffmpeg: &Path, args: &[String]) -> io::Result<FfmpegReader> {
        let mut cmd = Command::new(ffmpeg);
        cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn().map_err(|e| io::Error::new(e.kind(), format!("cannot run {}: {e}", ffmpeg.display())))?;
        let stdout = child.stdout.take().ok_or_else(|| io::Error::other("no stdout"))?;
        let mut err = child.stderr.take().ok_or_else(|| io::Error::other("no stderr"))?;
        let stderr = Arc::new(Mutex::new(String::new()));
        let sink = stderr.clone();
        let stderr_thread = thread::Builder::new().name("cast-ffmpeg-stderr".into()).spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = err.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut text = sink.lock().unwrap_or_else(|e| e.into_inner());
                if text.len() < 16 * 1024 {
                    text.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
            }
        })?;
        Ok(FfmpegReader { child, stdout, primed: Vec::new(), primed_pos: 0, stderr, stderr_thread: Some(stderr_thread) })
    }

    /// Reads the first chunk. An error (with the `ffmpeg` message) when the process ends without output.
    fn prime(&mut self) -> io::Result<()> {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match self.stdout.read(&mut buf) {
                Ok(0) => {
                    let status = self.child.wait().map(|s| s.to_string()).unwrap_or_default();
                    if let Some(t) = self.stderr_thread.take() {
                        let _ = t.join();
                    }
                    let message = self.stderr.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    return Err(io::Error::other(format!("ffmpeg produced nothing ({status}): {}", first_line(&message))));
                }
                Ok(n) => {
                    buf.truncate(n);
                    self.primed = buf;
                    return Ok(());
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

impl Read for FfmpegReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.primed_pos < self.primed.len() {
            let n = out.len().min(self.primed.len() - self.primed_pos);
            out[..n].copy_from_slice(&self.primed[self.primed_pos..self.primed_pos + n]);
            self.primed_pos += n;
            return Ok(n);
        }
        self.stdout.read(out)
    }
}

impl Drop for FfmpegReader {
    fn drop(&mut self) {
        match self.child.try_wait() {
            // It ended by itself with an error: say why.
            Ok(Some(status)) if !status.success() => {
                if let Some(t) = self.stderr_thread.take() {
                    let _ = t.join();
                }
                let message = self.stderr.lock().unwrap_or_else(|e| e.into_inner()).clone();
                log::warn!("cast: ffmpeg failed ({status}): {}", first_line(&message));
            }
            Ok(Some(_)) => {}
            _ => {
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
        if let Some(t) = self.stderr_thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests;
