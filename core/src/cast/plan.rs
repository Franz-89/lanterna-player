//! The casting decision: direct, remux or convert, for one file on one device.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::device::DeviceProfile;
use super::media::{AudioCodec, AudioStream, CastMedia, Container, Hdr, VideoCodec, VideoStream};

/// How the file reaches the TV.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastMode {
    /// The original file, served as it is.
    Direct,
    /// Video copied; audio converted and/or track picked, in the device's remux container.
    Remux,
    /// Video re-encoded (on the GPU).
    Convert,
}

/// Codec of re-encoded video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutVideo {
    H264,
    Hevc,
}

/// Codec of re-encoded audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutAudio {
    Aac,
    Ac3,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VideoAction {
    Copy,
    Encode {
        codec: OutVideo,
        width: u32,
        height: u32,
        bit_depth: u8,
        hdr_out: Hdr,
        tonemap: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioAction {
    Copy {
        track_id: i64,
    },
    Encode {
        track_id: i64,
        codec: OutAudio,
        channels: u8,
    },
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubAction {
    None,
    /// Left inside the file; the TV shows it (Direct only).
    Embedded {
        track_id: i64,
    },
    /// Served next to the video as SRT (`CaptionInfo.sec`); `convert_to_srt` when it is not SRT already
    /// or must be extracted from the file.
    Sidecar {
        track_id: i64,
        convert_to_srt: bool,
    },
    /// Printed into the video (forces a conversion).
    BurnIn {
        track_id: i64,
    },
}

/// Why a decision is not the plain direct one, for logs and UI.
#[derive(Debug, Clone, PartialEq)]
pub enum Reason {
    ContainerUnsupported(Container),
    VideoCodecUnsupported(VideoCodec),
    VideoTooLarge {
        width: u32,
        height: u32,
    },
    VideoBitDepth(u8),
    HdrUnsupported(Hdr),
    HdrToneMapped(Hdr),
    AudioCodecUnsupported(AudioCodec),
    AudioTooManyChannels(u8),
    AudioTrackNotDefault,
    AudioNotCarriable(AudioCodec),
    ImageSubtitles,
    SubtitlesNotSupported,
    /// The user asked to keep the look of ASS/SSA subtitles (fonts, colours, positions): they are printed
    /// into the video, which needs a conversion.
    SubtitleStyleKept,
    /// The copied video codec cannot be carried by the device's remux container.
    CannotRemux(VideoCodec),
    /// HDR is turned into SDR by the AMD video processor: the transfer curve and colors are converted, but
    /// bright highlights are clipped instead of rolled off.
    HdrToneMapClipped(Hdr),
    /// HDR is turned into SDR without any conversion of colors and brightness (no tone mapping filter is
    /// available for this encoder): the picture may look flat and dark.
    HdrToneMapFlat(Hdr),
}

/// Quality setting of the user (stored in the settings as `auto`, `p1080`, `p720`, `p2160`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    #[default]
    Auto,
    P1080,
    P720,
    /// Up to 4K: never upscales, so only a file that is 4K already goes out in 4K.
    P2160,
}

/// Choices made in Lanterna.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CastPrefs {
    pub quality: Quality,
    /// Selected audio track (mpv id); `None` = the file's default.
    pub audio_track: Option<i64>,
    /// Selected subtitle track (mpv id); `None` = off.
    pub sub_track: Option<i64>,
    /// Keep the look of ASS/SSA subtitles by printing them into the video (a full conversion). Ignored when
    /// the selected track is not ASS/SSA or no video encoder exists.
    pub keep_sub_style: bool,
}

/// A video encoder of `ffmpeg`, in the order Lanterna prefers them. Despite the name, the last two are
/// software encoders: the fallback on Linux when the GPU cannot encode (the Windows build has neither).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HwEncoder {
    /// AMD AMF (`h264_amf`, `hevc_amf`).
    Amf,
    /// NVIDIA NVENC (`h264_nvenc`, `hevc_nvenc`).
    Nvenc,
    /// VA-API on Linux: Intel and AMD GPUs through Mesa or Intel's driver (`h264_vaapi`, `hevc_vaapi`).
    Vaapi,
    /// The Windows Media Foundation encoder of the GPU (`h264_mf`, `hevc_mf`).
    MediaFoundation,
    /// Apple VideoToolbox, the encoder of the GPU or media engine of a Mac (`h264_videotoolbox`,
    /// `hevc_videotoolbox`): the only hardware one there.
    VideoToolbox,
    /// x264 on the CPU (`libx264`, H.264 only): in GPL builds of FFmpeg such as RPM Fusion's.
    Libx264,
    /// Cisco's OpenH264 on the CPU (`libopenh264`, H.264 only): in Fedora's own FFmpeg.
    OpenH264,
}

