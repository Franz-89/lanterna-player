//! What a TV can play: from its UPnP `GetProtocolInfo` list plus a built-in per-brand table.

use std::collections::BTreeSet;

use super::media::{AudioCodec, Container, Hdr, VideoCodec};

/// Limits of one video codec on a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoCap {
    pub codec: VideoCodec,
    pub max_width: u32,
    pub max_height: u32,
    pub max_bit_depth: u8,
    pub hdr: BTreeSet<Hdr>,
}

impl VideoCap {
    fn new(
        codec: VideoCodec,
        max_width: u32,
        max_height: u32,
        max_bit_depth: u8,
        hdr: &[Hdr],
    ) -> VideoCap {
        VideoCap {
            codec,
            max_width,
            max_height,
            max_bit_depth,
            hdr: hdr.iter().copied().collect(),
        }
    }
}

/// The playback capabilities of a casting target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceProfile {
    pub containers: BTreeSet<Container>,
    pub video: Vec<VideoCap>,
    pub audio: BTreeSet<AudioCodec>,
    pub max_channels: u8,
    /// External SRT through `CaptionInfo.sec`.
    pub external_srt: bool,
    /// Text subtitles inside a directly played file are shown by the TV.
    pub embedded_text_subs: bool,
    pub hls: bool,
    /// Container used when the file is remuxed or converted (MPEG-TS for DLNA).
    pub remux_container: Container,
}

impl DeviceProfile {
    /// Conservative profile from the `Sink` list of `GetProtocolInfo`: codecs inside containers are
    /// not declared, so video is H.264 up to 1080p, 8-bit SDR, and audio is limited to the formats
    /// whose MIME type is listed (AC-3 is assumed whenever MPEG-TS is).
    pub fn from_protocol_info(sink: &str) -> DeviceProfile {
        let mut containers = BTreeSet::new();
        let mut audio = BTreeSet::new();
        for entry in sink.split(',') {
            let mut parts = entry.trim().splitn(4, ':');
            let (_, _, Some(mime), info) = (
                parts.next(),
                parts.next(),
                parts.next(),
                parts.next().unwrap_or(""),
            ) else {
                continue;
            };
            let mime = mime
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let info = info.to_ascii_uppercase();
            match mime.as_str() {
                "video/mp4" | "video/x-m4v" => {
                    containers.insert(Container::Mp4);
                }
                "video/x-matroska" => {
                    containers.insert(Container::Matroska);
                }
                "video/webm" => {
                    containers.insert(Container::WebM);
                }
                "video/mp2t" | "video/mp2ts" | "video/mts" | "video/vnd.dlna.mpeg-tts" => {
                    containers.insert(Container::MpegTs);
                }
                "video/mpeg" if info.contains("_TS_") => {
                    containers.insert(Container::MpegTs);
                }
                "video/mpeg" => {
                    containers.insert(Container::Mpeg);
                }
                "video/avi" | "video/x-msvideo" | "video/x-ms-avi" => {
                    containers.insert(Container::Avi);
                }
                "video/x-ms-wmv" | "video/x-ms-asf" => {
                    containers.insert(Container::Asf);
                }
                "video/ogg" => {
                    containers.insert(Container::Ogg);
                }
                "video/x-flv" => {
                    containers.insert(Container::Flv);
                }
                "audio/vnd.dlna.adts" | "audio/aac" | "audio/x-aac" => {
                    audio.insert(AudioCodec::Aac);
                    containers.insert(Container::Aac);
                }
                "audio/mp4" | "audio/x-m4a" => {
                    audio.insert(AudioCodec::Aac);
                    containers.insert(Container::Mp4);
                }
                "audio/mpeg" | "audio/mp3" | "audio/mpeg3" => {
                    audio.insert(AudioCodec::Mp3);
                    containers.insert(Container::Mp3);
                }
                "audio/flac" | "audio/x-flac" => {
                    audio.insert(AudioCodec::Flac);
                    containers.insert(Container::Flac);
                }
                "audio/x-ogg" | "audio/ogg" => {
                    audio.insert(AudioCodec::Vorbis);
                    containers.insert(Container::Ogg);
                }
                "audio/opus" => {
                    audio.insert(AudioCodec::Opus);
                }
                "audio/ac3" | "audio/x-ac3" => {
                    audio.insert(AudioCodec::Ac3);
                }
                "audio/eac3" | "audio/x-eac3" => {
                    audio.insert(AudioCodec::Eac3);
                }
                "audio/wav" | "audio/x-wav" | "audio/l16" => {
                    audio.insert(AudioCodec::Pcm);
                    containers.insert(Container::Wav);
                }
                "audio/x-ms-wma" | "audio/wma" => {
                    audio.insert(AudioCodec::Wma);
                    containers.insert(Container::Asf);
                }
                _ => {}
            }
        }
        if containers.contains(&Container::MpegTs) {
            audio.insert(AudioCodec::Ac3);
        }
        let video = if containers.is_empty() {
            Vec::new()
        } else {
            vec![VideoCap::new(VideoCodec::H264, 1920, 1080, 8, &[Hdr::Sdr])]
        };
        let max_channels = if audio.contains(&AudioCodec::Ac3) {
            6
        } else {
            2
        };
        DeviceProfile {
            containers,
            video,
            audio,
            max_channels,
            external_srt: true,
            embedded_text_subs: false,
            hls: false,
            remux_container: Container::MpegTs,
        }
    }

