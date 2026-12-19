//! The ffmpeg command line.

use super::*;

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
    pub fn build(
        plan: &CastPlan,
        media: &CastMedia,
        input: &Path,
        start: f64,
        caps: &EncoderCaps,
    ) -> Result<Vec<String>, CastError> {
        Self::build_with(
            plan,
            media,
            input,
            start,
            caps,
            Self::preferred_pipeline(plan, media, caps),
        )
    }

    /// The pipeline to try first: the GPU one when the encoder is AMF on Windows or VA-API on Linux, the
    /// source is H.264/HEVC (decodable on the GPU) and nothing is burnt into the picture; otherwise the safe
    /// one.
    pub fn preferred_pipeline(plan: &CastPlan, media: &CastMedia, caps: &EncoderCaps) -> Pipeline {
        Self::preferred_pipeline_on(Host::CURRENT, plan, media, caps)
    }

    pub(crate) fn preferred_pipeline_on(
        host: Host,
        plan: &CastPlan,
        media: &CastMedia,
        caps: &EncoderCaps,
    ) -> Pipeline {
        let VideoAction::Encode {
            codec, bit_depth, ..
        } = &plan.video
        else {
            return Pipeline::Safe;
        };
        let gpu_encoder = matches!(
            (host, caps.best(*codec, *bit_depth > 8)),
            (Host::Windows, Some(HwEncoder::Amf)) | (Host::Linux, Some(HwEncoder::Vaapi))
        );
        let burn = matches!(plan.subtitles, SubAction::BurnIn { .. });
        let decodable = media
            .video
            .as_ref()
            .is_some_and(|v| matches!(v.codec, VideoCodec::H264 | VideoCodec::Hevc));
        if gpu_encoder && !burn && decodable {
            Pipeline::Gpu
        } else {
            Pipeline::Safe
        }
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
        let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-v", "error"]
            .map(String::from)
            .to_vec();
        let audio_only = is_audio_only(media);
        let gpu = pipeline == Pipeline::Gpu
            && Self::preferred_pipeline_on(host, plan, media, caps) == Pipeline::Gpu;
        if let (
            VideoAction::Encode {
                codec, bit_depth, ..
            },
            false,
        ) = (&plan.video, audio_only)
        {
            a.extend(decode_args(host, caps.best(*codec, *bit_depth > 8), gpu));
        }
        if start > 0.0 {
            a.extend(["-ss".to_string(), format!("{start:.3}")]);
        }
        a.extend(["-i".to_string(), input.to_string_lossy().into_owned()]);

        // Video.
        if audio_only {
            a.push("-vn".into());
        } else if let (
            VideoAction::Encode {
                codec,
                width,
                height,
                bit_depth,
                hdr_out,
                tonemap,
            },
            Some(v),
        ) = (&plan.video, &media.video)
        {
            let encoder = caps
                .best(*codec, *bit_depth > 8)
                .ok_or(CastError::NoEncoder)?;
            let ten_bit = *bit_depth > 8;
            let target = Target {
                width: *width,
                height: *height,
                ten_bit,
                tonemap: *tonemap,
            };
            let video_map = v.ff_index.map_or("0:v:0".to_string(), |i| format!("0:{i}"));
            match video_filters(plan, media, input, &video_map, &target, encoder, gpu) {
                Filters::Simple(vf) => {
                    a.extend(["-map".to_string(), video_map]);
                    a.extend(["-vf".to_string(), vf]);
                }
                Filters::Complex(fc) => {
                    a.extend([
                        "-filter_complex".to_string(),
                        fc,
                        "-map".to_string(),
                        "[vout]".to_string(),
                    ]);
                }
            }
            a.extend(encoder_args(
                encoder,
                *codec,
                ten_bit,
                video_bitrate(*codec, *height),
                gop_for(v.fps),
            ));
            // On the GPU pipeline the frames carry their tags (vpp_amf sets them); asking the encoder for
            // other ones makes ffmpeg insert a CPU scaler that cannot take GPU frames.
            if !gpu {
                a.extend(color_args(*hdr_out, *tonemap));
            }
        } else if let Some(v) = &media.video {
            a.extend([
                "-map".to_string(),
                v.ff_index.map_or("0:v:0".to_string(), |i| format!("0:{i}")),
            ]);
            a.extend(["-c:v", "copy"].map(String::from));
        }

        // Audio.
        match (&plan.audio, chosen_audio(plan, media)) {
            (AudioAction::None, _) | (_, None) => a.push("-an".into()),
            (action, Some(track)) => {
                a.extend([
                    "-map".to_string(),
                    track
                        .ff_index
                        .map_or("0:a:0".to_string(), |i| format!("0:{i}")),
                ]);
                a.extend(audio_args(action, &track.codec, audio_only));
            }
        }
        a.extend(["-sn", "-dn"].map(String::from));

        // Container.
        if audio_only {
            a.extend(["-f", "adts", "pipe:1"].map(String::from));
        } else {
            a.extend(
                [
                    "-copyts",
                    "-muxdelay",
                    "0",
                    "-muxpreload",
                    "0",
                    "-f",
                    "mpegts",
                    "pipe:1",
                ]
                .map(String::from),
            );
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
pub(super) fn gop_for(fps: Option<f64>) -> u32 {
    (fps.filter(|f| *f > 1.0).unwrap_or(30.0) * 2.0)
        .round()
        .clamp(24.0, 240.0) as u32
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
fn video_filters(
    plan: &CastPlan,
    media: &CastMedia,
    input: &Path,
    video_map: &str,
    t: &Target,
    encoder: HwEncoder,
    gpu: bool,
) -> Filters {
    let pix = if t.ten_bit { "p010le" } else { "nv12" };
    if gpu && encoder == HwEncoder::Vaapi {
        // VA-API scales on the GPU; `tonemap_vaapi` (Intel's video processor; other drivers refuse it, and
        // the safe pipeline takes over) converts HDR to SDR first.
        let scale = format!("scale_vaapi=w={}:h={}:format={pix}", t.width, t.height);
        return Filters::Simple(if t.tonemap {
            format!("tonemap_vaapi=format=nv12:t=bt709:m=bt709:p=bt709,{scale}")
        } else {
            scale
        });
    }
    if gpu {
        // `vpp_amf` scales and converts on the GPU. Tone mapping to SDR is the conversion of the transfer
        // curve and the primaries to BT.709 (highlights are clipped).
        let mut f = format!(
            "vpp_amf=w={}:h={}:format={pix}:scale_type=bicubic",
            t.width, t.height
        );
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
    let upload = if encoder == HwEncoder::Vaapi {
        ",hwupload"
    } else {
        ""
    };
    let pix = format!("{}{upload}", pixel_format(encoder, t.ten_bit));
    match &plan.subtitles {
        SubAction::BurnIn { track_id } => {
            match media.subtitles.iter().find(|s| s.id == *track_id) {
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
                        log::warn!(
                            "cast: picture subtitles of an external file cannot be burnt in"
                        );
                        Filters::Simple(format!("{scale},format={pix}"))
                    }
                },
                None => Filters::Simple(format!("{scale},format={pix}")),
            }
        }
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
        let si = media
            .subtitles
            .iter()
            .filter(|s| !s.external)
            .position(|s| s.id == sub.id)?;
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
    escape(
        &escape(&slashed, &['\\', '\'', ':']),
        &['\\', '\'', ',', ';', '[', ']'],
    )
}

/// Encoder options: constant-ish bitrate with a cap, a 2 s GOP and the low-latency settings.
fn encoder_args(
    encoder: HwEncoder,
    codec: OutVideo,
    ten_bit: bool,
    bps: u64,
    gop: u32,
) -> Vec<String> {
    let name = encoder.ffmpeg_name(codec).to_string();
    let rate = kbps(bps);
    let buffer = kbps(bps * 2);
    let mut a: Vec<String> = vec!["-c:v".into(), name];
    let mut push = |items: &[&str]| a.extend(items.iter().map(|s| s.to_string()));
    match encoder {
        HwEncoder::Amf => {
            push(&[
                "-usage",
                "lowlatency",
                "-quality",
                "speed",
                "-rc",
                "cbr",
                "-b:v",
                &rate,
                "-maxrate",
                &rate,
                "-bufsize",
                &buffer,
            ]);
            push(&["-g", &gop.to_string(), "-bf", "0"]);
        }
        HwEncoder::Nvenc => {
            push(&[
                "-preset", "p2", "-tune", "ll", "-rc", "cbr", "-b:v", &rate, "-maxrate", &rate,
                "-bufsize", &buffer,
            ]);
            push(&["-g", &gop.to_string(), "-bf", "0"]);
        }
        HwEncoder::MediaFoundation => {
            push(&[
                "-rate_control",
                "cbr",
                "-b:v",
                &rate,
                "-g",
                &gop.to_string(),
                "-hw_encoding",
                "1",
            ]);
        }
        HwEncoder::Vaapi => {
            push(&[
                "-rc_mode", "CBR", "-b:v", &rate, "-maxrate", &rate, "-bufsize", &buffer,
            ]);
            push(&["-g", &gop.to_string(), "-bf", "0"]);
        }
        HwEncoder::Libx264 => {
            // The fastest presets lose little at these bitrates; zerolatency drops the look-ahead and the
            // B-frames, so the first picture after a seek comes out at once.
            push(&[
                "-preset",
                "veryfast",
                "-tune",
                "zerolatency",
                "-b:v",
                &rate,
                "-maxrate",
                &rate,
                "-bufsize",
                &buffer,
            ]);
            push(&["-g", &gop.to_string(), "-bf", "0"]);
        }
        HwEncoder::OpenH264 => {
            push(&[
                "-rc_mode",
                "bitrate",
                "-b:v",
                &rate,
                "-maxrate",
                &rate,
                "-g",
                &gop.to_string(),
            ]);
        }
        HwEncoder::VideoToolbox => {
            // Real time, no software fallback (the probe would otherwise pass on a Mac without the engine).
            push(&[
                "-b:v",
                &rate,
                "-maxrate",
                &rate,
                "-bufsize",
                &buffer,
                "-g",
                &gop.to_string(),
                "-bf",
                "0",
            ]);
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
    [
        "-color_primaries",
        primaries,
        "-color_trc",
        trc,
        "-colorspace",
        matrix,
        "-color_range",
        "tv",
    ]
    .map(String::from)
    .to_vec()
}

fn audio_args(action: &AudioAction, source: &AudioCodec, audio_only: bool) -> Vec<String> {
    let aac = || {
        ["-c:a", "aac", "-b:a", "192k", "-ac", "2"]
            .map(String::from)
            .to_vec()
    };
    match action {
        // ADTS carries AAC only.
        AudioAction::Copy { .. } if audio_only && *source != AudioCodec::Aac => aac(),
        AudioAction::Copy { .. } => ["-c:a", "copy"].map(String::from).to_vec(),
        AudioAction::Encode {
            codec: OutAudio::Aac,
            ..
        } => aac(),
        AudioAction::Encode {
            codec: OutAudio::Ac3,
            channels,
            ..
        } if !audio_only => [
            "-c:a".to_string(),
            "ac3".into(),
            "-b:a".into(),
            "448k".into(),
            "-ac".into(),
            channels.to_string(),
        ]
        .to_vec(),
        AudioAction::Encode { .. } => aac(),
        AudioAction::None => Vec::new(),
    }
}
