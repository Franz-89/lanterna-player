//! What we know about the file being cast, built from mpv properties.

use std::path::PathBuf;

use crate::mpv::MpvNode;

/// Container (demuxer) of a file or of a TV-supported format.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Container {
    Mp4,
    Matroska,
    WebM,
    Avi,
    MpegTs,
    Asf,
    Mpeg,
    Ogg,
    Flv,
    /// Audio-only containers.
    Mp3,
    Flac,
    Wav,
    /// Raw AAC (ADTS).
    Aac,
    Other(String),
}

/// Video codec.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VideoCodec {
    H264,
    Hevc,
    Vp8,
    Vp9,
    Av1,
    Mpeg2,
    Mpeg4Part2,
    Vc1,
    /// WMV9 (`wmv3`). The older WMV7/WMV8 (`wmv1`, `wmv2`) are `Other`: TVs that take WMV, such as
    /// webOS, only play WMV9 (an LG OLED C3 never started a WMV8 file).
    Wmv,
    Other(String),
}

/// Dynamic range of a video stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hdr {
    Sdr,
    Hdr10,
    Hlg,
    DolbyVision,
}

/// Audio codec.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AudioCodec {
    Aac,
    Ac3,
    Eac3,
    Dts,
    DtsHd,
    TrueHd,
    Mp3,
    Opus,
    Vorbis,
    Flac,
    Pcm,
    Wma,
    Other(String),
}

