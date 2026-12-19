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

/// The probes to run: every hardware encoder the build has, 8-bit; HEVC also in 10-bit.
pub(crate) fn probe_cases(available: &HashSet<String>) -> Vec<ProbeCase> {
    let mut cases = Vec::new();
    for encoder in HwEncoder::PREFERRED {
        for codec in [OutVideo::H264, OutVideo::Hevc] {
            if !available.contains(encoder.ffmpeg_name(codec)) {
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

/// Command line of one probe. The source is a filter (this build has no `lavfi` input) and the output a
/// discarded MPEG-TS on stdout (it has no `null` muxer either). `nv12` is what every encoder takes;
/// 10-bit goes in as `p010le`, and AMF H.264 would refuse it.
pub(crate) fn probe_args(case: ProbeCase) -> Vec<String> {
    let format = if case.ten_bit { "p010le" } else { "nv12" };
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-v", "error", "-filter_complex"].map(String::from).to_vec();
    a.push(format!("color=c=black:s=256x144:r=25:d=0.2,format={format}[v]"));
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
    for s in &mut support {
        s.hevc_10bit &= s.hevc;
    }
    EncoderCaps::with_videotoolbox(support[0], support[1], support[2], support[3])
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
    /// Decoding, scaling and the HDR conversion all stay on the GPU (AMD only; very little CPU).
    Gpu,
    /// GPU decoding when possible, frames downloaded, filters on the CPU; works with every encoder, and for
    /// every source `ffmpeg` can decode.
    Safe,
}

/// The decoder acceleration `ffmpeg` is asked for: Direct3D 11 on Windows, VideoToolbox on a Mac.
#[cfg(target_os = "macos")]
pub(crate) const HWACCEL: &str = "videotoolbox";
#[cfg(not(target_os = "macos"))]
pub(crate) const HWACCEL: &str = "d3d11va";

/// Builds `ffmpeg` command lines.
pub struct FfmpegArgs;

impl FfmpegArgs {
    /// The command line for `plan`, reading `input` from `start` seconds, writing MPEG-TS (or ADTS for an
    /// audio-only file) to stdout. Uses the lightest pipeline that fits ([`FfmpegArgs::preferred_pipeline`]).
    pub fn build(plan: &CastPlan, media: &CastMedia, input: &Path, start: f64, caps: &EncoderCaps) -> Result<Vec<String>, CastError> {
        Self::build_with(plan, media, input, start, caps, Self::preferred_pipeline(plan, media, caps))
    }

    /// The pipeline to try first: the GPU one when the encoder is AMF, the source is H.264/HEVC (decodable by
    /// D3D11VA) and nothing is burnt into the picture; otherwise the safe one.
    pub fn preferred_pipeline(plan: &CastPlan, media: &CastMedia, caps: &EncoderCaps) -> Pipeline {
        let VideoAction::Encode { codec, bit_depth, .. } = &plan.video else { return Pipeline::Safe };
        let amf = caps.best(*codec, *bit_depth > 8) == Some(HwEncoder::Amf);
        let burn = matches!(plan.subtitles, SubAction::BurnIn { .. });
        let decodable = media.video.as_ref().is_some_and(|v| matches!(v.codec, VideoCodec::H264 | VideoCodec::Hevc));
        if amf && !burn && decodable { Pipeline::Gpu } else { Pipeline::Safe }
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
        let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-v", "error"].map(String::from).to_vec();
        let audio_only = is_audio_only(media);
        let gpu = pipeline == Pipeline::Gpu && Self::preferred_pipeline(plan, media, caps) == Pipeline::Gpu;
        let converting = matches!(plan.video, VideoAction::Encode { .. }) && !audio_only;
        if converting {
            // Decoding on the GPU; the decoder quietly falls back to the CPU for what it cannot do.
            a.extend(["-hwaccel", HWACCEL].map(String::from));
            if gpu {
                a.extend(["-hwaccel_output_format", "d3d11"].map(String::from));
            }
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

/// The filter chain from the source picture to what the encoder takes.
fn video_filters(plan: &CastPlan, media: &CastMedia, input: &Path, video_map: &str, t: &Target, encoder: HwEncoder, gpu: bool) -> Filters {
    let pix = if t.ten_bit { "p010le" } else { "nv12" };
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
    let _ = encoder;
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
mod tests {
    use super::super::device::tests::lg;
    use super::super::media::{AudioStream, Container, SubCodec, SubtitleStream, VideoStream};
    use super::super::plan::{CastMode, CastPrefs, Quality, Reason, decide};
    use super::*;

    fn video(codec: VideoCodec, w: u32, h: u32, depth: u8, hdr: Hdr) -> VideoStream {
        VideoStream { ff_index: Some(0), codec, profile: None, bit_depth: depth, width: w, height: h, fps: Some(24.0), hdr }
    }
    fn audio(id: i64, ff: i64, codec: AudioCodec, channels: u8, default: bool) -> AudioStream {
        AudioStream { id, ff_index: Some(ff), codec, channels, default }
    }
    fn sub(id: i64, ff: Option<i64>, codec: SubCodec, path: Option<&str>) -> SubtitleStream {
        SubtitleStream { id, ff_index: ff, codec, external: path.is_some(), external_path: path.map(PathBuf::from), default: false }
    }
    fn media(v: VideoStream, a: Vec<AudioStream>, s: Vec<SubtitleStream>) -> CastMedia {
        CastMedia { container: Container::Matroska, duration: Some(100.0), video: Some(v), audio: a, subtitles: s }
    }
    fn plan_of(video: VideoAction, audio: AudioAction, subtitles: SubAction) -> CastPlan {
        CastPlan { mode: if video == VideoAction::Copy { CastMode::Remux } else { CastMode::Convert }, video, audio, subtitles, container: Container::MpegTs, reasons: vec![] }
    }
    fn encode(codec: OutVideo, w: u32, h: u32, depth: u8, hdr_out: Hdr, tonemap: bool) -> VideoAction {
        VideoAction::Encode { codec, width: w, height: h, bit_depth: depth, hdr_out, tonemap }
    }
    const AMF: EncoderCaps = EncoderCaps::new(HwSupport::FULL, HwSupport::NONE, HwSupport::NONE);
    const NVENC: EncoderCaps = EncoderCaps::new(HwSupport::NONE, HwSupport::FULL, HwSupport::NONE);
    const MF: EncoderCaps = EncoderCaps::new(HwSupport::NONE, HwSupport::NONE, HwSupport::H264_ONLY);

    fn build(plan: &CastPlan, m: &CastMedia, start: f64, caps: &EncoderCaps) -> Vec<String> {
        FfmpegArgs::build(plan, m, Path::new("C:\\films\\a b.mkv"), start, caps).unwrap()
    }
    fn pos(a: &[String], s: &str) -> usize {
        a.iter().position(|x| x == s).unwrap_or_else(|| panic!("{s} missing in {a:?}"))
    }
    fn after<'a>(a: &'a [String], s: &str) -> &'a str {
        &a[pos(a, s) + 1]
    }
    fn has_seq(a: &[String], seq: &[&str]) -> bool {
        a.windows(seq.len()).any(|w| w.iter().zip(seq).all(|(x, y)| x == y))
    }

    fn h264_media() -> CastMedia {
        media(video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr), vec![audio(1, 1, AudioCodec::Dts, 6, true), audio(2, 2, AudioCodec::Aac, 2, false)], vec![])
    }
    fn hevc_hdr_media() -> CastMedia {
        media(video(VideoCodec::Hevc, 3840, 2160, 10, Hdr::Hdr10), vec![audio(1, 1, AudioCodec::Eac3, 6, true)], vec![])
    }

    // ---- remux ----------------------------------------------------------------------------

    #[test]
    fn remux_copy_video_and_aac_audio() {
        let plan = plan_of(VideoAction::Copy, AudioAction::Encode { track_id: 1, codec: OutAudio::Aac, channels: 2 }, SubAction::None);
        let a = build(&plan, &h264_media(), 0.0, &AMF);
        assert_eq!(&a[..4], ["-hide_banner", "-nostdin", "-v", "error"]);
        assert!(!a.contains(&"-ss".to_string()), "no -ss at the start");
        assert!(!a.contains(&"-hwaccel".to_string()), "a remux decodes nothing");
        assert_eq!(after(&a, "-i"), "C:\\films\\a b.mkv");
        assert!(has_seq(&a, &["-map", "0:0", "-c:v", "copy"]));
        assert!(has_seq(&a, &["-map", "0:1", "-c:a", "aac", "-b:a", "192k", "-ac", "2"]));
        assert!(a.contains(&"-sn".to_string()) && a.contains(&"-dn".to_string()));
        assert!(has_seq(&a, &["-copyts", "-muxdelay", "0", "-muxpreload", "0", "-f", "mpegts", "pipe:1"]));
        assert_eq!(a.last().unwrap(), "pipe:1");
        // ffmpeg adds the Annex B conversion itself for MPEG-TS: no -bsf is passed.
        assert!(!a.contains(&"-bsf:v".to_string()));
    }

    #[test]
    fn remux_keeps_five_one_as_ac3_or_copies_the_audio() {
        let ac3 = plan_of(VideoAction::Copy, AudioAction::Encode { track_id: 1, codec: OutAudio::Ac3, channels: 6 }, SubAction::None);
        let a = build(&ac3, &h264_media(), 0.0, &AMF);
        assert!(has_seq(&a, &["-map", "0:1", "-c:a", "ac3", "-b:a", "448k", "-ac", "6"]), "{a:?}");
        // The second audio track is mapped by its own stream index.
        let copy = plan_of(VideoAction::Copy, AudioAction::Copy { track_id: 2 }, SubAction::None);
        let a = build(&copy, &h264_media(), 0.0, &AMF);
        assert!(has_seq(&a, &["-map", "0:2", "-c:a", "copy"]), "{a:?}");
        // Without audio.
        let none = plan_of(VideoAction::Copy, AudioAction::None, SubAction::None);
        assert!(build(&none, &h264_media(), 0.0, &AMF).contains(&"-an".to_string()));
    }

    #[test]
    fn start_goes_before_the_input() {
        let plan = plan_of(VideoAction::Copy, AudioAction::Copy { track_id: 1 }, SubAction::None);
        let a = build(&plan, &h264_media(), 1234.5678, &AMF);
        assert_eq!(after(&a, "-ss"), "1234.568");
        assert!(pos(&a, "-ss") < pos(&a, "-i"), "-ss is an input option");
        assert!(pos(&a, "-i") < pos(&a, "-copyts"));
        // A conversion keeps the order: hwaccel, then -ss, then -i.
        let conv = plan_of(encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false), AudioAction::Copy { track_id: 1 }, SubAction::None);
        let a = build(&conv, &hevc_hdr_media(), 60.0, &AMF);
        assert!(pos(&a, "-hwaccel") < pos(&a, "-ss") && pos(&a, "-ss") < pos(&a, "-i"), "{a:?}");
    }

    #[test]
    fn audio_only_goes_out_as_adts() {
        let m = CastMedia { container: Container::Ogg, duration: Some(10.0), video: None, audio: vec![audio(1, 0, AudioCodec::Opus, 2, true)], subtitles: vec![] };
        let plan = plan_of(VideoAction::Copy, AudioAction::Encode { track_id: 1, codec: OutAudio::Aac, channels: 2 }, SubAction::None);
        let a = build(&plan, &m, 5.0, &AMF);
        assert!(a.contains(&"-vn".to_string()));
        assert!(has_seq(&a, &["-f", "adts", "pipe:1"]));
        assert!(!a.contains(&"-copyts".to_string()));
        assert!(has_seq(&a, &["-map", "0:0", "-c:a", "aac"]));
        // Copying only AAC into ADTS; anything else is encoded.
        let copy = plan_of(VideoAction::Copy, AudioAction::Copy { track_id: 1 }, SubAction::None);
        assert!(has_seq(&build(&copy, &m, 0.0, &AMF), &["-c:a", "aac", "-b:a", "192k"]));
        let mut aac = m.clone();
        aac.audio[0].codec = AudioCodec::Aac;
        assert!(has_seq(&build(&copy, &aac, 0.0, &AMF), &["-c:a", "copy"]));
        assert_eq!(live_mime(&m), "audio/vnd.dlna.adts");
        assert_eq!(live_mime(&h264_media()), "video/mpeg");
    }

    // ---- convert --------------------------------------------------------------------------

    #[test]
    fn convert_amf_1080_uses_the_gpu_pipeline() {
        let plan = plan_of(encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false), AudioAction::Encode { track_id: 1, codec: OutAudio::Aac, channels: 2 }, SubAction::None);
        let m = media(video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr), vec![audio(1, 1, AudioCodec::Dts, 6, true)], vec![]);
        assert_eq!(FfmpegArgs::preferred_pipeline(&plan, &m, &AMF), Pipeline::Gpu);
        let a = build(&plan, &m, 0.0, &AMF);
        assert!(has_seq(&a, &["-hwaccel", HWACCEL, "-hwaccel_output_format", "d3d11"]));
        assert_eq!(after(&a, "-vf"), "vpp_amf=w=1920:h=1080:format=nv12:scale_type=bicubic");
        assert!(has_seq(&a, &["-c:v", "h264_amf", "-usage", "lowlatency", "-quality", "speed", "-rc", "cbr", "-b:v", "8000k", "-maxrate", "8000k", "-bufsize", "16000k", "-g", "48", "-bf", "0"]), "{a:?}");
        assert!(!a.contains(&"-color_trc".to_string()), "an SDR picture keeps its own tags");
    }

    #[test]
    fn convert_amf_720_bitrate_and_size() {
        let plan = plan_of(encode(OutVideo::H264, 1280, 720, 8, Hdr::Sdr, false), AudioAction::None, SubAction::None);
        let m = media(video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr), vec![], vec![]);
        let a = build(&plan, &m, 0.0, &AMF);
        assert!(after(&a, "-vf").starts_with("vpp_amf=w=1280:h=720:"));
        assert_eq!(after(&a, "-b:v"), "4500k");
        assert_eq!(after(&a, "-bufsize"), "9000k");
        assert!(a.contains(&"-an".to_string()));
    }

    #[test]
    fn convert_nvenc_and_mf_use_cpu_filters() {
        let m = media(video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr), vec![audio(1, 1, AudioCodec::Aac, 2, true)], vec![]);
        for (caps, name, enc_args) in [
            (NVENC, "h264_nvenc", vec!["-preset", "p2", "-tune", "ll", "-rc", "cbr", "-b:v", "8000k", "-maxrate", "8000k", "-bufsize", "16000k"]),
            (MF, "h264_mf", vec!["-rate_control", "cbr", "-b:v", "8000k"]),
        ] {
            let plan = plan_of(encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false), AudioAction::Copy { track_id: 1 }, SubAction::None);
            assert_eq!(FfmpegArgs::preferred_pipeline(&plan, &m, &caps), Pipeline::Safe);
            let a = build(&plan, &m, 0.0, &caps);
            assert!(has_seq(&a, &["-hwaccel", HWACCEL]) && !a.contains(&"-hwaccel_output_format".to_string()));
            assert_eq!(after(&a, "-vf"), "scale=1920:1080,format=nv12");
            assert_eq!(after(&a, "-c:v"), name);
            assert!(has_seq(&a, &enc_args), "{name}: {a:?}");
        }
        let mf720 = plan_of(encode(OutVideo::H264, 1280, 720, 8, Hdr::Sdr, false), AudioAction::None, SubAction::None);
        let a = build(&mf720, &m, 0.0, &MF);
        assert_eq!(after(&a, "-vf"), "scale=1280:720,format=nv12");
        assert_eq!(after(&a, "-b:v"), "4500k");
        assert_eq!(after(&a, "-g"), "48");
    }

    #[test]
    fn ten_bit_sources_go_to_nv12_for_h264() {
        let m = media(video(VideoCodec::Hevc, 1920, 1080, 10, Hdr::Sdr), vec![], vec![]);
        let plan = plan_of(encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false), AudioAction::None, SubAction::None);
        assert!(after(&build(&plan, &m, 0.0, &AMF), "-vf").contains("format=nv12"));
        assert!(after(&build(&plan, &m, 0.0, &NVENC), "-vf").ends_with("format=nv12"));
        assert!(!build(&plan, &m, 0.0, &AMF).iter().any(|a| a.contains("p010")));
    }

    #[test]
    fn no_usable_encoder_is_an_error() {
        let plan = plan_of(encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false), AudioAction::None, SubAction::None);
        let m = h264_media();
        assert_eq!(FfmpegArgs::build(&plan, &m, Path::new("a.mkv"), 0.0, &EncoderCaps::default()), Err(CastError::NoEncoder));
        // HEVC 10-bit needs an encoder that can do it (MF has no HEVC here).
        let hdr = plan_of(encode(OutVideo::Hevc, 1920, 1080, 10, Hdr::Hdr10, false), AudioAction::None, SubAction::None);
        assert_eq!(FfmpegArgs::build(&hdr, &hevc_hdr_media(), Path::new("a.mkv"), 0.0, &MF), Err(CastError::NoEncoder));
    }

    #[test]
    fn hdr_is_kept_as_hevc_main10() {
        let m = hevc_hdr_media();
        let plan = plan_of(encode(OutVideo::Hevc, 1920, 1080, 10, Hdr::Hdr10, false), AudioAction::Copy { track_id: 1 }, SubAction::None);
        let a = build(&plan, &m, 0.0, &AMF);
        assert_eq!(after(&a, "-vf"), "vpp_amf=w=1920:h=1080:format=p010le:scale_type=bicubic");
        assert!(has_seq(&a, &["-c:v", "hevc_amf"]) && has_seq(&a, &["-profile:v", "main10"]));
        assert_eq!(after(&a, "-b:v"), "4800k", "HEVC takes 60 % of 8 Mb/s");
        assert!(!a.contains(&"-color_trc".to_string()), "the GPU frames keep their own tags");
        // AMF on the safe pipeline sets the tags explicitly; the mastering display and content light level SEI
        // come from the frame side data, which survives `scale`/`format` (checked with the real encoder in
        // `core/tests/cast_transcode.rs`), so no option is needed for them.
        let safe = FfmpegArgs::build_with(&plan, &m, Path::new("a.mkv"), 0.0, &AMF, Pipeline::Safe).unwrap();
        assert!(has_seq(&safe, &["-c:v", "hevc_amf"]) && has_seq(&safe, &["-color_primaries", "bt2020", "-color_trc", "smpte2084"]));
        // CPU filters and NVENC: p010 as well, tags set explicitly.
        let a = build(&plan, &m, 0.0, &NVENC);
        assert!(has_seq(&a, &["-color_primaries", "bt2020", "-color_trc", "smpte2084", "-colorspace", "bt2020nc", "-color_range", "tv"]));
        assert_eq!(after(&a, "-vf"), "scale=1920:1080,format=p010le");
        assert!(has_seq(&a, &["-c:v", "hevc_nvenc"]) && has_seq(&a, &["-profile:v", "main10"]));
        // HLG keeps its curve.
        let hlg = plan_of(encode(OutVideo::Hevc, 1920, 1080, 10, Hdr::Hlg, false), AudioAction::None, SubAction::None);
        assert!(has_seq(&build(&hlg, &m, 0.0, &NVENC), &["-color_trc", "arib-std-b67"]));
    }

    #[test]
    fn hdr_to_sdr_uses_vpp_amf_on_amd_and_a_flat_conversion_elsewhere() {
        let m = hevc_hdr_media();
        let plan = plan_of(encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, true), AudioAction::None, SubAction::None);
        let a = build(&plan, &m, 0.0, &AMF);
        assert_eq!(after(&a, "-vf"), "vpp_amf=w=1920:h=1080:format=nv12:scale_type=bicubic:color_profile=bt709:out_trc=bt709:out_primaries=bt709");
        assert!(!a.contains(&"-color_trc".to_string()), "vpp_amf tags the frames BT.709 itself");
        let a = build(&plan, &m, 0.0, &NVENC);
        assert_eq!(after(&a, "-vf"), "scale=1920:1080:out_color_matrix=bt709,format=nv12");
        assert!(has_seq(&a, &["-color_trc", "bt709"]));
        // The plan tells the UI which of the two it is.
        let generic = super::super::device::DeviceProfile::from_protocol_info(super::super::device::tests::LG_SINK);
        let p = decide(&m, &generic, &CastPrefs { quality: Quality::P1080, ..Default::default() }, &AMF).unwrap();
        assert!(p.reasons.contains(&Reason::HdrToneMapClipped(Hdr::Hdr10)), "{:?}", p.reasons);
        let p = decide(&m, &generic, &CastPrefs::default(), &NVENC).unwrap();
        assert!(p.reasons.contains(&Reason::HdrToneMapFlat(Hdr::Hdr10)), "{:?}", p.reasons);
        let _ = lg();
    }

    // ---- burn-in --------------------------------------------------------------------------

    #[test]
    fn burn_in_embedded_text_subtitles_use_the_subtitle_stream_number() {
        let m = media(
            video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
            vec![audio(1, 1, AudioCodec::Aac, 2, true)],
            vec![sub(1, Some(2), SubCodec::Srt, None), sub(2, Some(3), SubCodec::Ass, None), sub(3, None, SubCodec::Srt, Some("C:\\m\\x.srt"))],
        );
        let plan = plan_of(encode(OutVideo::H264, 1280, 720, 8, Hdr::Sdr, false), AudioAction::Copy { track_id: 1 }, SubAction::BurnIn { track_id: 2 });
        // Burn-in cannot use the GPU filters.
        assert_eq!(FfmpegArgs::preferred_pipeline(&plan, &m, &AMF), Pipeline::Safe);
        let a = build(&plan, &m, 0.0, &AMF);
        // si is the number among the subtitle streams of the file (the second one), not its stream index.
        assert_eq!(after(&a, "-vf"), "scale=1280:720,subtitles=C\\\\:/films/a b.mkv:si=1,format=nv12");
        assert_eq!(after(&a, "-c:v"), "h264_amf");
    }

    #[test]
    fn keeping_the_style_of_embedded_ass_burns_it_in_with_the_files_own_fonts() {
        let m = media(
            video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
            vec![audio(1, 1, AudioCodec::Aac, 2, true)],
            vec![sub(1, Some(2), SubCodec::Ass, None)],
        );
        let prefs = CastPrefs { sub_track: Some(1), keep_sub_style: true, ..Default::default() };
        let plan = decide(&m, &lg(), &prefs, &AMF).unwrap();
        assert_eq!((plan.mode, &plan.subtitles), (CastMode::Convert, &SubAction::BurnIn { track_id: 1 }));
        // The filter opens the media file itself, so libass picks up the font attachments of the MKV.
        let a = build(&plan, &m, 12.5, &AMF);
        assert_eq!(after(&a, "-vf"), "scale=1920:1080,subtitles=C\\\\:/films/a b.mkv:si=0,format=nv12");
        assert_eq!(after(&a, "-c:v"), "h264_amf");
        assert!(pos(&a, "-ss") < pos(&a, "-i") && a.contains(&"-copyts".to_string()));
    }

    #[test]
    fn burn_in_external_file_escapes_the_windows_path() {
        let m = media(video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr), vec![], vec![sub(1, None, SubCodec::Ass, Some("D:\\Sub titles\\it's [1], 2;x.ass"))]);
        let plan = plan_of(encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false), AudioAction::None, SubAction::BurnIn { track_id: 1 });
        let a = build(&plan, &m, 30.0, &NVENC);
        assert_eq!(after(&a, "-vf"), "scale=1920:1080,subtitles=D\\\\:/Sub titles/it\\\\\\'s \\[1\\]\\, 2\\;x.ass,format=nv12");
        // -ss before -i keeps the original timestamps (-copyts), so the subtitles stay in sync.
        assert!(pos(&a, "-ss") < pos(&a, "-i") && a.contains(&"-copyts".to_string()));
    }

    #[test]
    fn escaping_of_filter_paths() {
        assert_eq!(escape_filter_path(Path::new("C:\\a\\b.ass")), "C\\\\:/a/b.ass");
        assert_eq!(escape_filter_path(Path::new("/tmp/x.srt")), "/tmp/x.srt");
        assert_eq!(escape_filter_path(Path::new("a,b")), "a\\,b");
    }

    #[test]
    fn burn_in_picture_subtitles_are_overlaid() {
        let m = media(
            video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
            vec![audio(1, 1, AudioCodec::Aac, 2, true)],
            vec![sub(1, Some(5), SubCodec::Pgs, None)],
        );
        let plan = plan_of(encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false), AudioAction::Copy { track_id: 1 }, SubAction::BurnIn { track_id: 1 });
        let a = build(&plan, &m, 0.0, &AMF);
        assert!(!a.contains(&"-vf".to_string()));
        let fc = after(&a, "-filter_complex");
        assert_eq!(fc, "[0:0]scale=1920:1080[v0];[0:5][v0]scale2ref[s0][v1];[v1][s0]overlay=eof_action=pass,format=nv12[vout]");
        assert!(has_seq(&a, &["-filter_complex", fc, "-map", "[vout]"]));
        assert!(has_seq(&a, &["-map", "0:1", "-c:a", "copy"]));
    }

    // ---- estimate -------------------------------------------------------------------------

    #[test]
    fn video_bitrates_by_height() {
        assert_eq!(video_bitrate(OutVideo::H264, 720), 4_500_000);
        assert_eq!(video_bitrate(OutVideo::H264, 1080), 8_000_000);
        assert_eq!(video_bitrate(OutVideo::H264, 2160), 20_000_000);
        assert_eq!(video_bitrate(OutVideo::H264, 480), 3_000_000);
        assert_eq!(video_bitrate(OutVideo::Hevc, 2160), 12_000_000);
        assert_eq!(video_bitrate(OutVideo::Hevc, 1080), 4_800_000);
    }

    #[test]
    fn estimates_are_above_the_real_stream() {
        // Convert 1080p H.264: 8 Mb/s video + 192 kb/s audio is 1.024 MB/s of payload for 100 s; with the
        // measured 5 % of encoder overshoot and 8 % of TS packaging the stream stays under the estimate.
        let m = h264_media();
        let conv = plan_of(encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false), AudioAction::Encode { track_id: 1, codec: OutAudio::Aac, channels: 2 }, SubAction::None);
        let est = estimate_len(&conv, &m, 5_000_000_000);
        let payload = 100.0 * (8_000_000.0 + 192_000.0) / 8.0;
        assert!(est as f64 >= payload * 1.05 * 1.08, "{est}");
        assert!(est as f64 <= payload * 1.2, "not absurdly high: {est}");
        // The estimate does not depend on the file size when the video is re-encoded.
        assert_eq!(est, estimate_len(&conv, &m, 1));
        // Remux: the file size plus the re-encoded audio, plus 8 %.
        let remux = plan_of(VideoAction::Copy, AudioAction::Encode { track_id: 1, codec: OutAudio::Aac, channels: 2 }, SubAction::None);
        let est = estimate_len(&remux, &m, 100_000_000);
        assert_eq!(est, ((100_000_000.0_f64 + 100.0 * 192_000.0 / 8.0) * 1.08).ceil() as u64);
        // Copied audio is part of the file size already.
        let copy = plan_of(VideoAction::Copy, AudioAction::Copy { track_id: 1 }, SubAction::None);
        assert_eq!(estimate_len(&copy, &m, 100_000_000), 108_000_000);
        // Unknown file size or duration still gives something above any real stream.
        assert!(estimate_len(&copy, &m, 0) >= (100.0 * 25_000_000.0 / 8.0) as u64);
        let mut no_duration = m.clone();
        no_duration.duration = None;
        assert!(estimate_len(&conv, &no_duration, 0) as f64 >= 3.0 * 3600.0 * 1_024_000.0);
        // Audio only.
        let music = CastMedia { container: Container::Ogg, duration: Some(200.0), video: None, audio: vec![audio(1, 0, AudioCodec::Opus, 2, true)], subtitles: vec![] };
        let aac = plan_of(VideoAction::Copy, AudioAction::Encode { track_id: 1, codec: OutAudio::Aac, channels: 2 }, SubAction::None);
        assert_eq!(estimate_len(&aac, &music, 1_000_000), (200.0_f64 * 24_000.0 * 1.08).ceil() as u64);
    }

    // ---- probe ----------------------------------------------------------------------------

    const ENCODERS: &str = "Encoders:
 V..... = Video
 A..... = Audio
 ------
 V....D h264_amf             AMD AMF H.264 Encoder (codec h264)
 V....D h264_mf              H264 via MediaFoundation (codec h264)
 V....D h264_nvenc           NVIDIA NVENC H.264 encoder (codec h264)
 V....D hevc_amf             AMD AMF HEVC encoder (codec hevc)
 V....D hevc_mf              HEVC via MediaFoundation (codec hevc)
 A....D aac                  AAC (Advanced Audio Coding)
 S..... srt                  SubRip subtitle
