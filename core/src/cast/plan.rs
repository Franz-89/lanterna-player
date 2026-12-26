//! The casting decision: direct, remux or convert, for one file on one device.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::device::DeviceProfile;
use super::media::{AudioCodec, AudioStream, CastMedia, Container, Hdr, VideoCodec, VideoStream};
pub use crate::media::encoders::{EncoderCaps, HwEncoder, HwSupport, OutVideo};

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