/// Subtitle codec.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SubCodec {
    Srt,
    Ass,
    WebVtt,
    MovText,
    Pgs,
    VobSub,
    DvbSub,
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoStream {
    /// FFmpeg stream index in the file (`-map 0:<n>`), from mpv's `ff-index`.
    pub ff_index: Option<i64>,
    pub codec: VideoCodec,
    pub profile: Option<String>,
    pub bit_depth: u8,
    pub width: u32,
    pub height: u32,
    pub fps: Option<f64>,
    pub hdr: Hdr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioStream {
    /// mpv track id.
    pub id: i64,
    /// FFmpeg stream index in the file (`-map 0:<n>`), from mpv's `ff-index`.
    pub ff_index: Option<i64>,
    pub codec: AudioCodec,
    pub channels: u8,
    pub default: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleStream {
    /// mpv track id.
    pub id: i64,
    /// FFmpeg stream index in the file (`-map 0:<n>`), from mpv's `ff-index`.
    pub ff_index: Option<i64>,
    pub codec: SubCodec,
    pub external: bool,
    pub external_path: Option<PathBuf>,
    pub default: bool,
}

impl SubtitleStream {
    /// Text subtitles can be converted to SRT; unknown codecs count as images (burned in).
    pub fn is_text(&self) -> bool {
        matches!(self.codec, SubCodec::Srt | SubCodec::Ass | SubCodec::WebVtt | SubCodec::MovText)
    }

    /// Bitmap subtitles (PGS, VobSub, DVB) that can only be burned into the video.
    pub fn is_image(&self) -> bool {
        matches!(self.codec, SubCodec::Pgs | SubCodec::VobSub | SubCodec::DvbSub)
    }
}

/// The file as far as casting is concerned.
#[derive(Debug, Clone, PartialEq)]
pub struct CastMedia {
    pub container: Container,
    pub duration: Option<f64>,
    pub video: Option<VideoStream>,
    pub audio: Vec<AudioStream>,
    pub subtitles: Vec<SubtitleStream>,
}

impl CastMedia {
    /// Builds the description from mpv properties (`file-format`, `duration`, `track-list`,
    /// `video-params/pixelformat`, `video-params/gamma`). Pure, so it is unit-testable.
    ///
    /// `matroska,webm` is reported as [`Container::Matroska`]: mpv cannot tell the two apart.
    /// Dolby Vision is detected from the video track's `dolby-vision-profile` (mpv 0.42 `track-list`).
    pub fn from_mpv(file_format: &str, duration: Option<f64>, track_list: &MpvNode, pixel_format: Option<&str>, gamma: Option<&str>) -> CastMedia {
        let mut media = CastMedia {
            container: container_from_format(file_format),
            duration: duration.filter(|d| d.is_finite() && *d > 0.0),
            video: None,
            audio: Vec::new(),
            subtitles: Vec::new(),
        };
        for t in track_list.as_array().unwrap_or(&[]) {
            let text = |k: &str| t.get(k).and_then(MpvNode::as_str).filter(|s| !s.is_empty());
            let flag = |k: &str| t.get(k).and_then(MpvNode::as_bool).unwrap_or(false);
            let (Some(kind), Some(id)) = (text("type"), t.get("id").and_then(MpvNode::as_i64)) else { continue };
            let codec = text("codec").unwrap_or("");
            let profile = text("codec-profile");
            let ff_index = t.get("ff-index").and_then(MpvNode::as_i64);
            match kind {
                "video" if media.video.is_none() && !flag("albumart") => {
                    let hdr = if t.get("dolby-vision-profile").is_some() {
                        Hdr::DolbyVision
                    } else {
                        match gamma {
                            Some("pq") => Hdr::Hdr10,
                            Some("hlg") => Hdr::Hlg,
                            _ => Hdr::Sdr,
                        }
                    };
                    media.video = Some(VideoStream {
                        ff_index,
                        codec: video_codec(codec),
                        profile: profile.map(str::to_string),
                        // The codec profile ("Main 10", "High 10") covers files whose pixel format is not known yet.
                        bit_depth: pixel_format.map(bit_depth_from_pixel_format).unwrap_or(8).max(
                            if profile.is_some_and(|p| p.contains(" 10")) { 10 } else { 8 },
                        ),
                        width: t.get("demux-w").and_then(MpvNode::as_i64).unwrap_or(0).max(0) as u32,
                        height: t.get("demux-h").and_then(MpvNode::as_i64).unwrap_or(0).max(0) as u32,
                        fps: t.get("demux-fps").and_then(MpvNode::as_f64).filter(|f| *f > 0.0),
                        hdr,
                    });
                }
                "audio" => media.audio.push(AudioStream {
                    id,
                    ff_index,
                    codec: audio_codec(codec, profile),
                    channels: t.get("demux-channel-count").and_then(MpvNode::as_i64).unwrap_or(2).clamp(1, 255) as u8,
                    default: flag("default"),
                }),
                "sub" => media.subtitles.push(SubtitleStream {
                    id,
                    ff_index,
                    codec: sub_codec(codec),
                    external: flag("external"),
                    external_path: text("external-filename").map(PathBuf::from),
                    default: flag("default"),
                }),
                _ => {}
            }
        }
        media
    }
}

/// Maps mpv's `file-format` (comma-separated demuxer names) to a container.
pub fn container_from_format(format: &str) -> Container {
    let names: Vec<&str> = format.split(',').map(str::trim).collect();
    let has = |n: &str| names.contains(&n);
    if has("matroska") || has("mkv") {
        Container::Matroska
    } else if has("webm") {
        Container::WebM
    } else if has("mov") || has("mp4") {
        Container::Mp4
    } else if has("avi") {
        Container::Avi
    } else if has("mpegts") {
        Container::MpegTs
    } else if has("asf") {
        Container::Asf
    } else if has("mpeg") || has("mpegps") {
        Container::Mpeg
    } else if has("ogg") {
        Container::Ogg
    } else if has("flv") {
        Container::Flv
    } else if has("mp3") {
        Container::Mp3
    } else if has("flac") {
        Container::Flac
    } else if has("wav") || has("w64") {
        Container::Wav
    } else if has("aac") {
        Container::Aac
    } else {
        Container::Other(format.to_string())
    }
}

fn video_codec(name: &str) -> VideoCodec {
    match name {
        "h264" => VideoCodec::H264,
        "hevc" => VideoCodec::Hevc,
        "vp8" => VideoCodec::Vp8,
        "vp9" => VideoCodec::Vp9,
        "av1" => VideoCodec::Av1,
        "mpeg2video" | "mpeg1video" => VideoCodec::Mpeg2,
        "mpeg4" => VideoCodec::Mpeg4Part2,
        "vc1" => VideoCodec::Vc1,
        "wmv3" => VideoCodec::Wmv,
        other => VideoCodec::Other(other.to_string()),
    }
}

fn audio_codec(name: &str, profile: Option<&str>) -> AudioCodec {
    match name {
        "aac" => AudioCodec::Aac,
        "ac3" => AudioCodec::Ac3,
        "eac3" => AudioCodec::Eac3,
        "dts" if profile.is_some_and(|p| p.to_ascii_lowercase().contains("dts-hd")) => AudioCodec::DtsHd,
        "dts" => AudioCodec::Dts,
        "truehd" => AudioCodec::TrueHd,
        "mp3" => AudioCodec::Mp3,
        "opus" => AudioCodec::Opus,
        "vorbis" => AudioCodec::Vorbis,
        "flac" => AudioCodec::Flac,
        n if n.starts_with("pcm_") => AudioCodec::Pcm,
        "wmav1" | "wmav2" | "wmapro" | "wmalossless" => AudioCodec::Wma,
        other => AudioCodec::Other(other.to_string()),
    }
}

fn sub_codec(name: &str) -> SubCodec {
    match name {
        "subrip" => SubCodec::Srt,
        "ass" | "ssa" => SubCodec::Ass,
        "webvtt" => SubCodec::WebVtt,
        "mov_text" => SubCodec::MovText,
        "hdmv_pgs_subtitle" => SubCodec::Pgs,
        "dvd_subtitle" => SubCodec::VobSub,
        "dvb_subtitle" => SubCodec::DvbSub,
        other => SubCodec::Other(other.to_string()),
    }
}

/// Bit depth from an mpv/FFmpeg pixel format name (`yuv420p10`, `p010`, `nv12`); 8 when unknown.
pub fn bit_depth_from_pixel_format(fmt: &str) -> u8 {
    let fmt = fmt.strip_suffix("le").or_else(|| fmt.strip_suffix("be")).unwrap_or(fmt);
    let digits = fmt.len() - fmt.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || !fmt[..fmt.len() - digits].ends_with('p') {
        return 8;
    }
    let depth = fmt[fmt.len() - digits..].parse::<u8>().unwrap_or(8);
    if (9..=16).contains(&depth) { depth } else { 8 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(items: Vec<(&str, MpvNode)>) -> MpvNode {
        MpvNode::Map(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }
    fn s(v: &str) -> MpvNode {
        MpvNode::String(v.into())
    }

    #[test]
    fn container_names() {
        assert_eq!(container_from_format("matroska,webm"), Container::Matroska);
        assert_eq!(container_from_format("mov,mp4,m4a,3gp,3g2,mj2"), Container::Mp4);
        assert_eq!(container_from_format("mkv"), Container::Matroska);
        assert_eq!(container_from_format("mpegts"), Container::MpegTs);
        // Names mpv 0.42 reports for audio files.
        assert_eq!(container_from_format("mp3"), Container::Mp3);
        assert_eq!(container_from_format("flac"), Container::Flac);
        assert_eq!(container_from_format("ogg"), Container::Ogg);
        assert_eq!(container_from_format("wav"), Container::Wav);
        assert_eq!(container_from_format("aac"), Container::Aac);
        assert_eq!(container_from_format("aiff"), Container::Other("aiff".into()));
        assert_eq!(container_from_format("xyz"), Container::Other("xyz".into()));
    }

    #[test]
    fn only_wmv9_counts_as_wmv() {
        assert_eq!(video_codec("wmv3"), VideoCodec::Wmv);
        assert_eq!(video_codec("wmv2"), VideoCodec::Other("wmv2".into()));
        assert_eq!(video_codec("wmv1"), VideoCodec::Other("wmv1".into()));
    }

    #[test]
    fn pixel_format_bit_depth() {
        assert_eq!(bit_depth_from_pixel_format("yuv420p"), 8);
        assert_eq!(bit_depth_from_pixel_format("yuv420p10"), 10);
        assert_eq!(bit_depth_from_pixel_format("yuv420p10le"), 10);
        assert_eq!(bit_depth_from_pixel_format("p010"), 10);
        assert_eq!(bit_depth_from_pixel_format("nv12"), 8);
        assert_eq!(bit_depth_from_pixel_format("d3d11"), 8);
    }

    #[test]
    fn parses_a_track_list() {
        let list = MpvNode::Array(vec![
            map(vec![("type", s("video")), ("id", MpvNode::Int(1)), ("ff-index", MpvNode::Int(0)), ("codec", s("hevc")), ("codec-profile", s("Main 10")),
                ("demux-w", MpvNode::Int(3840)), ("demux-h", MpvNode::Int(2160)), ("demux-fps", MpvNode::Double(23.976))]),
            map(vec![("type", s("video")), ("id", MpvNode::Int(2)), ("codec", s("mjpeg")), ("albumart", MpvNode::Flag(true))]),
            map(vec![("type", s("audio")), ("id", MpvNode::Int(1)), ("codec", s("dts")), ("codec-profile", s("DTS-HD MA")),
                ("demux-channel-count", MpvNode::Int(6)), ("default", MpvNode::Flag(true))]),
            map(vec![("type", s("audio")), ("id", MpvNode::Int(2)), ("ff-index", MpvNode::Int(2)), ("codec", s("aac")), ("demux-channel-count", MpvNode::Int(2))]),
            map(vec![("type", s("sub")), ("id", MpvNode::Int(1)), ("ff-index", MpvNode::Int(3)), ("codec", s("hdmv_pgs_subtitle"))]),
            map(vec![("type", s("sub")), ("id", MpvNode::Int(2)), ("codec", s("subrip")), ("external", MpvNode::Flag(true)),
                ("external-filename", s("C:/m/movie.srt")), ("default", MpvNode::Flag(true))]),
            map(vec![("type", s("weird")), ("id", MpvNode::Int(9))]),
        ]);
        let m = CastMedia::from_mpv("matroska,webm", Some(120.0), &list, Some("yuv420p10"), Some("pq"));
        assert_eq!(m.container, Container::Matroska);
        assert_eq!(m.duration, Some(120.0));
        let v = m.video.unwrap();
        assert_eq!((v.codec, v.bit_depth, v.width, v.height, v.hdr), (VideoCodec::Hevc, 10, 3840, 2160, Hdr::Hdr10));
        assert_eq!(v.profile.as_deref(), Some("Main 10"));
        assert_eq!(m.audio.len(), 2);
        assert_eq!((m.audio[0].codec.clone(), m.audio[0].channels, m.audio[0].default), (AudioCodec::DtsHd, 6, true));
        assert_eq!(m.audio[1].codec, AudioCodec::Aac);
        assert_eq!((v.ff_index, m.audio[0].ff_index, m.audio[1].ff_index), (Some(0), None, Some(2)));
        assert_eq!((m.subtitles[0].ff_index, m.subtitles[1].ff_index), (Some(3), None));
        assert!(m.subtitles[0].is_image() && !m.subtitles[0].is_text());
        assert!(m.subtitles[1].is_text() && m.subtitles[1].external);
        assert_eq!(m.subtitles[1].external_path.as_deref(), Some(std::path::Path::new("C:/m/movie.srt")));
    }

    #[test]
    fn detects_dolby_vision_hlg_and_empty_lists() {
        let list = MpvNode::Array(vec![map(vec![("type", s("video")), ("id", MpvNode::Int(1)), ("codec", s("hevc")),
            ("dolby-vision-profile", MpvNode::Int(8))])]);
        assert_eq!(CastMedia::from_mpv("mov,mp4", None, &list, None, Some("pq")).video.unwrap().hdr, Hdr::DolbyVision);
        let list = MpvNode::Array(vec![map(vec![("type", s("video")), ("id", MpvNode::Int(1)), ("codec", s("hevc"))])]);
        assert_eq!(CastMedia::from_mpv("mov,mp4", None, &list, None, Some("hlg")).video.unwrap().hdr, Hdr::Hlg);
        let m = CastMedia::from_mpv("mp3", None, &MpvNode::None, None, None);
        assert!(m.video.is_none() && m.audio.is_empty() && m.subtitles.is_empty());
    }
}
