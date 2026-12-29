//! Videos: what becomes of each stream, copied or encoded.

use super::audio::{UNHELD, is_alac, loses_tags, no_decoder, sound_args};
use super::cover::{self, Picture};
use super::plan::{Lane, Loss, Plan, Skip, Task, Work};
use super::read::{Camera, Colour, Cover, DolbyVision, MediaFacts, is_lossless};
use super::{Capabilities, Choice, Format, Kind, Quality, Refusal, Size};
use crate::cast::media::{AudioCodec, Container, Hdr, VideoCodec, VideoStream};
use crate::common::util::stretched;
use crate::media::encoders::{EncoderCaps, HwEncoder, OutVideo};

pub(super) mod args;
pub(super) mod gif;
pub(super) mod memory;
mod subtitles;
#[cfg(test)]
mod tests;
pub(super) mod tonemap;
pub(super) mod unrolling;

pub(super) mod quality;

use memory::Threads;
use quality::Encoder;
pub(crate) use subtitles::SubtitleAction;
#[cfg(test)]
use subtitles::SubtitleTo;
use subtitles::subtitles;
use unrolling::Unroll;

/// Extensions of the originals of 360° cameras, which hold two lenses side by side or apart.
const CAMERA_360: [&str; 3] = ["insv", "osv", "360"];
/// The widest or tallest H.264 that common players take.
const H264_MOST: u32 = 4096;
const HEVC_MOST: u32 = 8192;
/// The PCM that QuickTime holds as it is.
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
/// What the muxer of Matroska takes beside [`PCM`].
const MATROSKA_PCM: [&str; 3] = ["pcm_f64le", "pcm_alaw", "pcm_mulaw"];
/// PCM of [`PCM`] that it does not take.
const NOT_IN_MATROSKA: [&str; 2] = ["pcm_f32be", "pcm_f64be"];
/// The most pictures a second SVT-AV1 takes, and that count for the floor of the cap: more is mostly a
/// mistake of the file.
pub(super) const MOST_FPS: f64 = 240.0;
/// From this average on `ffmpeg` may take the units of uneven times for the pictures a second, which are
/// more than SVT-AV1 takes; below it goes by the average.
const TOLD_FROM: f64 = 70.0;
/// Whether VideoToolbox takes a level of quality, which it does only on Apple silicon. An Intel Mac
/// encodes on the processor.
const VIDEO_TOOLBOX_QUALITY: bool = !cfg!(all(target_os = "macos", target_arch = "x86_64"));
/// Pictures a second when the file does not say.
const USUAL_FPS: f64 = 30.0;

/// What becomes of each stream of a video. Attachments, chapters and tags need no decision here: the
/// first are kept in Matroska only, the others wherever the format has a place.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct VideoPlan {
    /// What is written, which the name of the temporary file does not say.
    pub format: Format,
    /// The container of the source: some need help to be copied (AVI says no times).
    pub source: Container,
    /// The new file is to say its picture is a sphere: the muxer of MP4 writes that only with
    /// `-strict unofficial`.
    pub spherical: bool,
    /// `None` for a file of a video that holds only sound.
    pub video: Option<VideoAction>,
    /// Every sound track, in the order of the file.
    pub audio: Vec<AudioAction>,
    /// The subtitles that are kept, in the order of the file.
    pub subtitles: Vec<SubtitleAction>,
    /// The stream numbers of the data tracks that are kept.
    pub data: Vec<i64>,
    /// The pictures attached beside the cover, which only Matroska takes.
    pub more_pictures: Vec<Picture>,
    /// The cover, when it is kept: Matroska takes it as an attachment, the others as a stream.
    pub cover: Option<Picture>,
    /// The picture is made of the two lenses of a 360° camera, by runs of their own.
    pub unroll: Option<Unroll>,
    /// The decoder of the card is left alone, as it has hung.
    pub spares_decoder: bool,
    /// What is done when the muxer refuses this plan: encoding what it copies, and after that, or
    /// where there is nothing to encode, leaving out the data tracks; `None` where neither changes it.
    pub retry: Option<Box<Work>>,
    /// For a picture the graphics card encodes, the same file made without it, or why it cannot be.
    pub without_card: Option<Box<Result<Work, Refusal>>>,
}

impl VideoPlan {
    /// Whether the picture and every sound track go as they are.
    pub(super) fn copies_all(&self) -> bool {
        self.encoded().is_none()
            && self
                .audio
                .iter()
                .all(|action| matches!(action, AudioAction::Copy { .. }))
    }

    /// The picture that is encoded again, when one is.
    pub(super) fn encoded(&self) -> Option<&VideoEncode> {
        match &self.video {
            Some(VideoAction::Encode(encode)) => Some(encode),
            _ => None,
        }
    }