";

    #[test]
    fn encoder_list_parsing() {
        let names = parse_encoder_list(ENCODERS);
        assert_eq!(names.len(), 7, "{names:?}");
        for n in ["h264_amf", "hevc_mf", "aac", "srt"] {
            assert!(names.contains(n), "{n}");
        }
        assert!(!names.contains("Encoders:") && !names.contains("="));
        assert!(parse_encoder_list("").is_empty());
    }

    #[test]
    fn probe_cases_cover_the_encoders_of_the_build() {
        let cases = probe_cases(&parse_encoder_list(ENCODERS));
        // h264: amf, nvenc, mf; hevc: amf and mf, each also in 10-bit; no hevc_nvenc in this list.
        assert_eq!(cases.len(), 3 + 2 * 2);
        assert!(cases.contains(&ProbeCase { encoder: HwEncoder::Amf, codec: OutVideo::Hevc, ten_bit: true }));
        assert!(!cases.iter().any(|c| c.encoder == HwEncoder::Nvenc && c.codec == OutVideo::Hevc));
        assert!(probe_cases(&HashSet::new()).is_empty());
    }

    #[test]
    fn probe_command_lines() {
        let a = probe_args(ProbeCase { encoder: HwEncoder::Amf, codec: OutVideo::H264, ten_bit: false });
        assert!(a.iter().any(|x| x == "color=c=black:s=256x144:r=25:d=0.2,format=nv12[v]"));
        assert!(has_seq(&a, &["-map", "[v]", "-c:v", "h264_amf", "-f", "mpegts", "pipe:1"]));
        let b = probe_args(ProbeCase { encoder: HwEncoder::Nvenc, codec: OutVideo::Hevc, ten_bit: true });
        assert!(b.iter().any(|x| x.ends_with("format=p010le[v]")));
        assert!(has_seq(&b, &["-c:v", "hevc_nvenc", "-profile:v", "main10"]));
    }

    #[test]
    fn caps_from_probe_results() {
        let case = |encoder, codec, ten_bit| ProbeCase { encoder, codec, ten_bit };
        let results = [
            (case(HwEncoder::Amf, OutVideo::H264, false), true),
            (case(HwEncoder::Amf, OutVideo::Hevc, false), true),
            (case(HwEncoder::Amf, OutVideo::Hevc, true), true),
            (case(HwEncoder::Nvenc, OutVideo::H264, false), false),
            (case(HwEncoder::MediaFoundation, OutVideo::H264, false), true),
            (case(HwEncoder::MediaFoundation, OutVideo::Hevc, false), false),
            (case(HwEncoder::MediaFoundation, OutVideo::Hevc, true), true),
        ];
        let caps = caps_from_results(&results);
        assert_eq!(caps.amf, HwSupport::FULL);
        assert_eq!(caps.nvenc, HwSupport::NONE);
        assert_eq!(caps.mf, HwSupport::H264_ONLY, "10-bit without 8-bit HEVC does not count");
        assert!((caps.h264, caps.hevc, caps.hevc_10bit) == (true, true, true));
        assert_eq!(caps.best(OutVideo::H264, false), Some(HwEncoder::Amf));
        assert_eq!(caps.best(OutVideo::Hevc, true), Some(HwEncoder::Amf));
        assert_eq!(caps_from_results(&[]), EncoderCaps::default());
        let nv = caps_from_results(&[(case(HwEncoder::Nvenc, OutVideo::H264, false), true), (case(HwEncoder::MediaFoundation, OutVideo::H264, false), true)]);
        assert_eq!(nv.best(OutVideo::H264, false), Some(HwEncoder::Nvenc), "NVENC before Media Foundation");
        assert_eq!(nv.best(OutVideo::Hevc, false), None);
    }

    #[test]
    fn convert_videotoolbox_uses_cpu_filters_and_its_own_encoder_options() {
        let vt = EncoderCaps::with_videotoolbox(HwSupport::NONE, HwSupport::NONE, HwSupport::NONE, HwSupport::FULL);
        let m = media(video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr), vec![audio(1, 1, AudioCodec::Aac, 2, true)], vec![]);
        let plan = plan_of(encode(OutVideo::H264, 1920, 1080, 8, Hdr::Sdr, false), AudioAction::Copy { track_id: 1 }, SubAction::None);
        assert_eq!(FfmpegArgs::preferred_pipeline(&plan, &m, &vt), Pipeline::Safe);
        let a = build(&plan, &m, 0.0, &vt);
        assert_eq!(after(&a, "-vf"), "scale=1920:1080,format=nv12");
        assert!(has_seq(&a, &["-c:v", "h264_videotoolbox", "-b:v", "8000k", "-maxrate", "8000k", "-bufsize", "16000k", "-g", "48", "-bf", "0", "-realtime", "1", "-allow_sw", "0"]), "{a:?}");
        let hdr = media(video(VideoCodec::Hevc, 3840, 2160, 10, Hdr::Hdr10), vec![], vec![]);
        let plan = plan_of(encode(OutVideo::Hevc, 1920, 1080, 10, Hdr::Hdr10, false), AudioAction::None, SubAction::None);
        let a = build(&plan, &hdr, 0.0, &vt);
        assert!(has_seq(&a, &["-c:v", "hevc_videotoolbox"]) && has_seq(&a, &["-profile:v", "main10"]), "{a:?}");
    }

    #[test]
    fn videotoolbox_is_probed_and_counted_in_the_caps() {
        let list = " V....D h264_videotoolbox    VideoToolbox H.264 Encoder (codec h264)\n V....D hevc_videotoolbox    VideoToolbox H.265 Encoder (codec hevc)\n V....D prores_videotoolbox  ProRes\n";
        let cases = probe_cases(&parse_encoder_list(list));
        assert_eq!(cases.len(), 3, "h264, hevc and hevc 10-bit");
        assert!(cases.iter().all(|c| c.encoder == HwEncoder::VideoToolbox));
        let results: Vec<(ProbeCase, bool)> = cases.iter().map(|c| (*c, true)).collect();
        let caps = caps_from_results(&results);
        assert_eq!(caps.vt, HwSupport::FULL);
        assert_eq!(caps.best(OutVideo::Hevc, true), Some(HwEncoder::VideoToolbox));
        assert!(caps.h264 && caps.hevc && caps.hevc_10bit);
        assert_eq!(caps.amf, HwSupport::NONE);
    }

    #[test]
    fn gop_is_two_seconds() {
        assert_eq!(gop_for(Some(24.0)), 48);
        assert_eq!(gop_for(Some(29.97)), 60);
        assert_eq!(gop_for(Some(60.0)), 120);
        assert_eq!(gop_for(None), 60);
    }
}
