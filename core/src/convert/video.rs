//! Videos: what becomes of each stream, copied or encoded.

use super::audio::sound_args;
use super::plan::{Lane, Loss, Plan, Skip, Task, Work};
use super::read::MediaFacts;
use super::{Capabilities, Choice, Format, Quality, Refusal};
use crate::cast::media::{
    AudioCodec, CastMedia, Container, Hdr, SubCodec, VideoCodec, VideoStream,
};
use crate::media::encoders::{EncoderCaps, HwEncoder, OutVideo};

#[cfg(test)]
mod tests;

// Its arguments are not asked for yet.
#[allow(dead_code)]
mod quality;

use quality::Encoder;

/// Extensions of the originals of 360° cameras, which hold two lenses side by side or apart.
const CAMERA_360: [&str; 2] = ["insv", "osv"];
/// The widest or tallest H.264 that common players take.
const H264_MOST: u32 = 4096;
const HEVC_MOST: u32 = 8192;
/// The PCM that QuickTime and Matroska hold as it is.
const PCM: [&str; 9] = [
    "pcm_u8",
    "pcm_s16le",
    "pcm_s16be",
    "pcm_s24le",
    "pcm_s24be",
    "pcm_s32le",
    "pcm_s32be",
    "pcm_f32le",
    "pcm_f32be",
];
/// PCM of discs, which no file we write holds.
const DISC_PCM: [&str; 2] = ["pcm_bluray", "pcm_dvd"];
/// Whether VideoToolbox takes a level of quality, which it does only on Apple silicon. An Intel Mac
/// encodes on the processor.
const VIDEO_TOOLBOX_QUALITY: bool = !cfg!(all(target_os = "macos", target_arch = "x86_64"));
/// Pictures a second when the file does not say.
const USUAL_FPS: f64 = 30.0;

/// What becomes of each stream of a video. Attachments, chapters and tags need no decision here: the
/// first are kept in Matroska only, the others everywhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VideoPlan {
    /// `None` for a file of a video that holds only sound.
    pub video: Option<VideoAction>,
    /// Every sound track, in the order of the file.
    pub audio: Vec<AudioAction>,
    /// The subtitles that are kept, in the order of the file.
    pub subtitles: Vec<SubtitleAction>,
    /// What `-map` takes the cover out of the file with, when it is kept.
    pub cover: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VideoAction {
    Copy { stream: i64 },
    Encode(VideoEncode),
}