impl HwEncoder {
    /// Order of preference: AMF, NVENC, VA-API, Media Foundation, VideoToolbox, then the software
    /// encoders (each build of `ffmpeg` has the ones of its own platform only).
    pub const PREFERRED: [HwEncoder; 7] = [
        HwEncoder::Amf,
        HwEncoder::Nvenc,
        HwEncoder::Vaapi,
        HwEncoder::MediaFoundation,
        HwEncoder::VideoToolbox,
        HwEncoder::Libx264,
        HwEncoder::OpenH264,
    ];

    /// The FFmpeg encoder name for `codec`. The software encoders only make H.264 ([`HwEncoder::makes`]).
    pub fn ffmpeg_name(self, codec: OutVideo) -> &'static str {
        match (self, codec) {
            (HwEncoder::Amf, OutVideo::H264) => "h264_amf",
            (HwEncoder::Amf, OutVideo::Hevc) => "hevc_amf",
            (HwEncoder::Nvenc, OutVideo::H264) => "h264_nvenc",
            (HwEncoder::Nvenc, OutVideo::Hevc) => "hevc_nvenc",
            (HwEncoder::Vaapi, OutVideo::H264) => "h264_vaapi",
            (HwEncoder::Vaapi, OutVideo::Hevc) => "hevc_vaapi",
            (HwEncoder::MediaFoundation, OutVideo::H264) => "h264_mf",
            (HwEncoder::MediaFoundation, OutVideo::Hevc) => "hevc_mf",
            (HwEncoder::VideoToolbox, OutVideo::H264) => "h264_videotoolbox",
            (HwEncoder::VideoToolbox, OutVideo::Hevc) => "hevc_videotoolbox",
            (HwEncoder::Libx264, _) => "libx264",
            (HwEncoder::OpenH264, _) => "libopenh264",
        }
    }

    /// Whether this encoder is tried for `codec`.
    pub fn makes(self, codec: OutVideo) -> bool {
        codec == OutVideo::H264 || !self.is_software()
    }

    /// Runs on the CPU: slow, so Auto quality stops at 720p with it.
    pub fn is_software(self) -> bool {
        matches!(self, HwEncoder::Libx264 | HwEncoder::OpenH264)
    }
}

/// What one hardware encoder can do on this PC (each tested with a tiny encode).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HwSupport {
    pub h264: bool,
    pub hevc: bool,
    /// HEVC Main10 (10-bit, p010).
    pub hevc_10bit: bool,
}

impl HwSupport {
    pub const NONE: HwSupport = HwSupport {
        h264: false,
        hevc: false,
        hevc_10bit: false,
    };
    pub const FULL: HwSupport = HwSupport {
        h264: true,
        hevc: true,
        hevc_10bit: true,
    };
    pub const H264_ONLY: HwSupport = HwSupport {
        h264: true,
        hevc: false,
        hevc_10bit: false,
    };
}