    /// Profile for a device identified by its UPnP description and `Server` header: the built-in
    /// table when the model is known, otherwise [`DeviceProfile::from_protocol_info`].
    pub fn for_model(
        manufacturer: &str,
        model_name: &str,
        model_description: &str,
        server_header: &str,
        sink: &str,
    ) -> DeviceProfile {
        let generic = DeviceProfile::from_protocol_info(sink);
        let webos = |s: &str| s.to_ascii_lowercase().contains("webos");
        if manufacturer
            .trim()
            .to_ascii_lowercase()
            .starts_with("lg electronics")
            && (webos(model_description) || webos(server_header))
        {
            return lg_webos(model_name);
        }
        generic
    }

    /// The capability entry for a video codec.
    pub fn video_cap(&self, codec: &VideoCodec) -> Option<&VideoCap> {
        self.video.iter().find(|c| &c.codec == codec)
    }
}

/// Model year of an LG webOS TV from its model name, when the pattern is recognised
/// (`OLED55C31LA`: series letter `C`, then the year digit `3` for 2023; `X` is 2020, `9` is 2019).
pub fn lg_model_year(model_name: &str) -> Option<u16> {
    let name = model_name.trim().to_ascii_uppercase();
    let rest = name.strip_prefix("OLED")?;
    let mut chars = rest
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .chars();
    if !chars.next()?.is_ascii_alphabetic() {
        return None;
    }
    match chars.next()? {
        'X' => Some(2020),
        d @ '1'..='9' => Some(match d.to_digit(10)? {
            9 => 2019,
            d => 2020 + d as u16,
        }),
        _ => None,
    }
}

/// LG webOS, 2023 OLED/QNED table. Only H.264 MP4, H.264 + DTS 5.1 MKV and HEVC 10-bit HDR10 4K MP4
/// plus external SRT were verified on an OLED55C31LA on 2026-12-17; the rest comes from LG's spec
/// sheets and must be verified. LG 2020 and 2021 models lack DTS, dropped when the year is known.
fn lg_webos(model_name: &str) -> DeviceProfile {
    use Hdr::*;
    let mut audio: BTreeSet<AudioCodec> = [
        AudioCodec::Aac,
        AudioCodec::Ac3,
        AudioCodec::Eac3,
        AudioCodec::Dts,
        AudioCodec::Mp3,
        AudioCodec::Flac,
        AudioCodec::Pcm,
        AudioCodec::Wma,
        AudioCodec::Vorbis,
    ]
    .into_iter()
    .collect();
    if matches!(lg_model_year(model_name), Some(2020 | 2021)) {
        audio.remove(&AudioCodec::Dts);
    }
    DeviceProfile {
        containers: [
            Container::Mp4,
            Container::Matroska,
            Container::WebM,
            Container::MpegTs,
            Container::Avi,
            Container::Asf,
            Container::Mpeg,
            Container::Mp3,
            Container::Flac,
            Container::Wav,
            Container::Aac,
            Container::Ogg,
        ]
        .into_iter()
        .collect(),
        video: vec![
            VideoCap::new(VideoCodec::H264, 4096, 2304, 8, &[Sdr]),
            VideoCap::new(
                VideoCodec::Hevc,
                3840,
                2160,
                10,
                &[Sdr, Hdr10, Hlg, DolbyVision],
            ),
            VideoCap::new(VideoCodec::Vp9, 3840, 2160, 10, &[Sdr, Hdr10]),
            VideoCap::new(VideoCodec::Av1, 3840, 2160, 10, &[Sdr, Hdr10]),
            VideoCap::new(VideoCodec::Mpeg2, 1920, 1080, 8, &[Sdr]),
            VideoCap::new(VideoCodec::Mpeg4Part2, 1920, 1080, 8, &[Sdr]),
            VideoCap::new(VideoCodec::Vc1, 1920, 1080, 8, &[Sdr]),
            VideoCap::new(VideoCodec::Wmv, 1920, 1080, 8, &[Sdr]),
        ],
        audio,
        max_channels: 6,
        external_srt: true,
        // The LG webos player shows no subtitle track from the container (checked on an OLED C3): text
        // tracks go out as a sidecar SRT instead.
        embedded_text_subs: false,
        hls: false,
        remux_container: Container::MpegTs,
    }
}

#[cfg(test)]
pub(crate) mod tests;