    /// Leaves the decoder of the card alone, here and in what takes the place of this plan.
    pub(super) fn spare_the_decoder(&mut self) {
        self.spares_decoder = true;
        if let Some(retry) = &mut self.retry
            && let Task::Video(plan) = &mut retry.task
        {
            plan.spare_the_decoder();
        }
    }

    /// Whether SVT-AV1 stands in for the graphics card, as it does in every format but WebM.
    pub(super) fn stands_in(&self) -> bool {
        self.format != Format::WebM
            && self
                .encoded()
                .is_some_and(|encode| encode.encoder == Encoder::SvtAv1)
    }
}

/// Which pictures have their two fields made into one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Deinterlace {
    No,
    /// Those that say to be interlaced.
    Marked,
    Every,
}

impl Deinterlace {
    /// Every one where the first is interlaced. A recording that starts progressive may become so,
    /// but not in every codec, and one that is turned is of a phone.
    fn of(facts: &MediaFacts, codec: &VideoCodec) -> Deinterlace {
        use VideoCodec::*;
        let may_be = match codec {
            Mpeg2 | H264 | Vc1 => true,
            Other(name) => name == "dvvideo",
            _ => false,
        };
        if facts.video_facts.interlaced {
            Deinterlace::Every
        } else if may_be && facts.video_facts.rotation == 0 {
            Deinterlace::Marked
        } else {
            Deinterlace::No
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VideoAction {
    Copy {
        stream: i64,
        codec: VideoCodec,
        dolby_vision: Option<DolbyVision>,
    },
    Encode(VideoEncode),
}

/// The picture encoded again, and what the encoder is to be told of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VideoEncode {
    pub stream: i64,
    pub source_codec: VideoCodec,
    pub encoder: Encoder,
    /// Of SVT-AV1 only.
    pub threads: Option<Threads>,
    /// Where it is not to be told what `ffmpeg` takes for the pictures a second.
    pub told: Option<Told>,
    /// What a hardware encoder is asked for; SVT-AV1 makes AV1 whatever this says.
    pub codec: OutVideo,
    pub ten_bit: bool,
    pub quality: Quality,
    /// Bits a second of the source's picture, which caps the new one: of a picture made smaller,
    /// those [`VideoEncode::of_area`] leaves of them.
    pub source_bitrate: Option<u64>,
    pub pixels_per_second: u64,
    /// The size encoded, as the file holds the picture, before it is turned. Both are even and
    /// neither is 0.
    pub width: u32,
    pub height: u32,
    /// The size decoded: that of the source, with an odd side cut by one.
    pub decoded: (u32, u32),
    /// How the decoded picture is made smaller, when it is.
    pub scale: Option<Scale>,
    /// Degrees clockwise to turn the pixels by.
    pub rotation: u16,
    pub deinterlace: Deinterlace,
    /// The range the new picture keeps: that of the source, or of the base under Dolby Vision.
    pub hdr: Hdr,
    /// What the new picture is to say of its colours.
    pub colour: Colour,
}

/// The pictures a second an encoder is told, and those there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Told {
    pub fps: u32,
    pub real: u32,
}

impl VideoEncode {
    /// The bits a second of the source in the seconds of the encoder, which spreads a cap over the
    /// pictures it is told: of fewer than there are each would get more, and of more each less.
    pub(super) fn told_bitrate(&self) -> Option<u64> {
        let rate = self.source_bitrate?;
        Some(match self.told {
            Some(told) if told.fps != told.real => {
                (u128::from(rate) * u128::from(told.fps) / u128::from(told.real)) as u64
            }
            _ => rate,
        })
    }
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

impl VideoEncode {
    /// Whether reading the source is the work of a large picture.
    pub(super) fn above_1080p(&self) -> bool {
        above_1080p(self.decoded)
    }