/// Encoders available on this PC, filled by `transcode::probe` (the UI caches the result).
///
/// `h264`, `hevc` and `hevc_10bit` are the union over all encoders (what [`decide`] looks at); the
/// per-encoder fields say which encoder does it, for the ffmpeg command line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EncoderCaps {
    pub h264: bool,
    pub hevc: bool,
    pub hevc_10bit: bool,
    pub amf: HwSupport,
    pub nvenc: HwSupport,
    pub mf: HwSupport,
    pub vaapi: HwSupport,
    /// `libx264` (H.264 only).
    pub x264: HwSupport,
    /// `libopenh264` (H.264 only).
    pub openh264: HwSupport,
    /// Apple VideoToolbox.
    pub vt: HwSupport,
}

impl EncoderCaps {
    /// Caps of the Windows encoders; the union fields are worked out here.
    pub const fn new(amf: HwSupport, nvenc: HwSupport, mf: HwSupport) -> EncoderCaps {
        EncoderCaps::from_parts(
            amf,
            nvenc,
            mf,
            HwSupport::NONE,
            HwSupport::NONE,
            HwSupport::NONE,
            HwSupport::NONE,
        )
    }

    /// Caps of the Linux encoders (VA-API and the two software ones).
    pub const fn linux(vaapi: HwSupport, x264: HwSupport, openh264: HwSupport) -> EncoderCaps {
        EncoderCaps::from_parts(
            HwSupport::NONE,
            HwSupport::NONE,
            HwSupport::NONE,
            vaapi,
            x264,
            openh264,
            HwSupport::NONE,
        )
    }

    /// Like [`EncoderCaps::new`] with the VideoToolbox result too (a Mac).
    pub const fn with_videotoolbox(
        amf: HwSupport,
        nvenc: HwSupport,
        mf: HwSupport,
        vt: HwSupport,
    ) -> EncoderCaps {
        EncoderCaps::from_parts(
            amf,
            nvenc,
            mf,
            HwSupport::NONE,
            HwSupport::NONE,
            HwSupport::NONE,
            vt,
        )
    }

    /// The same caps with `encoder` set to `support`.
    pub const fn with(self, encoder: HwEncoder, support: HwSupport) -> EncoderCaps {
        let (mut amf, mut nvenc, mut mf, mut vaapi, mut x264, mut openh264, mut vt) = (
            self.amf,
            self.nvenc,
            self.mf,
            self.vaapi,
            self.x264,
            self.openh264,
            self.vt,
        );
        match encoder {
            HwEncoder::Amf => amf = support,
            HwEncoder::Nvenc => nvenc = support,
            HwEncoder::Vaapi => vaapi = support,
            HwEncoder::MediaFoundation => mf = support,
            HwEncoder::VideoToolbox => vt = support,
            HwEncoder::Libx264 => x264 = support,
            HwEncoder::OpenH264 => openh264 = support,
        }
        EncoderCaps::from_parts(amf, nvenc, mf, vaapi, x264, openh264, vt)
    }

    const fn from_parts(
        amf: HwSupport,
        nvenc: HwSupport,
        mf: HwSupport,
        vaapi: HwSupport,
        x264: HwSupport,
        openh264: HwSupport,
        vt: HwSupport,
    ) -> EncoderCaps {
        let all = [amf, nvenc, mf, vaapi, x264, openh264, vt];
        let (mut h264, mut hevc, mut hevc_10bit) = (false, false, false);
        let mut i = 0;
        while i < all.len() {
            h264 |= all[i].h264;
            hevc |= all[i].hevc;
            hevc_10bit |= all[i].hevc_10bit;
            i += 1;
        }
        EncoderCaps {
            h264,
            hevc,
            hevc_10bit,
            amf,
            nvenc,
            mf,
            vaapi,
            x264,
            openh264,
            vt,
        }
    }

    pub fn support(&self, encoder: HwEncoder) -> HwSupport {
        match encoder {
            HwEncoder::Amf => self.amf,
            HwEncoder::Nvenc => self.nvenc,
            HwEncoder::Vaapi => self.vaapi,
            HwEncoder::MediaFoundation => self.mf,
            HwEncoder::VideoToolbox => self.vt,
            HwEncoder::Libx264 => self.x264,
            HwEncoder::OpenH264 => self.openh264,
        }
    }

