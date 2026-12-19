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
    Encode { codec: OutVideo, width: u32, height: u32, bit_depth: u8, hdr_out: Hdr, tonemap: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioAction {
    Copy { track_id: i64 },
    Encode { track_id: i64, codec: OutAudio, channels: u8 },
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubAction {
    None,
    /// Left inside the file; the TV shows it (Direct only).
    Embedded { track_id: i64 },
    /// Served next to the video as SRT (`CaptionInfo.sec`); `convert_to_srt` when it is not SRT already
    /// or must be extracted from the file.
    Sidecar { track_id: i64, convert_to_srt: bool },
    /// Printed into the video (forces a conversion).
    BurnIn { track_id: i64 },
}

/// Why a decision is not the plain direct one, for logs and UI.
#[derive(Debug, Clone, PartialEq)]
pub enum Reason {
    ContainerUnsupported(Container),
    VideoCodecUnsupported(VideoCodec),
    VideoTooLarge { width: u32, height: u32 },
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
    pub const NONE: HwSupport = HwSupport { h264: false, hevc: false, hevc_10bit: false };
    pub const FULL: HwSupport = HwSupport { h264: true, hevc: true, hevc_10bit: true };
    pub const H264_ONLY: HwSupport = HwSupport { h264: true, hevc: false, hevc_10bit: false };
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
        EncoderCaps::from_parts(amf, nvenc, mf, HwSupport::NONE, HwSupport::NONE, HwSupport::NONE, HwSupport::NONE)
    }

    /// Caps of the Linux encoders (VA-API and the two software ones).
    pub const fn linux(vaapi: HwSupport, x264: HwSupport, openh264: HwSupport) -> EncoderCaps {
        EncoderCaps::from_parts(HwSupport::NONE, HwSupport::NONE, HwSupport::NONE, vaapi, x264, openh264, HwSupport::NONE)
    }

    /// Like [`EncoderCaps::new`] with the VideoToolbox result too (a Mac).
    pub const fn with_videotoolbox(amf: HwSupport, nvenc: HwSupport, mf: HwSupport, vt: HwSupport) -> EncoderCaps {
        EncoderCaps::from_parts(amf, nvenc, mf, HwSupport::NONE, HwSupport::NONE, HwSupport::NONE, vt)
    }

    /// The same caps with `encoder` set to `support`.
    pub const fn with(self, encoder: HwEncoder, support: HwSupport) -> EncoderCaps {
        let (mut amf, mut nvenc, mut mf, mut vaapi, mut x264, mut openh264, mut vt) =
            (self.amf, self.nvenc, self.mf, self.vaapi, self.x264, self.openh264, self.vt);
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

    const fn from_parts(amf: HwSupport, nvenc: HwSupport, mf: HwSupport, vaapi: HwSupport, x264: HwSupport, openh264: HwSupport, vt: HwSupport) -> EncoderCaps {
        let all = [amf, nvenc, mf, vaapi, x264, openh264, vt];
        let (mut h264, mut hevc, mut hevc_10bit) = (false, false, false);
        let mut i = 0;
        while i < all.len() {
            h264 |= all[i].h264;
            hevc |= all[i].hevc;
            hevc_10bit |= all[i].hevc_10bit;
            i += 1;
        }
        EncoderCaps { h264, hevc, hevc_10bit, amf, nvenc, mf, vaapi, x264, openh264, vt }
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
pub fn decide(media: &CastMedia, device: &DeviceProfile, prefs: &CastPrefs, encoders: &EncoderCaps) -> Result<CastPlan, CastError> {
    let mut reasons = Vec::new();

    // Video: copyable only when the device handles codec, size, bit depth and HDR kind.
    let mut video_copy = match &media.video {
        Some(v) => video_supported(v, device, &mut reasons),
        None => true,
    };

    // Audio: the TV plays the default (else first) track by itself; others need a remux.
    let tv_default = media.audio.iter().find(|a| a.default).or(media.audio.first());
    let chosen = prefs.audio_track.and_then(|id| media.audio.iter().find(|a| a.id == id)).or(tv_default);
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
    let sub = media.video.as_ref().and(prefs.sub_track).and_then(|id| media.subtitles.iter().find(|s| s.id == id));
    let direct_ignoring_subs = container_ok && video_copy && audio_copy && audio_default;
    let subtitles = match sub {
        None => SubAction::None,
        Some(s) if !s.is_text() => {
            reasons.push(Reason::ImageSubtitles);
            SubAction::BurnIn { track_id: s.id }
        }
        Some(s) if s.codec == super::media::SubCodec::Ass && prefs.keep_sub_style && encoders.h264 => {
            reasons.push(Reason::SubtitleStyleKept);
            SubAction::BurnIn { track_id: s.id }
        }
        Some(s) if s.external => {
            if device.external_srt {
                SubAction::Sidecar { track_id: s.id, convert_to_srt: s.codec != super::media::SubCodec::Srt }
            } else {
                reasons.push(Reason::SubtitlesNotSupported);
                SubAction::BurnIn { track_id: s.id }
            }
        }
        Some(s) if device.embedded_text_subs && s.default && direct_ignoring_subs => SubAction::Embedded { track_id: s.id },
        Some(s) if device.external_srt => SubAction::Sidecar { track_id: s.id, convert_to_srt: true },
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
            AudioAction::Encode { track_id: a.id, codec: OutAudio::Ac3, channels: a.channels.min(6) }
        }
        Some(a) => AudioAction::Encode { track_id: a.id, codec: OutAudio::Aac, channels: 2 },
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
    let container = if mode == CastMode::Direct { media.container.clone() } else { device.remux_container.clone() };
    Ok(CastPlan { mode, video, audio, subtitles, container, reasons })
}

fn video_supported(v: &VideoStream, device: &DeviceProfile, reasons: &mut Vec<Reason>) -> bool {
    let Some(cap) = device.video_cap(&v.codec) else {
        reasons.push(Reason::VideoCodecUnsupported(v.codec.clone()));
        return false;
    };
    let mut ok = true;
    if v.width > cap.max_width || v.height > cap.max_height {
        reasons.push(Reason::VideoTooLarge { width: v.width, height: v.height });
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
        Container::MpegTs => matches!(codec, VideoCodec::H264 | VideoCodec::Hevc | VideoCodec::Mpeg2 | VideoCodec::Mpeg4Part2),
        Container::Mp4 => matches!(codec, VideoCodec::H264 | VideoCodec::Hevc | VideoCodec::Vp9 | VideoCodec::Av1 | VideoCodec::Mpeg4Part2),
        Container::Matroska => true,
        _ => false,
    }
}

/// Whether `container` can carry the copied audio `codec` in a way TVs accept.
fn can_carry_audio(container: &Container, codec: &AudioCodec) -> bool {
    match container {
        Container::MpegTs => matches!(codec, AudioCodec::Aac | AudioCodec::Ac3 | AudioCodec::Eac3 | AudioCodec::Dts | AudioCodec::Mp3),
        Container::Mp4 => matches!(codec, AudioCodec::Aac | AudioCodec::Ac3 | AudioCodec::Eac3 | AudioCodec::Mp3 | AudioCodec::Flac | AudioCodec::Opus),
        Container::Matroska => true,
        _ => false,
    }
}

fn even(x: u32) -> u32 {
    (x & !1).max(2)
}

fn plan_encode(v: &VideoStream, device: &DeviceProfile, prefs: &CastPrefs, enc: &EncoderCaps, reasons: &mut Vec<Reason>) -> Result<VideoAction, CastError> {
    let hdr = v.hdr != Hdr::Sdr;
    // Dolby Vision falls back to its HDR10 base layer.
    let hdr_out = if v.hdr == Hdr::DolbyVision { Hdr::Hdr10 } else { v.hdr };
    let keep_hdr = hdr
        && enc.hevc
        && enc.hevc_10bit
        && device.video_cap(&VideoCodec::Hevc).is_some_and(|c| c.max_bit_depth >= 10 && c.hdr.contains(&hdr_out));
    if !keep_hdr && !enc.h264 {
        return Err(CastError::NoEncoder);
    }
    // A software encoder cannot keep up with 1080p on most PCs: Auto stops at 720p with it. What counts is
    // the encoder of the codec this plan uses.
    let encoder = if keep_hdr { enc.best(OutVideo::Hevc, true) } else { enc.best(OutVideo::H264, false) };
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
        (even((f64::from(v.width) * f64::from(cap_height) / f64::from(v.height)).round() as u32), cap_height)
    };
    if keep_hdr {
        return Ok(VideoAction::Encode { codec: OutVideo::Hevc, width, height, bit_depth: 10, hdr_out, tonemap: false });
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
    Ok(VideoAction::Encode { codec: OutVideo::H264, width, height, bit_depth: 8, hdr_out: Hdr::Sdr, tonemap: hdr })
}

#[cfg(test)]
mod tests {
    use super::super::device::tests::{LG_SINK, lg};
    use super::super::device::VideoCap;
    use super::super::media::{SubCodec, SubtitleStream};
    use super::*;
    use std::path::PathBuf;

    const ALL: EncoderCaps = EncoderCaps::new(HwSupport::FULL, HwSupport::NONE, HwSupport::NONE);
    const H264_ONLY: EncoderCaps = EncoderCaps::new(HwSupport::H264_ONLY, HwSupport::NONE, HwSupport::NONE);

    fn video(codec: VideoCodec, w: u32, h: u32, depth: u8, hdr: Hdr) -> VideoStream {
        VideoStream { ff_index: None, codec, profile: None, bit_depth: depth, width: w, height: h, fps: Some(24.0), hdr }
    }
    fn audio(id: i64, codec: AudioCodec, channels: u8, default: bool) -> AudioStream {
        AudioStream { id, ff_index: None, codec, channels, default }
    }
    fn sub(id: i64, codec: SubCodec, external: bool, default: bool) -> SubtitleStream {
        let external_path = external.then(|| PathBuf::from("movie.ass"));
        SubtitleStream { id, ff_index: None, codec, external, external_path, default }
    }
    fn media(container: Container, v: VideoStream, a: Vec<AudioStream>, s: Vec<SubtitleStream>) -> CastMedia {
        CastMedia { container, duration: Some(100.0), video: Some(v), audio: a, subtitles: s }
    }
    fn generic() -> DeviceProfile {
        DeviceProfile::from_protocol_info(LG_SINK)
    }
    fn h264_mp4() -> CastMedia {
        media(Container::Mp4, video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr), vec![audio(1, AudioCodec::Aac, 2, true)], vec![])
    }
    fn hevc_hdr() -> CastMedia {
        media(Container::Mp4, video(VideoCodec::Hevc, 3840, 2160, 10, Hdr::Hdr10), vec![audio(1, AudioCodec::Eac3, 6, true)], vec![])
    }

    #[test]
    fn h264_aac_mp4_is_direct() {
        let p = decide(&h264_mp4(), &lg(), &CastPrefs::default(), &ALL).unwrap();
        assert_eq!((p.mode, p.video, p.audio, p.subtitles, p.container), (CastMode::Direct, VideoAction::Copy, AudioAction::Copy { track_id: 1 }, SubAction::None, Container::Mp4));
        assert!(p.reasons.is_empty());
    }

    #[test]
    fn a_file_without_audio_can_be_direct() {
        let m = media(Container::Mp4, video(VideoCodec::Hevc, 3840, 2160, 10, Hdr::Hdr10), vec![], vec![]);
        let p = decide(&m, &lg(), &CastPrefs::default(), &ALL).unwrap();
        assert_eq!((p.mode, p.audio), (CastMode::Direct, AudioAction::None));
    }

    #[test]
    fn h264_dts_mkv_direct_on_lg_remux_on_generic() {
        let m = media(Container::Matroska, video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr), vec![audio(1, AudioCodec::Dts, 6, true)], vec![]);
        assert_eq!(decide(&m, &lg(), &CastPrefs::default(), &ALL).unwrap().mode, CastMode::Direct);
        let p = decide(&m, &generic(), &CastPrefs::default(), &H264_ONLY).unwrap();
        assert_eq!((p.mode, p.video, p.container), (CastMode::Remux, VideoAction::Copy, Container::MpegTs));
        assert_eq!(p.audio, AudioAction::Encode { track_id: 1, codec: OutAudio::Ac3, channels: 6 });
        assert!(p.reasons.contains(&Reason::AudioCodecUnsupported(AudioCodec::Dts)));
        // Stereo DTS goes to AAC.
        let stereo = media(Container::Matroska, video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr), vec![audio(1, AudioCodec::Dts, 2, true)], vec![]);
        let p = decide(&stereo, &generic(), &CastPrefs::default(), &H264_ONLY).unwrap();
        assert_eq!(p.audio, AudioAction::Encode { track_id: 1, codec: OutAudio::Aac, channels: 2 });
    }

    #[test]
    fn non_default_audio_forces_remux() {
        let m = media(
            Container::Matroska,
            video(VideoCodec::H264, 1920, 1080, 8, Hdr::Sdr),
            vec![audio(1, AudioCodec::Aac, 2, true), audio(2, AudioCodec::Ac3, 6, false)],
            vec![],
        );
        let prefs = CastPrefs { audio_track: Some(2), ..Default::default() };
        let p = decide(&m, &lg(), &prefs, &ALL).unwrap();
        assert_eq!((p.mode, p.audio, p.container), (CastMode::Remux, AudioAction::Copy { track_id: 2 }, Container::MpegTs));
        assert!(p.reasons.contains(&Reason::AudioTrackNotDefault));
        // Selecting the default track explicitly stays direct.
        let prefs = CastPrefs { audio_track: Some(1), ..Default::default() };
        assert_eq!(decide(&m, &lg(), &prefs, &ALL).unwrap().mode, CastMode::Direct);
    }

    #[test]
    fn hevc_hdr10_4k() {
        assert_eq!(decide(&hevc_hdr(), &lg(), &CastPrefs::default(), &ALL).unwrap().mode, CastMode::Direct);
        let p = decide(&hevc_hdr(), &generic(), &CastPrefs::default(), &ALL).unwrap();
        assert_eq!(p.mode, CastMode::Convert);
        assert_eq!(p.video, VideoAction::Encode { codec: OutVideo::H264, width: 1920, height: 1080, bit_depth: 8, hdr_out: Hdr::Sdr, tonemap: true });
        assert_eq!(p.container, Container::MpegTs);
        // A device that can show HEVC HDR10 keeps the HDR when the encoder allows it.
        let mut dev = generic();
        dev.video.push(VideoCap { codec: VideoCodec::Hevc, max_width: 1920, max_height: 1080, max_bit_depth: 10, hdr: [Hdr::Sdr, Hdr::Hdr10].into_iter().collect() });
        let p = decide(&hevc_hdr(), &dev, &CastPrefs::default(), &ALL).unwrap();
        assert_eq!(p.video, VideoAction::Encode { codec: OutVideo::Hevc, width: 1920, height: 1080, bit_depth: 10, hdr_out: Hdr::Hdr10, tonemap: false });
        // Without a 10-bit encoder it falls back to tone-mapped H.264.
        let p = decide(&hevc_hdr(), &dev, &CastPrefs::default(), &H264_ONLY).unwrap();
        assert!(matches!(p.video, VideoAction::Encode { codec: OutVideo::H264, tonemap: true, .. }));
    }

    #[test]
    fn vp9_cannot_go_into_ts() {
        let m = media(Container::WebM, video(VideoCodec::Vp9, 1920, 1080, 8, Hdr::Sdr), vec![audio(1, AudioCodec::Opus, 2, true)], vec![]);
        let p = decide(&m, &lg(), &CastPrefs::default(), &ALL).unwrap();
        assert_eq!(p.mode, CastMode::Convert);
        assert!(p.reasons.contains(&Reason::CannotRemux(VideoCodec::Vp9)));
        assert!(matches!(p.video, VideoAction::Encode { codec: OutVideo::H264, .. }));
        assert_eq!(p.audio, AudioAction::Encode { track_id: 1, codec: OutAudio::Aac, channels: 2 });
    }

    #[test]
    fn subtitles() {
        let mut m = h264_mp4();
        m.subtitles = vec![sub(1, SubCodec::Pgs, false, false), sub(2, SubCodec::Ass, true, false), sub(3, SubCodec::Srt, false, true), sub(4, SubCodec::Srt, true, false)];
        let pick = |id| CastPrefs { sub_track: Some(id), ..Default::default() };
        let p = decide(&m, &lg(), &pick(1), &ALL).unwrap();
        assert_eq!((p.mode, p.subtitles), (CastMode::Convert, SubAction::BurnIn { track_id: 1 }));
        let p = decide(&m, &lg(), &pick(2), &ALL).unwrap();
        assert_eq!((p.mode, p.subtitles), (CastMode::Direct, SubAction::Sidecar { track_id: 2, convert_to_srt: true }));
        assert_eq!(decide(&m, &lg(), &pick(4), &ALL).unwrap().subtitles, SubAction::Sidecar { track_id: 4, convert_to_srt: false });
        // LG does not show tracks inside the file: an embedded text track goes out as a sidecar, video still Direct.
        let p = decide(&m, &lg(), &pick(3), &ALL).unwrap();
        assert_eq!((p.mode, p.subtitles), (CastMode::Direct, SubAction::Sidecar { track_id: 3, convert_to_srt: true }));
        // A device that does show embedded text keeps it in the file.
        let mut shows = lg();
        shows.embedded_text_subs = true;
        assert_eq!(decide(&m, &shows, &pick(3), &ALL).unwrap().subtitles, SubAction::Embedded { track_id: 3 });
        assert_eq!(decide(&m, &lg(), &CastPrefs::default(), &ALL).unwrap().subtitles, SubAction::None);
        // Embedded text is extracted when the TV cannot show it itself.
        let p = decide(&m, &generic(), &pick(3), &ALL).unwrap();
        assert_eq!((p.mode, p.subtitles), (CastMode::Direct, SubAction::Sidecar { track_id: 3, convert_to_srt: true }));
        // Without any text-subtitle route they are burned in.
        let mut dev = lg();
        dev.external_srt = false;
        assert_eq!(decide(&m, &dev, &pick(2), &ALL).unwrap().subtitles, SubAction::BurnIn { track_id: 2 });
        dev.embedded_text_subs = false;
        assert_eq!(decide(&m, &dev, &pick(3), &ALL).unwrap().mode, CastMode::Convert);
        // Burn-in needs an encoder.
        assert_eq!(decide(&m, &lg(), &pick(1), &EncoderCaps::default()), Err(CastError::NoEncoder));
    }

    #[test]
    fn keeping_the_subtitle_style_burns_ass_in_but_nothing_else() {
        let mut m = h264_mp4();
        m.subtitles = vec![sub(1, SubCodec::Ass, false, true), sub(2, SubCodec::Ass, true, false), sub(3, SubCodec::Srt, false, false)];
        let keep = |id| CastPrefs { sub_track: Some(id), keep_sub_style: true, ..Default::default() };
        // Embedded and external ASS are printed into the video, whatever the TV can show itself.
        for id in [1, 2] {
            let p = decide(&m, &lg(), &keep(id), &ALL).unwrap();
            assert_eq!((p.mode, p.subtitles), (CastMode::Convert, SubAction::BurnIn { track_id: id }));
            assert!(matches!(p.video, VideoAction::Encode { codec: OutVideo::H264, width: 1920, height: 1080, .. }));
            assert!(p.reasons.contains(&Reason::SubtitleStyleKept), "{:?}", p.reasons);
        }
        // Off (the default): the usual SRT route, no conversion.
        let p = decide(&m, &lg(), &CastPrefs { sub_track: Some(1), ..Default::default() }, &ALL).unwrap();
        assert_eq!((p.mode, p.subtitles), (CastMode::Direct, SubAction::Sidecar { track_id: 1, convert_to_srt: true }));
        assert!(!p.reasons.contains(&Reason::SubtitleStyleKept));
        // Other text subtitles have no style to keep.
        let p = decide(&m, &lg(), &keep(3), &ALL).unwrap();
        assert_eq!((p.mode, p.subtitles), (CastMode::Direct, SubAction::Sidecar { track_id: 3, convert_to_srt: true }));
        // Without a video encoder the usual route stays (no failure).
        let p = decide(&m, &lg(), &keep(1), &EncoderCaps::default()).unwrap();
        assert_eq!((p.mode, p.subtitles), (CastMode::Direct, SubAction::Sidecar { track_id: 1, convert_to_srt: true }));
        // A 4K source still goes out at the quality the user chose (1080p on Auto): the usual rules.
        let mut uhd = hevc_hdr();
        uhd.subtitles = vec![sub(1, SubCodec::Ass, false, true)];
        let p = decide(&uhd, &generic(), &keep(1), &ALL).unwrap();
        assert!(matches!(p.video, VideoAction::Encode { height: 1080, .. }), "{:?}", p.video);
    }

    #[test]
    fn quality_720_scales_and_keeps_even_sizes() {
        let m = media(Container::Avi, video(VideoCodec::Other("msmpeg4v3".into()), 1920, 1080, 8, Hdr::Sdr), vec![audio(1, AudioCodec::Mp3, 2, true)], vec![]);
        let prefs = CastPrefs { quality: Quality::P720, ..Default::default() };
        let p = decide(&m, &lg(), &prefs, &ALL).unwrap();
        assert_eq!(p.video, VideoAction::Encode { codec: OutVideo::H264, width: 1280, height: 720, bit_depth: 8, hdr_out: Hdr::Sdr, tonemap: false });
        let odd = media(Container::Avi, video(VideoCodec::Other("x".into()), 1918, 1078, 8, Hdr::Sdr), vec![], vec![]);
        let p = decide(&odd, &lg(), &prefs, &ALL).unwrap();
        assert!(matches!(p.video, VideoAction::Encode { width, height: 720, .. } if width % 2 == 0 && width == 1282 - 2));
        // 4K source goes to 1080p on Auto.
        let p = decide(&hevc_hdr(), &generic(), &CastPrefs::default(), &ALL).unwrap();
        assert!(matches!(p.video, VideoAction::Encode { width: 1920, height: 1080, .. }));
    }

    #[test]
    fn auto_quality_stops_at_720p_with_a_software_encoder() {
        let m = media(Container::Avi, video(VideoCodec::Other("msmpeg4v3".into()), 1920, 1080, 8, Hdr::Sdr), vec![audio(1, AudioCodec::Mp3, 2, true)], vec![]);
        let x264 = EncoderCaps::linux(HwSupport::NONE, HwSupport::H264_ONLY, HwSupport::NONE);
        let p = decide(&m, &lg(), &CastPrefs::default(), &x264).unwrap();
        assert!(matches!(p.video, VideoAction::Encode { codec: OutVideo::H264, width: 1280, height: 720, .. }), "{:?}", p.video);
        // Asked for explicitly, 1080p stays.
        let prefs = CastPrefs { quality: Quality::P1080, ..Default::default() };
        assert!(matches!(decide(&m, &lg(), &prefs, &x264).unwrap().video, VideoAction::Encode { height: 1080, .. }));
        // VA-API is a GPU encoder: 1080p on Auto; HDR goes through HEVC Main10 when the TV takes it.
        let vaapi = EncoderCaps::linux(HwSupport::FULL, HwSupport::H264_ONLY, HwSupport::NONE);
        assert!(matches!(decide(&m, &lg(), &CastPrefs::default(), &vaapi).unwrap().video, VideoAction::Encode { height: 1080, .. }));
    }

    #[test]
    fn the_720p_cap_follows_the_encoder_of_the_chosen_codec() {
        // VA-API makes only HEVC (Main10 too), x264 makes H.264: HDR10 kept on HEVC is a GPU encode.
        let caps = EncoderCaps::linux(HwSupport { h264: false, hevc: true, hevc_10bit: true }, HwSupport::H264_ONLY, HwSupport::NONE);
        let mut dev = generic();
        dev.video.push(VideoCap { codec: VideoCodec::Hevc, max_width: 1920, max_height: 1080, max_bit_depth: 10, hdr: [Hdr::Sdr, Hdr::Hdr10].into_iter().collect() });
        let p = decide(&hevc_hdr(), &dev, &CastPrefs::default(), &caps).unwrap();
        assert_eq!(p.video, VideoAction::Encode { codec: OutVideo::Hevc, width: 1920, height: 1080, bit_depth: 10, hdr_out: Hdr::Hdr10, tonemap: false });
        // A TV without HEVC HDR gets tone-mapped H.264 from x264, so 720p.
        let p = decide(&hevc_hdr(), &generic(), &CastPrefs::default(), &caps).unwrap();
        assert!(matches!(p.video, VideoAction::Encode { codec: OutVideo::H264, height: 720, tonemap: true, .. }), "{:?}", p.video);
    }

    #[test]
    fn no_encoder_is_an_error() {
        let none = EncoderCaps::default();
        assert_eq!(decide(&hevc_hdr(), &generic(), &CastPrefs::default(), &none), Err(CastError::NoEncoder));
        // Direct needs no encoder.
        assert_eq!(decide(&h264_mp4(), &lg(), &CastPrefs::default(), &none).unwrap().mode, CastMode::Direct);
    }

    #[test]
    fn audio_only_file() {
        let m = CastMedia { container: Container::Mp4, duration: Some(10.0), video: None, audio: vec![audio(1, AudioCodec::Aac, 2, true)], subtitles: vec![] };
        let p = decide(&m, &lg(), &CastPrefs::default(), &ALL).unwrap();
        assert_eq!((p.mode, p.audio), (CastMode::Direct, AudioAction::Copy { track_id: 1 }));
    }

    #[test]
    fn mp3_flac_and_m4a_are_direct_on_the_lg_and_on_a_generic_profile() {
        let generic = DeviceProfile::from_protocol_info(
            "http-get:*:audio/mpeg:*,http-get:*:audio/x-flac:*,http-get:*:audio/mp4:*,http-get:*:audio/vnd.dlna.adts:*",
        );
        for (container, codec) in [(Container::Mp3, AudioCodec::Mp3), (Container::Flac, AudioCodec::Flac), (Container::Mp4, AudioCodec::Aac)] {
            let m = CastMedia { container: container.clone(), duration: Some(10.0), video: None, audio: vec![audio(1, codec.clone(), 2, true)], subtitles: vec![] };
            for (name, device) in [("lg", lg()), ("generic", generic.clone())] {
                let p = decide(&m, &device, &CastPrefs::default(), &ALL).unwrap();
                assert_eq!((p.mode, &p.audio), (CastMode::Direct, &AudioAction::Copy { track_id: 1 }), "{name} {container:?}");
                assert_eq!(p.container, container);
            }
        }
        // Opus in Ogg is not in the device's audio list: the audio is re-encoded (Remux), not Direct.
        let opus = CastMedia { container: Container::Ogg, duration: Some(10.0), video: None, audio: vec![audio(1, AudioCodec::Opus, 2, true)], subtitles: vec![] };
        let p = decide(&opus, &lg(), &CastPrefs::default(), &ALL).unwrap();
        assert_eq!(p.mode, CastMode::Remux);
        assert!(matches!(p.audio, AudioAction::Encode { codec: OutAudio::Aac, .. }));
    }
}