    /// The part of `value`, a number of bits or bytes of the source, that the smaller picture
    /// is given: as the area to the power of 3/4, since each of fewer pixels needs more bits to
    /// look as good.
    fn of_area(&self, value: u64) -> u64 {
        if self.scale.is_none() {
            return value;
        }
        let area = |(width, height): (u32, u32)| f64::from(width) * f64::from(height);
        let share = area((self.width, self.height)) / area(self.decoded);
        // A side raised to 2 may make a sliver larger than it was.
        let share = share.min(1.0);
        // Square roots, which every computer rounds alike.
        (value as f64 * (share * share.sqrt()).sqrt()).round() as u64
    }
}

/// Whether a picture of this width and height has more pixels than 1080p.
fn above_1080p((width, height): (u32, u32)) -> bool {
    // 1088 lines are how some files hold 1080.
    u64::from(width) * u64::from(height) > 1920 * 1088
}

/// Dolby Vision with no picture of normal or HDR colours under it, which only a copy keeps.
fn no_base(dolby: Option<DolbyVision>) -> bool {
    dolby.is_some_and(|d| !d.has_base)
}

/// The plan of a video in the video format of `choice`.
pub(crate) fn plan_video(
    facts: &MediaFacts,
    choice: Choice,
    caps: &Capabilities,
    encoders: &EncoderCaps,
) -> Plan {
    match choice.format {
        Format::Gif => gif::plan(facts, choice.size_for(Kind::Video), caps),
        _ if facts.video_facts.camera.is_some() => {
            plan_camera(facts, choice, caps, encoders, VIDEO_TOOLBOX_QUALITY)
        }
        _ if stays(facts, choice, caps, encoders) => Plan::Skip(Skip::SameFormat),
        _ => plan_on(facts, choice, caps, encoders, VIDEO_TOOLBOX_QUALITY),
    }
}

/// The plan of an original of a 360° camera: that of the sphere made of its lenses.
fn plan_camera(
    facts: &MediaFacts,
    choice: Choice,
    caps: &Capabilities,
    encoders: &EncoderCaps,
    video_toolbox: bool,
) -> Plan {
    match &facts.video_facts.camera {
        Some(Camera::OneLens) => Plan::Refuse(Refusal::MissingLens),
        Some(Camera::Unfit) => Plan::Refuse(Refusal::Unreadable(
            "the two lens pictures do not fit together".into(),
        )),
        Some(Camera::Lenses(lenses)) => {
            let sphere = unrolling::unrolled(facts, lenses);
            plan_on(&sphere, choice, caps, encoders, video_toolbox)
        }
        None => plan_on(facts, choice, caps, encoders, video_toolbox),
    }
}

/// Whether only the tracks shown in several parts, which are copied into no other file, keep a file of
/// the format asked for from being skipped as it is.
fn stays(facts: &MediaFacts, choice: Choice, caps: &Capabilities, encoders: &EncoderCaps) -> bool {
    if facts.video_facts.in_parts.is_empty() {
        return false;
    }
    let mut whole = facts.clone();
    whole.video_facts.in_parts.clear();
    plan_on(&whole, choice, caps, encoders, VIDEO_TOOLBOX_QUALITY) == Plan::Skip(Skip::SameFormat)
}

fn plan_on(
    facts: &MediaFacts,
    choice: Choice,
    caps: &Capabilities,
    encoders: &EncoderCaps,
    video_toolbox: bool,
) -> Plan {
    let asked = Asked {
        facts,
        choice,
        caps,
        video_toolbox,
    };
    with_other_ways(&asked, encoders, Keep::ALL)
}

/// What a plan is made from, whichever way the file is made.
struct Asked<'a> {
    facts: &'a MediaFacts,
    choice: Choice,
    caps: &'a Capabilities,
    video_toolbox: bool,
}

/// What a plan may leave as it is.
#[derive(Clone, Copy)]
struct Keep {
    /// Streams are copied where the format takes them.
    copies: bool,
    /// Data tracks are kept where the format takes them.
    data: bool,
}

impl Keep {
    const ALL: Keep = Keep {
        copies: true,
        data: true,
    };
}

/// The plan, with the ones that take its place when the muxer refuses it or the card fails.
fn with_other_ways(asked: &Asked, encoders: &EncoderCaps, keep: Keep) -> Plan {
    let mut plan = plan_streams(asked, encoders, keep);
    let Plan::Work(work) = &mut plan else {
        return plan;
    };
    let Task::Video(video) = &mut work.task else {
        return plan;
    };
    let another = |encoders, keep| match with_other_ways(asked, encoders, keep) {
        Plan::Work(work) => Some(Box::new(work)),
        _ => None,
    };
    // Every stream is encoded first, unless what that takes is not known, then the data tracks are
    // left out: they too may be what a muxer refuses.
    let encoded = keep.copies && copies_any(video) && !asked.facts.video_facts.unseen;
    video.retry = encoded
        .then(|| {
            let keep = Keep {
                copies: false,
                ..keep
            };
            another(encoders, keep)
        })
        .flatten()
        .or_else(|| {
            let keep = Keep {
                data: false,
                ..keep
            };
            (!video.data.is_empty())
                .then(|| another(encoders, keep))
                .flatten()
        });
    if work.lane == Lane::Hardware {
        video.without_card = match with_other_ways(asked, &EncoderCaps::default(), keep) {
            Plan::Work(work) => Some(Box::new(Ok(work))),
            Plan::Refuse(refusal) => Some(Box::new(Err(refusal))),
            Plan::Skip(_) => None,
        };
    }
    plan
}

fn copies_any(plan: &VideoPlan) -> bool {
    matches!(plan.video, Some(VideoAction::Copy { .. }))
        || plan
            .audio
            .iter()
            .any(|action| matches!(action, AudioAction::Copy { .. }))
}

/// The plan itself. Without copies, the picture and every sound track are encoded.
fn plan_streams(asked: &Asked, encoders: &EncoderCaps, keep: Keep) -> Plan {
    let &Asked {
        facts,
        choice,
        caps,
        video_toolbox,
    } = asked;
    let copy = keep.copies;
    let format = choice.format;
    let extension = facts.video_facts.extension.as_str();
    let camera = match &facts.video_facts.camera {
        Some(Camera::Lenses(lenses)) => Some(lenses),
        _ => None,
    };
    if camera.is_none() && CAMERA_360.contains(&extension) {
        return Plan::Refuse(Refusal::Camera360);
    }
    let not_offered = Plan::Refuse(Refusal::NotOffered(format));
    // By the sides of the source, uncut: an odd one past the size counts here.
    let asked_smaller = facts.media.video.as_ref().is_some_and(|picture| {
        let uncut = (picture.width, picture.height);
        Scale::of(facts, uncut, choice.size_for(Kind::Video)).is_some()
    });
    let muxer = match format {
        Format::Mp4 => "mp4",
        Format::Mkv => "matroska",
        Format::Mov => "mov",
        Format::WebM => "webm",
        _ => return not_offered,
    };
    if !caps.muxers.contains(muxer) {
        return not_offered;
    }

    // The sides that would be encoded, even as 4:2:0 takes them, and how they are made smaller: an
    // odd side past the size is only cut.
    let sized = facts.media.video.as_ref().map(|picture| {
        let cut = (picture.width & !1, picture.height & !1);
        (cut, Scale::of(facts, cut, choice.size_for(Kind::Video)))
    });
    let video = match facts.media.video.as_ref().zip(sized) {
        None => None,
        Some((picture, (cut, scale))) => {
            let Some(stream) = picture.ff_index else {
                return Plan::Refuse(Refusal::Unreadable("no stream number".into()));
            };
            let pixels = facts.video_facts.pixel_format.as_deref();
            let smaller = asked_smaller && !keeps_its_size(facts);
            // MOV writes no record of Dolby Vision, without which a picture with no base shows
            // wrong colours.
            let unreadable_copy = format == Format::Mov && no_base(facts.video_facts.dolby_vision);
            if copy
                && camera.is_none()
                && choice.quality == Quality::High
                && !smaller
                && !facts.video_facts.copy_shows_more(stream, format)
                && copies_video(format, picture, pixels)
                && !says_no_order(&facts.media.container, &picture.codec)
                && !unreadable_copy
            {
                Some(VideoAction::Copy {
                    stream,
                    codec: picture.codec.clone(),
                    dolby_vision: facts.video_facts.dolby_vision,
                })
            } else {
                if no_base(facts.video_facts.dolby_vision) {
                    return Plan::Refuse(Refusal::DolbyVisionOnly);
                }
                // Under Dolby Vision over normal colours there is no HDR to keep.
                let sdr_base = facts.video_facts.dolby_vision.is_some_and(|d| d.sdr_base);
                let range = if sdr_base { Hdr::Sdr } else { picture.hdr };
                // The limits of the encoders are of what is encoded.
                if cut.0 == 0 || cut.1 == 0 {
                    return Plan::Refuse(Refusal::Unreadable("no picture size".into()));
                }
                let scale = scale.filter(|_| smaller);
                let size = Scale::sides(scale, cut);
                let machine = Machine {
                    caps,
                    encoders,
                    video_toolbox,
                };
                let deep = picture.bit_depth > 8;
                let chosen = match machine.encoder(range, deep, size, format) {
                    Ok(chosen)
                        if facts.video_facts.colour.unscaled && !taken_as_it_is(&chosen, facts) =>
                    {
                        machine.av1_as_it_is(pixels, format)
                    }
                    chosen => chosen,
                };
                let chosen = match chosen {
                    Ok(chosen) => chosen,
                    Err(refusal) => return Plan::Refuse(refusal),
                };
                let threads = match chosen.encoder {
                    Encoder::SvtAv1 => {
                        let read = memory::reading(cut, size, picture.bit_depth > 8);
                        match memory::threads(size, chosen.ten_bit, read, caps.room) {
                            None => return Plan::Refuse(Refusal::NoMemory),
                            threads => threads,
                        }
                    }
                    Encoder::Hardware(_) => None,
                };
                let told = told(chosen.encoder, picture.fps, facts.video_facts.counted_fps);
                let mut encode = VideoEncode {
                    hdr: range,
                    colour: colour_of(facts, range),
                    threads,
                    told,
                    ..encode(facts, picture, stream, cut, scale, chosen, choice.quality)
                };
                if camera.is_some() {
                    // The frames pass through core, which keeps nothing a file says of them.
                    encode.colour = facts.video_facts.colour;
                    encode.deinterlace = Deinterlace::No;
                }
                Some(VideoAction::Encode(encode))
            }
        }
    };

    let mut lost = Vec::new();
    let smaller = sized.and_then(|(_, scale)| scale);
    if video.is_some() && smaller.is_some() && keeps_its_size(facts) {
        lost.push(Loss::Size);
    }
    if facts.video_facts.other_videos > 0 {
        lost.push(Loss::OtherVideos);
    }
    let dolby_dropped = match video {
        Some(VideoAction::Encode(_)) => true,
        Some(VideoAction::Copy { .. }) => format == Format::Mov,
        None => false,
    };
    if dolby_dropped && facts.video_facts.dolby_vision.is_some() {
        lost.push(Loss::DolbyVision);
    }
    if matches!(video, Some(VideoAction::Encode(_))) && facts.video_facts.alpha {
        lost.push(Loss::Alpha);
    }
    // The muxer of MOV writes no mark of a sphere.
    if format == Format::Mov && facts.video_facts.spherical {
        lost.push(Loss::Spherical);
    }
    if loses_tags(facts, format) {
        lost.push(Loss::Tags);
    }
    let Some(sound) = sound(facts, choice, caps, copy) else {
        return not_offered;
    };
    lost.extend(sound.lost);
    let subtitles = subtitles(&facts.media, format, &mut lost);
    // The muxer of MOV writes no mark of a forced subtitle.
    if format == Format::Mov
        && subtitles
            .iter()
            .any(|kept| facts.video_facts.forced_subtitles.contains(&kept.stream))
    {
        lost.push(Loss::Forced);
    }
    // Fonts are what gives subtitles their style, and only Matroska holds them.
    if format != Format::Mkv && facts.video_facts.attachments > 0 && !subtitles.is_empty() {
        lost.push(Loss::SubtitleStyle);
    }
    let kept = |cover: &Cover| {
        let kept = match format {
            Format::Mkv => true,
            Format::Mp4 => matches!(cover.codec.as_str(), "mjpeg" | "png"),
            _ => false,
        };
        let mime = cover::mime(&cover.codec).filter(|_| kept)?;
        let stream = cover.stream.clone()?;
        Some(Picture { stream, mime })
    };
    let cover = facts.cover.as_ref().and_then(kept);
    if facts.cover.is_some() && cover.is_none() {
        lost.push(Loss::Cover);
    }
    let others = &facts.video_facts.more_pictures;
    let more_pictures: Vec<Picture> = if format == Format::Mkv {
        others.iter().filter_map(kept).collect()
    } else {
        Vec::new()
    };
    if more_pictures.len() < others.len() {
        lost.push(Loss::Cover);
    }
    // Only MP4 and MOV take the telemetry of a camera.
    let data = &facts.video_facts.data;
    let telemetry = if keep.data && matches!(format, Format::Mp4 | Format::Mov) {
        data.telemetry.clone()
    } else {
        Vec::new()
    };
    if data.others > 0 || telemetry.len() < data.telemetry.len() {
        lost.push(Loss::Data);
    }
    let mut said = Vec::new();
    lost.retain(|loss| {
        let new = !said.contains(loss);
        said.push(*loss);
        new
    });

    let untouched = !matches!(video, Some(VideoAction::Encode(_)))
        && sound
            .actions
            .iter()
            .all(|action| matches!(action, AudioAction::Copy { .. }));
    if copy && untouched && choice.quality == Quality::High && is_already(facts, format) {
        return Plan::Skip(Skip::SameFormat);
    }
    if let (Some(codec), []) = (&sound.unread, &sound.actions[..]) {
        return Plan::Refuse(no_decoder(codec));
    }

    let lane = match &video {
        Some(VideoAction::Encode(encode)) if encode.encoder == Encoder::SvtAv1 => Lane::Processor,
        Some(VideoAction::Encode(_)) => Lane::Hardware,
        _ => Lane::Copy,
    };
    // Every encoder works to a level of quality, so the size of an encoded video is guessed from
    // that of the source. Else it is what is copied: the source, with the sound that is replaced.
    // A guess too low only finds a full disk later; one too high refuses a file that would fit.
    let bytes = if let Some(VideoAction::Encode(encode)) = &video {
        Some(encoded_bytes(facts, encode))
    } else if untouched {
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
        whole: None,
        bytes,
        task: Task::Video(Box::new(VideoPlan {
            format,
            source: facts.media.container.clone(),
            spherical: facts.video_facts.spherical && format != Format::Mov,
            video,
            audio: sound.actions,
            subtitles,
            data: telemetry,
            cover,
            more_pictures,
            unroll: camera
                .zip(facts.media.video.as_ref())
                .map(|(lenses, picture)| Unroll::new(lenses, picture.bit_depth > 8, picture.fps)),
            spares_decoder: false,
            retry: None,
            without_card: None,
        })),
    })
}