    /// The preferred encoder able to produce `codec` (10-bit HEVC when `ten_bit`).
    pub fn best(&self, codec: OutVideo, ten_bit: bool) -> Option<HwEncoder> {
        HwEncoder::PREFERRED.into_iter().find(|e| {
            let s = self.support(*e);
            match codec {
                OutVideo::H264 => s.h264,
                OutVideo::Hevc => s.hevc && (!ten_bit || s.hevc_10bit),
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CastPlan {
    pub mode: CastMode,
    pub video: VideoAction,
    pub audio: AudioAction,
    pub subtitles: SubAction,
    /// Output container: the original for Direct, the device's remux container otherwise.
    pub container: Container,
    pub reasons: Vec<Reason>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CastError {
    /// The video must be re-encoded but no usable encoder exists on this PC.
    #[error("no video encoder available for this file")]
    NoEncoder,
    /// The file cannot be sent as it is and there is no `ffmpeg` to remux or convert it.
    #[error("no ffmpeg to prepare this file")]
    NoFfmpeg,
    /// This way of sending the file is not implemented yet.
    #[error("casting in {0:?} mode is not supported yet")]
    NotYetSupported(CastMode),
    /// The TV did not answer, or answered with a fault.
    #[error("TV error: {0}")]
    Dlna(#[from] super::dlna::DlnaError),
    /// The local casting server could not start.
    #[error("cannot start the casting server: {0}")]
    Server(String),
    /// The address of the TV could not be worked out from its description.
    #[error("cannot find the address of the TV in {0}")]
    BadRenderer(String),
    /// The file to cast cannot be read.
    #[error("cannot read the file: {0}")]
    Io(String),
    /// The controller was disconnected.
    #[error("the casting session is closed")]
    Disconnected,
}

/// Decides how `media` is sent to `device`.
pub fn decide(
    media: &CastMedia,
    device: &DeviceProfile,
    prefs: &CastPrefs,
    encoders: &EncoderCaps,
) -> Result<CastPlan, CastError> {
    let mut reasons = Vec::new();

    // Video: copyable only when the device handles codec, size, bit depth and HDR kind.
    let mut video_copy = match &media.video {
        Some(v) => video_supported(v, device, &mut reasons),
        None => true,
    };

    // Audio: the TV plays the default (else first) track by itself; others need a remux.
    let tv_default = media
        .audio
        .iter()
        .find(|a| a.default)
        .or(media.audio.first());
    let chosen = prefs
        .audio_track
        .and_then(|id| media.audio.iter().find(|a| a.id == id))
        .or(tv_default);
    // A file without audio has nothing to convert on that side.
    let audio_copy = chosen.is_none_or(|a| audio_supported(a, device, &mut reasons));
    let audio_default = chosen.zip(tv_default).is_none_or(|(c, d)| c.id == d.id);
    if !audio_default {
        reasons.push(Reason::AudioTrackNotDefault);
    }

    let container_ok = device.containers.contains(&media.container);
    if !container_ok {
        reasons.push(Reason::ContainerUnsupported(media.container.clone()));
    }

    // Subtitles. Without a video there is nothing to show them on.
    let sub = media
        .video
        .as_ref()
        .and(prefs.sub_track)
        .and_then(|id| media.subtitles.iter().find(|s| s.id == id));
    let direct_ignoring_subs = container_ok && video_copy && audio_copy && audio_default;
    let subtitles = match sub {
        None => SubAction::None,
        Some(s) if !s.is_text() => {
            reasons.push(Reason::ImageSubtitles);
            SubAction::BurnIn { track_id: s.id }
        }
        Some(s)
            if s.codec == super::media::SubCodec::Ass && prefs.keep_sub_style && encoders.h264 =>
        {
            reasons.push(Reason::SubtitleStyleKept);
            SubAction::BurnIn { track_id: s.id }
        }
        Some(s) if s.external => {
            if device.external_srt {
                SubAction::Sidecar {
                    track_id: s.id,
                    convert_to_srt: s.codec != super::media::SubCodec::Srt,
                }
            } else {
                reasons.push(Reason::SubtitlesNotSupported);
                SubAction::BurnIn { track_id: s.id }
            }
        }
        Some(s) if device.embedded_text_subs && s.default && direct_ignoring_subs => {
            SubAction::Embedded { track_id: s.id }
        }
        Some(s) if device.external_srt => SubAction::Sidecar {
            track_id: s.id,
            convert_to_srt: true,
        },
        Some(s) => {
            reasons.push(Reason::SubtitlesNotSupported);
            SubAction::BurnIn { track_id: s.id }
        }
    };
    let burn_in = matches!(subtitles, SubAction::BurnIn { .. });
    if burn_in {
        video_copy = false;
    }

    let direct = direct_ignoring_subs && !burn_in;
    let mut audio_copy = audio_copy;
    if !direct {
        // The remux container must be able to carry what is copied.
        if let Some(v) = media.video.as_ref().filter(|_| video_copy)
            && !can_carry_video(&device.remux_container, &v.codec)
        {
            reasons.push(Reason::CannotRemux(v.codec.clone()));
            video_copy = false;
        }
        if let Some(a) = chosen.filter(|_| audio_copy)
            && !can_carry_audio(&device.remux_container, &a.codec)
        {
            reasons.push(Reason::AudioNotCarriable(a.codec.clone()));
            audio_copy = false;
        }
    }

    let video = match (&media.video, video_copy) {
        (Some(v), false) => plan_encode(v, device, prefs, encoders, &mut reasons)?,
        _ => VideoAction::Copy,
    };
    let audio = match chosen {
        None => AudioAction::None,
        Some(a) if audio_copy => AudioAction::Copy { track_id: a.id },
        Some(a) if a.channels > 2 && device.audio.contains(&AudioCodec::Ac3) => {
            AudioAction::Encode {
                track_id: a.id,
                codec: OutAudio::Ac3,
                channels: a.channels.min(6),
            }
        }
        Some(a) => AudioAction::Encode {
            track_id: a.id,
            codec: OutAudio::Aac,
            channels: 2,
        },
    };

    let mode = if matches!(video, VideoAction::Encode { .. }) {
        CastMode::Convert
    } else if direct {
        CastMode::Direct
    } else {
        CastMode::Remux
    };
    // Audio-only files that are not sent as they are use the device's remux container too (MPEG-TS with
    // AAC); a dedicated audio output container, if one is wanted, is for the Remux step.
    let container = if mode == CastMode::Direct {
        media.container.clone()
    } else {
        device.remux_container.clone()
    };
    Ok(CastPlan {
        mode,
        video,
        audio,
        subtitles,
        container,
        reasons,
    })
}

fn video_supported(v: &VideoStream, device: &DeviceProfile, reasons: &mut Vec<Reason>) -> bool {
    let Some(cap) = device.video_cap(&v.codec) else {
        reasons.push(Reason::VideoCodecUnsupported(v.codec.clone()));
        return false;
    };
    let mut ok = true;
    if v.width > cap.max_width || v.height > cap.max_height {
        reasons.push(Reason::VideoTooLarge {
            width: v.width,
            height: v.height,
        });
        ok = false;
    }
    if v.bit_depth > cap.max_bit_depth {
        reasons.push(Reason::VideoBitDepth(v.bit_depth));
        ok = false;
    }
    if !cap.hdr.contains(&v.hdr) {
        reasons.push(Reason::HdrUnsupported(v.hdr));
        ok = false;
    }
    ok
}

fn audio_supported(a: &AudioStream, device: &DeviceProfile, reasons: &mut Vec<Reason>) -> bool {
    if !device.audio.contains(&a.codec) {
        reasons.push(Reason::AudioCodecUnsupported(a.codec.clone()));
        false
    } else if a.channels > device.max_channels {
        reasons.push(Reason::AudioTooManyChannels(a.channels));
        false
    } else {
        true
    }
}

/// Whether `container` can carry the copied video `codec`.
fn can_carry_video(container: &Container, codec: &VideoCodec) -> bool {
    match container {
        Container::MpegTs => matches!(
            codec,
            VideoCodec::H264 | VideoCodec::Hevc | VideoCodec::Mpeg2 | VideoCodec::Mpeg4Part2
        ),
        Container::Mp4 => matches!(
            codec,
            VideoCodec::H264
                | VideoCodec::Hevc
                | VideoCodec::Vp9
                | VideoCodec::Av1
                | VideoCodec::Mpeg4Part2
        ),
        Container::Matroska => true,
        _ => false,
    }
}

/// Whether `container` can carry the copied audio `codec` in a way TVs accept.
fn can_carry_audio(container: &Container, codec: &AudioCodec) -> bool {
    match container {
        Container::MpegTs => matches!(
            codec,
            AudioCodec::Aac
                | AudioCodec::Ac3
                | AudioCodec::Eac3
                | AudioCodec::Dts
                | AudioCodec::Mp3
        ),
        Container::Mp4 => matches!(
            codec,
            AudioCodec::Aac
                | AudioCodec::Ac3
                | AudioCodec::Eac3
                | AudioCodec::Mp3
                | AudioCodec::Flac
                | AudioCodec::Opus
        ),
        Container::Matroska => true,
        _ => false,
    }
}

fn even(x: u32) -> u32 {
    (x & !1).max(2)
}

fn plan_encode(
    v: &VideoStream,
    device: &DeviceProfile,
    prefs: &CastPrefs,
    enc: &EncoderCaps,
    reasons: &mut Vec<Reason>,
) -> Result<VideoAction, CastError> {
    let hdr = v.hdr != Hdr::Sdr;
    // Dolby Vision falls back to its HDR10 base layer.
    let hdr_out = if v.hdr == Hdr::DolbyVision {
        Hdr::Hdr10
    } else {
        v.hdr
    };
    let keep_hdr = hdr
        && enc.hevc
        && enc.hevc_10bit
        && device
            .video_cap(&VideoCodec::Hevc)
            .is_some_and(|c| c.max_bit_depth >= 10 && c.hdr.contains(&hdr_out));
    if !keep_hdr && !enc.h264 {
        return Err(CastError::NoEncoder);
    }
    // A software encoder cannot keep up with 1080p on most PCs: Auto stops at 720p with it. What counts is
    // the encoder of the codec this plan uses.
    let encoder = if keep_hdr {
        enc.best(OutVideo::Hevc, true)
    } else {
        enc.best(OutVideo::H264, false)
    };
    let software = encoder.is_some_and(HwEncoder::is_software);
    let cap_height = match prefs.quality {
        Quality::Auto if software => 720,
        Quality::Auto | Quality::P1080 => 1080,
        Quality::P720 => 720,
        Quality::P2160 => 2160,
    };
    let (width, height) = if v.height <= cap_height {
        (even(v.width), even(v.height))
    } else {
        (
            even((f64::from(v.width) * f64::from(cap_height) / f64::from(v.height)).round() as u32),
            cap_height,
        )
    };
    if keep_hdr {
        return Ok(VideoAction::Encode {
            codec: OutVideo::Hevc,
            width,
            height,
            bit_depth: 10,
            hdr_out,
            tonemap: false,
        });
    }
    if hdr {
        reasons.push(Reason::HdrToneMapped(v.hdr));
        // Only the AMD video processor converts HDR to SDR (see `transcode`).
        reasons.push(if encoder == Some(HwEncoder::Amf) {
            Reason::HdrToneMapClipped(v.hdr)
        } else {
            Reason::HdrToneMapFlat(v.hdr)
        });
    }
    Ok(VideoAction::Encode {
        codec: OutVideo::H264,
        width,
        height,
        bit_depth: 8,
        hdr_out: Hdr::Sdr,
        tonemap: hdr,
    })
}

#[cfg(test)]
mod tests;