/// The picture encoded again, and what the encoder is to be told of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VideoEncode {
    pub stream: i64,
    pub encoder: Encoder,
    /// What a hardware encoder is asked for; SVT-AV1 makes AV1 whatever this says.
    pub codec: OutVideo,
    pub ten_bit: bool,
    pub quality: Quality,
    /// Bits a second of the source's picture, which caps the new one.
    pub source_bitrate: Option<u64>,
    pub pixels_per_second: u64,
    /// The size as the file holds the picture, before it is turned, with an odd side cut by one.
    pub width: u32,
    pub height: u32,
    /// Degrees clockwise to turn the pixels by.
    pub rotation: u16,
    pub deinterlace: bool,
    /// The range of the source, which the new picture keeps.
    pub hdr: Hdr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AudioAction {
    Copy {
        stream: i64,
    },
    /// `args` as [`sound_args`] gives them: add `:<n>` to each name for the n-th track.
    Encode {
        stream: i64,
        args: Vec<std::ffi::OsString>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SubtitleAction {
    pub stream: i64,
    pub to: SubtitleTo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubtitleTo {
    Copy,
    Srt,
    MovText,
    WebVtt,
}

/// The plan of a video in the video format of `choice`.
#[cfg_attr(not(test), expect(dead_code))]
pub(crate) fn plan_video(
    facts: &MediaFacts,
    choice: Choice,
    caps: &Capabilities,
    encoders: &EncoderCaps,
) -> Plan {
    plan_on(facts, choice, caps, encoders, VIDEO_TOOLBOX_QUALITY)
}

fn plan_on(
    facts: &MediaFacts,
    choice: Choice,
    caps: &Capabilities,
    encoders: &EncoderCaps,
    video_toolbox: bool,
) -> Plan {
    let format = choice.format;
    let extension = facts.video_facts.extension.as_str();
    if CAMERA_360.contains(&extension) {
        return Plan::Refuse(Refusal::Camera360);
    }
    let not_offered = Plan::Refuse(Refusal::NotOffered(format));
    let muxer = match format {
        Format::Mp4 => "mp4",
        Format::Mkv => "matroska",
        Format::Mov => "mov",
        Format::WebM => "webm",
        Format::Gif => "gif",
        _ => return not_offered,
    };
    if !caps.muxers.contains(muxer) {
        return not_offered;
    }

    let video = match &facts.media.video {
        None if format == Format::Gif => return not_offered,
        None => None,
        Some(picture) => {
            let Some(stream) = picture.ff_index else {
                return Plan::Refuse(Refusal::Unreadable("no stream number".into()));
            };
            if choice.quality == Quality::High && copies_video(format, &picture.codec) {
                Some(VideoAction::Copy { stream })
            } else {
                let has_base = facts.video_facts.dolby_vision.is_none_or(|d| d.has_base);
                if !has_base {
                    return Plan::Refuse(Refusal::DolbyVisionOnly);
                }
                if format == Format::Gif {
                    return match picture.hdr {
                        Hdr::Sdr => not_offered,
                        _ => Plan::Refuse(Refusal::Hdr),
                    };
                }
                let machine = Machine {
                    caps,
                    encoders,
                    video_toolbox,
                };
                match machine.encoder(picture, format) {
                    Ok(chosen) => Some(VideoAction::Encode(encode(
                        facts,
                        picture,
                        stream,
                        chosen,
                        choice.quality,
                    ))),
                    Err(refusal) => return Plan::Refuse(refusal),
                }
            }
        }
    };

    let mut lost = Vec::new();
    if facts.video_facts.other_videos > 0 {
        lost.push(Loss::OtherVideos);
    }
    if matches!(video, Some(VideoAction::Encode(_))) && facts.video_facts.dolby_vision.is_some() {
        lost.push(Loss::DolbyVision);
    }
    let Some(sound) = sound(facts, choice, caps) else {
        return not_offered;
    };
    lost.extend(sound.lost);
    let subtitles = subtitles(&facts.media, format, &mut lost);
    // Fonts are what gives subtitles their style, and only Matroska holds them.
    if format != Format::Mkv && facts.video_facts.attachments > 0 {
        lost.push(Loss::SubtitleStyle);
    }
    let cover = facts.cover.as_ref().and_then(|cover| {
        let kept = match format {
            Format::Mkv => true,
            Format::Mp4 => matches!(cover.codec.as_str(), "mjpeg" | "png"),
            _ => false,
        };
        cover.stream.clone().filter(|_| kept)
    });
    if facts.cover.is_some() && cover.is_none() {
        lost.push(Loss::Cover);
    }
    let mut said = Vec::new();
    lost.retain(|loss| {
        let new = !said.contains(loss);
        said.push(*loss);
        new
    });

    let encoded_video = matches!(video, Some(VideoAction::Encode(_)));
    let untouched = !encoded_video
        && sound
            .actions
            .iter()
            .all(|action| matches!(action, AudioAction::Copy { .. }));
    if untouched && choice.quality == Quality::High && is_already(facts, format) {
        return Plan::Skip(Skip::SameFormat);
    }

    let lane = match &video {
        Some(VideoAction::Encode(encode)) if encode.encoder == Encoder::SvtAv1 => Lane::Processor,
        Some(VideoAction::Encode(_)) => Lane::Hardware,
        _ => Lane::Copy,
    };
    // Every encoder works to a level of quality, so the size of an encoded video is guessed to be
    // that of the source. Else it is what is copied: the source, with the sound that is replaced.
    let bytes = if encoded_video || untouched {
        Some(facts.bytes)
    } else {
        facts.media.duration.map(|seconds| {
            // A cast from `f64` stops at the ends instead of wrapping.
            let of = |bits: u64| (bits as f64 * seconds / 8.0) as u64;
            facts
                .bytes
                .saturating_sub(of(sound.replaced))
                .saturating_add(of(sound.added))
        })
    };
    Plan::Work(Work {
        lane,
        lost,
        seconds: facts.media.duration,
        bytes,
        task: Task::Video(VideoPlan {
            video,
            audio: sound.actions,
            subtitles,
            cover,
        }),
    })
}

/// The codecs a video is copied in, at High: what the format holds and common devices play.
fn copies_video(format: Format, codec: &VideoCodec) -> bool {
    use VideoCodec::*;
    match format {
        Format::Mp4 => matches!(codec, H264 | Hevc | Av1),
        Format::Mov => match codec {
            H264 | Hevc => true,
            Other(name) => name == "prores",
            _ => false,
        },
        Format::Mkv => true,
        Format::WebM => matches!(codec, Vp8 | Vp9 | Av1),
        _ => false,
    }
}

/// The same for a sound track, `name` being that of its decoder.
fn copies_audio(format: Format, codec: &AudioCodec, name: &str) -> bool {
    use AudioCodec::*;
    let pcm = *codec == Pcm && PCM.contains(&name);
    match format {
        Format::Mp4 => matches!(codec, Aac | Mp3 | Ac3 | Eac3),
        Format::Mov => match codec {
            Aac | Ac3 => true,
            Other(other) => other == "alac",
            _ => pcm,
        },
        Format::Mkv => !DISC_PCM.contains(&name),
        Format::WebM => matches!(codec, Opus | Vorbis),
        _ => false,
    }
}

/// An encoder and what it is asked to make.
struct Chosen {
    encoder: Encoder,
    codec: OutVideo,
    ten_bit: bool,
}

/// What this computer and its `ffmpeg` can encode with.
struct Machine<'a> {
    caps: &'a Capabilities,
    encoders: &'a EncoderCaps,
    video_toolbox: bool,
}

impl Machine<'_> {
    /// What encodes `picture` for `format`: for WebM always SVT-AV1; for HDR, HEVC of 10 bits
    /// by hardware; else H.264 by hardware, or HEVC where that cannot take the picture. SVT-AV1
    /// stands in for hardware in MP4 and MKV.
    fn encoder(&self, picture: &VideoStream, format: Format) -> Result<Chosen, Refusal> {
        let hdr = picture.hdr != Hdr::Sdr;
        let deep = picture.bit_depth > 8;
        let hardware = |codec, ten_bit| {
            self.hardware(codec, ten_bit, picture.width, picture.height)
                .map(|encoder| Chosen {
                    encoder: Encoder::Hardware(encoder),
                    codec,
                    ten_bit,
                })
        };
        let found = match format {
            Format::WebM => None,
            _ if hdr => hardware(OutVideo::Hevc, true),
            _ => hardware(OutVideo::H264, false)
                .or_else(|| deep.then(|| hardware(OutVideo::Hevc, true)).flatten())
                .or_else(|| hardware(OutVideo::Hevc, false)),
        };
        if let Some(chosen) = found {
            return Ok(chosen);
        }
        let svt = format != Format::Mov && self.caps.encoders.contains("libsvtav1");
        if !svt {
            return Err(if hdr {
                Refusal::Hdr
            } else {
                Refusal::NeedsHardware
            });
        }
        Ok(Chosen {
            encoder: Encoder::SvtAv1,
            codec: OutVideo::H264,
            ten_bit: format != Format::WebM || hdr || deep,
        })
    }

    /// The preferred hardware encoder that works here and takes a picture of this size.
    fn hardware(
        &self,
        codec: OutVideo,
        ten_bit: bool,
        width: u32,
        height: u32,
    ) -> Option<HwEncoder> {
        let most = match codec {
            OutVideo::H264 => H264_MOST,
            OutVideo::Hevc => HEVC_MOST,
        };
        if width.max(height) > most {
            return None;
        }
        // A size nothing says is left for the encoder to judge.
        let small = match width.min(height) {
            0 => u32::MAX,
            small => small,
        };
        HwEncoder::PREFERRED.into_iter().find(|&encoder| {
            let support = self.encoders.support(encoder);
            let works = match codec {
                OutVideo::H264 => support.h264,
                OutVideo::Hevc => support.hevc && (!ten_bit || support.hevc_10bit),
            };
            works
                && match encoder {
                    // Its HEVC does not return from a picture 128 wide.
                    HwEncoder::Amf => small >= if codec == OutVideo::H264 { 128 } else { 144 },
                    HwEncoder::Nvenc => small >= 145,
                    HwEncoder::Vaapi => small >= 128,
                    // Its HEVC hardly follows the quality asked for, and takes no 10 bits.
                    HwEncoder::MediaFoundation => {
                        codec == OutVideo::H264 && !ten_bit && small >= 64
                    }
                    HwEncoder::VideoToolbox => self.video_toolbox && small >= 128,
                    HwEncoder::Libx264 | HwEncoder::OpenH264 => false,
                }
        })
    }
}

fn encode(
    facts: &MediaFacts,
    picture: &VideoStream,
    stream: i64,
    chosen: Chosen,
    quality: Quality,
) -> VideoEncode {
    let pixels = u64::from(picture.width) * u64::from(picture.height);
    // 4:2:0 takes even sides only.
    let even = |side: u32| side & !1;
    VideoEncode {
        stream,
        encoder: chosen.encoder,
        codec: chosen.codec,
        ten_bit: chosen.ten_bit,
        quality,
        source_bitrate: facts.video_facts.bitrate,
        pixels_per_second: (pixels as f64 * picture.fps.unwrap_or(USUAL_FPS)).round() as u64,
        width: even(picture.width),
        height: even(picture.height),
        rotation: facts.video_facts.rotation,
        deinterlace: facts.video_facts.interlaced,
        hdr: picture.hdr,
    }
}

/// What becomes of the sound of a video.
struct Sounds {
    actions: Vec<AudioAction>,
    lost: Vec<Loss>,
    /// Bits a second of the tracks encoded again, as they were and as they will be.
    replaced: u64,
    added: u64,
}

/// `None` when a track needs an encoder the build has not.
fn sound(facts: &MediaFacts, choice: Choice, caps: &Capabilities) -> Option<Sounds> {
    let mut sounds = Sounds {
        actions: Vec::new(),
        lost: Vec::new(),
        replaced: 0,
        added: 0,
    };
    for (track, stream) in facts.audio.iter().zip(&facts.media.audio) {
        let at = track.ff_index;
        if choice.quality == Quality::High
            && copies_audio(choice.format, &stream.codec, &track.codec_name)
        {
            sounds.actions.push(AudioAction::Copy { stream: at });
            continue;
        }
        let sound = sound_args(track, &stream.codec, stream.channels, choice, choice.format);
        if sound.copied {
            sounds.actions.push(AudioAction::Copy { stream: at });
            continue;
        }
        let encoder = if choice.format == Format::WebM {
            "libopus"
        } else {
            "aac"
        };
        if !caps.encoders.contains(encoder) {
            return None;
        }
        sounds.replaced += track.bitrate.unwrap_or(0);
        sounds.added += sound.bits_per_second;
        sounds.lost.extend(sound.lost);
        sounds.actions.push(AudioAction::Encode {
            stream: at,
            args: sound.args,
        });
    }
    Some(sounds)
}

/// The subtitles `format` keeps, naming in `lost` what it cannot.
fn subtitles(media: &CastMedia, format: Format, lost: &mut Vec<Loss>) -> Vec<SubtitleAction> {
    let mut kept = Vec::new();
    for subtitle in &media.subtitles {
        let Some(stream) = subtitle.ff_index.filter(|_| !subtitle.external) else {
            continue;
        };
        let codec = &subtitle.codec;
        let to = match format {
            // Matroska has no place for the text of MP4.
            Format::Mkv if *codec == SubCodec::MovText => SubtitleTo::Srt,
            Format::Mkv => SubtitleTo::Copy,
            _ if !subtitle.is_text() => {
                lost.push(Loss::PictureSubtitles);
                continue;
            }
            Format::WebM if *codec == SubCodec::WebVtt => SubtitleTo::Copy,
            Format::WebM => SubtitleTo::WebVtt,
            _ if *codec == SubCodec::MovText => SubtitleTo::Copy,
            _ => SubtitleTo::MovText,
        };
        if format != Format::Mkv && *codec == SubCodec::Ass {
            lost.push(Loss::SubtitleStyle);
        }
        kept.push(SubtitleAction { stream, to });
    }
    kept
}

/// Whether the file is of `format` already, by its name and its container.
fn is_already(facts: &MediaFacts, format: Format) -> bool {
    let extension = facts.video_facts.extension.as_str();
    let container = &facts.media.container;
    let matroska = matches!(container, Container::Matroska | Container::WebM);
    match format {
        Format::Mp4 => matches!(extension, "mp4" | "m4v") && *container == Container::Mp4,
        Format::Mov => matches!(extension, "mov" | "qt") && *container == Container::Mp4,
        Format::Mkv => extension == "mkv" && matroska,
        Format::WebM => extension == "webm" && matroska,
        _ => false,
    }
}