/// Whether the picture of this video cannot be made smaller: its pixels cannot go through the
/// scaler, or it has no base under Dolby Vision, which only a copy keeps.
fn keeps_its_size(facts: &MediaFacts) -> bool {
    facts.video_facts.colour.unscaled || no_base(facts.video_facts.dolby_vision)
}

/// The size a picture of `size` is seen at, before any turn, which does not change its longest side.
fn seen(facts: &MediaFacts, (width, height): (u32, u32)) -> (u32, u32) {
    match facts.video_facts.pixel_aspect {
        Some(aspect) => stretched(width, height, f64::from(aspect), 10_000.0),
        None => (width, height),
    }
}

/// How much smaller the picture is made: each side by `limit` / `longest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Scale {
    /// The longest side asked for.
    pub limit: u32,
    /// The longest side of the source as it is seen.
    pub longest: u32,
}

impl Scale {
    /// `None` when a picture of `cut` is within `size`.
    fn of(facts: &MediaFacts, cut: (u32, u32), size: Size) -> Option<Scale> {
        let limit = size.longest()?;
        let (width, height) = seen(facts, cut);
        let longest = width.max(height);
        (longest > limit).then_some(Scale { limit, longest })
    }

    /// The sides encoded of a picture of `cut`.
    fn sides(scale: Option<Scale>, cut: (u32, u32)) -> (u32, u32) {
        scale.map_or(cut, |scale| (scale.side(cut.0), scale.side(cut.1)))
    }

    /// A side of the new picture: even, as 4:2:0 takes it, and never 0. The filter of
    /// [`args`](args::args) rounds in the same way.
    pub(super) fn side(self, side: u32) -> u32 {
        let (limit, longest) = (u64::from(self.limit), u64::from(self.longest));
        let half = (u64::from(side) * limit + longest) / (2 * longest);
        // No side grows, so it fits.
        (half as u32 * 2).max(2)
    }
}

/// The colours set on a new picture of `range`: those of the source where it is SDR and has no Dolby
/// Vision. Else the frames keep what `ffmpeg` reads of them: HDR says its own, and mpv says of Dolby
/// Vision how it maps the picture, not what its base is. Over a base of normal colours, which some
/// encoders would not write, it is BT.709.
fn colour_of(facts: &MediaFacts, range: Hdr) -> Colour {
    match facts.video_facts.dolby_vision {
        Some(dolby) if dolby.sdr_base => Colour {
            range: Some("tv"),
            matrix: Some("bt709"),
            primaries: Some("bt709"),
            transfer: Some("bt709"),
            rgb: false,
            unscaled: facts.video_facts.colour.unscaled,
        },
        None if range == Hdr::Sdr => facts.video_facts.colour,
        _ => Colour {
            unscaled: facts.video_facts.colour.unscaled,
            ..Colour::default()
        },
    }
}

/// Whether `chosen` is an encoder of the card that is given the pixels of the source without the
/// scaler. Of SVT-AV1 that depends on the depth asked of it: see [`Machine::av1_as_it_is`].
fn taken_as_it_is(chosen: &Chosen, facts: &MediaFacts) -> bool {
    let (Encoder::Hardware(encoder), Some(pixels)) =
        (chosen.encoder, facts.video_facts.pixel_format.as_deref())
    else {
        return false;
    };
    let eight = matches!(pixels, "yuv420p" | "nv12");
    match (encoder, chosen.ten_bit) {
        // Its frames are uploaded to the card as they come.
        (HwEncoder::Vaapi, false) => pixels == "nv12",
        // The scaler brings it to the limited range.
        (HwEncoder::MediaFoundation, false) => {
            eight && facts.video_facts.colour.range != Some("pc")
        }
        (_, false) => eight,
        (_, true) => pixels == "p010",
    }
}

/// What a video of this size is guessed to take once encoded: a share of the source by the level,
/// and no more than the cap allows where there is one.
fn encoded_bytes(facts: &MediaFacts, encode: &VideoEncode) -> u64 {
    let percent = match encode.quality {
        Quality::High => 100,
        Quality::Medium => 60,
        Quality::Small => 35,
    };
    let share = facts.bytes / 100 * percent + facts.bytes % 100 * percent / 100;
    let share = encode.of_area(share);
    let ceiling = quality::ceiling(
        encode.encoder,
        encode.told_bitrate(),
        encode.pixels_per_second,
    );
    let slower = encode
        .told
        .map_or(1.0, |told| f64::from(told.real) / f64::from(told.fps));
    match ceiling.zip(facts.media.duration) {
        // A cast from `f64` stops at the largest number instead of wrapping.
        Some((rate, seconds)) => share.min((rate as f64 * slower * seconds / 8.0) as u64),
        None => share,
    }
}

/// Whether a video is copied, at High: the format holds its codec and common devices play it.
/// `pixels` is its pixel format, when known.
fn copies_video(format: Format, picture: &VideoStream, pixels: Option<&str>) -> bool {
    use VideoCodec::*;
    let codec = &picture.codec;
    match format {
        Format::Mp4 => match codec {
            H264 => picture.bit_depth <= 8 && !pixels.is_some_and(full_chroma),
            Hevc => picture.bit_depth <= 10 && !pixels.is_some_and(full_chroma),
            Av1 => true,
            _ => false,
        },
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

/// AVI says no order of the pictures of H.264 and HEVC, so a copy of them would show them out of
/// order.
fn says_no_order(container: &Container, codec: &VideoCodec) -> bool {
    *container == Container::Avi && matches!(codec, VideoCodec::H264 | VideoCodec::Hevc)
}

/// Whether the pixel format keeps more colour than 4:2:0: 4:2:2, 4:4:4 or red, green and blue.
fn full_chroma(pixels: &str) -> bool {
    ["422", "444"].iter().any(|kind| pixels.contains(kind))
        || ["gbr", "rgb", "bgr", "nv16", "nv20", "nv24", "p21", "p41"]
            .iter()
            .any(|start| pixels.starts_with(start))
}

/// The same for a sound track, `name` being that of its decoder.
fn copies_audio(format: Format, codec: &AudioCodec, name: &str) -> bool {
    use AudioCodec::*;
    let pcm = *codec == Pcm && PCM.contains(&name);
    match format {
        Format::Mp4 => matches!(codec, Aac | Mp3 | Ac3 | Eac3),
        Format::Mov => match codec {
            Aac | Ac3 => true,
            _ => pcm || is_alac(codec),
        },
        Format::Mkv => *codec != Pcm || matroska_pcm(name),
        Format::WebM => matches!(codec, Opus | Vorbis),
        _ => false,
    }
}

fn matroska_pcm(name: &str) -> bool {
    (PCM.contains(&name) || MATROSKA_PCM.contains(&name)) && !NOT_IN_MATROSKA.contains(&name)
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
    /// What encodes a picture of `range` and `size`, `deep` when of more than 8 bits, for `format`: for WebM always SVT-AV1; for HDR, HEVC of 10 bits
    /// by hardware; else H.264 by hardware, or HEVC where that cannot take the picture. SVT-AV1
    /// stands in for hardware in MP4 and MKV.
    fn encoder(
        &self,
        range: Hdr,
        deep: bool,
        (width, height): (u32, u32),
        format: Format,
    ) -> Result<Chosen, Refusal> {
        let hdr = range != Hdr::Sdr;
        let hardware = |codec, ten_bit| {
            self.hardware(codec, ten_bit, width, height)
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
        self.av1(format, format != Format::WebM || hdr || deep)
            .ok_or(if hdr {
                Refusal::Hdr
            } else {
                Refusal::NeedsHardware
            })
    }

    /// SVT-AV1, where there is one and `format` holds what it makes.
    fn av1(&self, format: Format, ten_bit: bool) -> Option<Chosen> {
        let there = format != Format::Mov && self.caps.encoders.contains("libsvtav1");
        there.then_some(Chosen {
            encoder: Encoder::SvtAv1,
            codec: OutVideo::H264,
            ten_bit,
        })
    }

    /// SVT-AV1 at the depth of the source, so that `pixels` reach it without the scaler.
    fn av1_as_it_is(&self, pixels: Option<&str>, format: Format) -> Result<Chosen, Refusal> {
        let ten_bit = match pixels {
            Some("yuv420p") => false,
            Some("yuv420p10") => true,
            _ => return Err(Refusal::Colours),
        };
        self.av1(format, ten_bit).ok_or(Refusal::Colours)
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
        let small = width.min(height);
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
    cut: (u32, u32),
    scale: Option<Scale>,
    chosen: Chosen,
    quality: Quality,
) -> VideoEncode {
    let (width, height) = Scale::sides(scale, cut);
    let pixels = match scale {
        Some(_) => u64::from(width) * u64::from(height),
        None => u64::from(picture.width) * u64::from(picture.height),
    };
    let counted = facts.video_facts.counted_fps.map(f64::from);
    let counted = counted.map(|fps| fps.max(USUAL_FPS));
    let fps = counted.or(picture.fps).unwrap_or(USUAL_FPS).min(MOST_FPS);
    let mut encode = VideoEncode {
        stream,
        source_codec: picture.codec.clone(),
        encoder: chosen.encoder,
        threads: None,
        told: None,
        codec: chosen.codec,
        ten_bit: chosen.ten_bit,
        quality,
        source_bitrate: facts.video_facts.bitrate,
        decoded: cut,
        scale,
        pixels_per_second: (pixels as f64 * fps).round() as u64,
        width,
        height,
        rotation: facts.video_facts.rotation,
        deinterlace: Deinterlace::of(facts, &picture.codec),
        hdr: picture.hdr,
        colour: Colour::default(),
    };
    encode.source_bitrate = encode.source_bitrate.map(|rate| encode.of_area(rate));
    encode
}

/// See [`VideoEncode::told`]: `fps` is what the file says of itself, `counted` what was found where that is
/// not to be believed.
fn told(encoder: Encoder, fps: Option<f64>, counted: Option<u32>) -> Option<Told> {
    if encoder != Encoder::SvtAv1 {
        return None;
    }
    let Some(said) = fps else {
        // `ffmpeg` may take the units of the times for a rate.
        let usual = USUAL_FPS as u32;
        return Some(Told {
            fps: usual,
            real: usual,
        });
    };
    (said >= TOLD_FROM).then(|| {
        // A cast from `f64` stops at the largest number instead of wrapping.
        let real = counted.unwrap_or(said.round() as u32);
        Told {
            // Of a pace that changes the count may be far too low for a part of the recording.
            fps: real.clamp(USUAL_FPS as u32, MOST_FPS as u32),
            real,
        }
    })
}

/// What becomes of the sound of a video.
struct Sounds {
    actions: Vec<AudioAction>,
    lost: Vec<Loss>,
    /// Bits a second of the tracks encoded again, as they were and as they will be.
    replaced: u64,
    added: u64,
    /// The codec of a track left out, as nothing reads it.
    unread: Option<String>,
}

/// `None` when a track needs an encoder the build has not.
fn sound(facts: &MediaFacts, choice: Choice, caps: &Capabilities, copy: bool) -> Option<Sounds> {
    let mut sounds = Sounds {
        actions: Vec::new(),
        lost: Vec::new(),
        replaced: 0,
        added: 0,
        unread: None,
    };
    for (track, stream) in facts.audio.iter().zip(&facts.media.audio) {
        let at = track.ff_index;
        let copy = copy && !facts.video_facts.copy_shows_more(at, choice.format);
        let matroska = matches!(facts.media.container, Container::Matroska | Container::WebM);
        let reads = caps.reads(facts, track);
        // What came out of Matroska goes back into it. Of other sources its muxer refuses what is
        // not read here, and no player was seen to play a copy.
        let copy = copy && (reads || matroska);
        if copy
            && choice.quality == Quality::High
            && copies_audio(choice.format, &stream.codec, &track.codec_name)
        {
            sounds.actions.push(AudioAction::Copy { stream: at });
            continue;
        }
        if !reads {
            sounds.replaced += track.bitrate.unwrap_or(0);
            sounds.lost.push(Loss::SoundTracks);
            sounds.unread = Some(track.codec_name.clone());
            continue;
        }
        // At High what Matroska refuses of PCM stays without loss, as does what is not to be copied.
        let lossless = stream.codec == AudioCodec::Pcm || is_lossless(&track.codec_name);
        let container = match choice.format {
            Format::Mkv if choice.quality == Quality::High && lossless => Format::Flac,
            format => format,
        };
        let codec = if copy { &stream.codec } else { &UNHELD };
        let sound = sound_args(track, codec, stream.channels, choice, container);
        if sound.copied {
            sounds.actions.push(AudioAction::Copy { stream: at });
            continue;
        }
        let encoder = match container {
            Format::WebM => "libopus",
            Format::Flac => "flac",
            _ => "aac",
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
