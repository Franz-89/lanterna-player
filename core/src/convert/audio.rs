//! The plan of a file that becomes sound only, and the `ffmpeg` arguments of a sound track.

use std::borrow::Cow;
use std::ffi::OsString;
use std::time::Duration;

use super::cover::{self, Picture};
use super::plan::{Lane, Loss, Plan, Skip, Task, Whole, Work};
use super::read::{AudioFacts, Chapter, MediaFacts, usual_tag};
use super::{Capabilities, Choice, Format, Quality, Refusal};
use crate::cast::media::{AudioCodec, Container};

#[cfg(test)]
mod tests;

/// Given as the codec of a track that must not be copied: no format holds it.
pub(super) static UNHELD: AudioCodec = AudioCodec::Other(String::new());
/// The usual tags the muxer of MOV writes no more.
const NOT_IN_MOV: [&str; 5] = ["album_artist", "composer", "lyrics", "track", "disc"];
/// The tags the INFO list of a WAV has a place for.
const WAV_TAGS: [&str; 7] = [
    "title", "artist", "album", "track", "date", "genre", "comment",
];
/// The longest name of a tag that is removed on the command line, which Windows bounds.
const LONGEST_NAME: usize = 200;
/// The most chapters Vorbis comments can number.
const MOST_CHAPTERS: usize = 999;
/// The most chapters the table of contents of an ID3 tag can list.
const MOST_ID3_CHAPTERS: usize = 255;
/// Room in an estimate for headers, tags and the padding of an encoder.
const OVERHEAD: u64 = 64 * 1024;

/// The sample rates of MP3 and of AAC, in order.
const MP3_RATES: &[u32] = &[
    8_000, 11_025, 12_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000,
];
const AAC_RATES: &[u32] = &[
    7_350, 8_000, 11_025, 12_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000, 64_000, 88_200,
    96_000,
];
/// `libvorbis` cannot be set up much above this.
const VORBIS_MOST: u32 = 192_000;

/// The speakers of the layouts, by the names mpv and `ffmpeg` share: one bit each as in a WAV
/// mask, which is the order the channels are stored in. A layout comes before the larger ones.
#[rustfmt::skip]
const LAYOUTS: &[(&str, u16)] = &[
    ("mono", 0x4), ("stereo", 0x3),
    ("2.1", 0xB), ("3.0", 0x7), ("3.0(back)", 0x103),
    ("3.1", 0xF), ("4.0", 0x107), ("quad", 0x33), ("quad(side)", 0x603),
    ("4.1", 0x10F), ("5.0", 0x37), ("5.0(side)", 0x607),
    ("5.1", 0x3F), ("5.1(side)", 0x60F), ("6.0", 0x707), ("hexagonal", 0x137),
    ("6.1", 0x70F), ("6.1(back)", 0x13F), ("7.0", 0x637),
    ("7.1", 0x63F), ("7.1(wide)", 0xFF), ("7.1(wide-side)", 0x6CF), ("octagonal", 0x737),
];
/// The only layouts of `libopus` and `libvorbis`; with any other they fail or move channels.
const VORBIS_LAYOUTS: &[&str] = &["mono", "stereo", "3.0", "quad", "5.0", "5.1", "6.1", "7.1"];
/// The only layouts of ALAC; with any other it mixes or drops channels.
const ALAC_LAYOUTS: &[&str] = &[
    "mono",
    "stereo",
    "3.0",
    "4.0",
    "5.0",
    "5.1",
    "6.1(back)",
    "7.1(wide)",
];
/// A gain of one in all but name. With gains of exactly 0 and 1 `pan` only renumbers channels, and
/// gets some orders backwards; this one is still exact for integers of up to 24 bits and 32-bit
/// floats, and at most one 24-bit step off for wider integers.
const WHOLE: &str = "0.999999999";
/// What the channels of a layout that no format can hold are folded into.
const FOLDED: &str = "5.1";

/// The sound of one output: what `ffmpeg` is asked for it, and what that means.
pub(crate) struct Sound {
    /// The options of the sound stream, for an output; no mapping and no muxer. They are names
    /// and values in turn, and every name ends in `:a`: with `:<n>` added it applies to one track.
    pub args: Vec<OsString>,
    /// The packets are copied, not encoded.
    pub copied: bool,
    pub lost: Vec<Loss>,
    /// A generous guess for encoders of variable quality, about what FLAC and ALAC leave of the
    /// samples, and 0 when it depends on a rate that is not known.
    pub bits_per_second: u64,
}

/// The sound of `track`, of `codec` and `channels`, in a file of `container` at the quality of
/// `choice`. A container of video takes AAC, WebM takes Opus.
pub(crate) fn sound_args(
    track: &AudioFacts,
    codec: &AudioCodec,
    channels: u8,
    choice: Choice,
    container: Format,
) -> Sound {
    let format = match container {
        Format::Mp4 | Format::Mov | Format::Mkv => Format::M4a,
        Format::WebM => Format::Opus,
        other => other,
    };
    let wide = track.depth > 16;
    let pcm = match (format, wide) {
        (Format::Aiff, false) => "pcm_s16be",
        (Format::Aiff, true) => "pcm_s24be",
        (_, false) => "pcm_s16le",
        (_, true) => "pcm_s24le",
    };
    let channels = match channels {
        0 => 2,
        known => known,
    };
    let placed = place(format, track.layout.as_deref(), channels);
    let high = choice.quality == Quality::High;
    let copied = match format {
        Format::Mp3 => high && *codec == AudioCodec::Mp3,
        Format::M4a => high && *codec == AudioCodec::Aac,
        Format::Opus => high && *codec == AudioCodec::Opus,
        Format::Ogg => high && *codec == AudioCodec::Vorbis,
        Format::Flac => *codec == AudioCodec::Flac,
        Format::Alac => is_alac(codec),
        Format::Wav => *codec == AudioCodec::Pcm && track.codec_name == pcm,
        // AIFF does not say every layout, so a copy could move channels.
        Format::Aiff => {
            *codec == AudioCodec::Pcm && track.codec_name == pcm && placed.filter.is_none()
        }
        _ => false,
    };
    // A copy of these cannot be given the silence of a late start, and each has an encoder that
    // keeps every sample. A new FLAC folds what has no layout here and stops at 24 bits, so such
    // a source is copied all the same.
    let silenced = !track.delay.is_zero()
        && match format {
            Format::Wav | Format::Aiff => true,
            Format::Flac => !placed.folded && !track.over_24_bits,
            _ => false,
        };
    let copied = copied && !silenced;
    let out = if copied { channels } else { placed.channels };
    let rate = if copied {
        track.sample_rate
    } else {
        output_rate(format, track.sample_rate)
    };

    // Names and values in turn. Every name ends in `:a`, so that a number can be added to it.
    let mut args = Vec::new();
    let mut add = |name: &str, value: &str| args.extend([name.into(), value.into()]);
    if copied {
        add("-c:a", "copy");
    } else {
        let level = choice.quality as usize;
        match format {
            Format::Mp3 => {
                add("-c:a", "libmp3lame");
                add("-q:a", ["0", "2", "5"][level]);
                if out < channels {
                    add("-ac:a", &out.to_string());
                }
            }
            Format::M4a => {
                add("-c:a", "aac");
                add("-b:a", &aac_kilobits(AAC_OF_TWO[level], out, rate));
            }
            Format::Opus => {
                add("-c:a", "libopus");
                add("-b:a", &kilobits([192, 128, 80][level], out));
                // Without it the channels of 5.0 and 6.1 come out in the wrong order.
                if out > 2 {
                    add("-mapping_family:a", "1");
                }
            }
            Format::Ogg => {
                add("-c:a", "libvorbis");
                add("-q:a", ["8", "6", "3"][level]);
            }
            Format::Flac => {
                add("-c:a", "flac");
                add("-compression_level:a", "5");
                // Else the encoder takes the size of the first piece for that of every block, and
                // refuses the few samples an MP4 may begin with.
                add("-frame_size:a", "4096");
                // Without it a decoder of a lossy source gives 24 bits of noise to keep.
                add("-sample_fmt:a", if wide { "s32" } else { "s16" });
            }
            Format::Alac => {
                add("-c:a", "alac");
                add("-sample_fmt:a", if wide { "s32p" } else { "s16p" });
            }
            _ => add("-c:a", pcm),
        }
        if rate != track.sample_rate {
            add("-ar:a", &rate.to_string());
        }
        if let Some(filter) = &placed.filter {
            add("-filter:a", filter);
        }
    }

    let level = choice.quality as usize;
    // For stereo.
    let kilobits_of_two = match format {
        Format::Mp3 => Some([260, 200, 140][level]),
        Format::M4a => Some(u64::from(AAC_OF_TWO[level])),
        Format::Opus => Some([192, 128, 80][level]),
        Format::Ogg => Some([256, 192, 112][level]),
        _ => None,
    };
    let bits_per_second = match kilobits_of_two {
        Some(of_two) => {
            let bits = of_two * 500 * u64::from(out);
            match (format, u64::from(rate)) {
                (Format::M4a, rate @ 1..) => bits.min(aac_most(rate, out)),
                _ => bits,
            }
        }
        None => {
            let depth = if wide { 24 } else { 16 };
            let samples = u64::from(rate) * u64::from(out) * depth;
            match format {
                Format::Flac | Format::Alac => samples / 10 * 6,
                _ => samples,
            }
        }
    };

    Sound {
        args,
        copied,
        lost: (!copied && placed.folded)
            .then_some(Loss::Channels)
            .into_iter()
            .collect(),
        bits_per_second,
    }
}

/// The bit rate for `channels`, given that for two.
fn kilobits(of_two: u32, channels: u8) -> String {
    format!("{}k", of_two * u32::from(channels) / 2)
}

/// The bit rates of AAC for two channels, by quality.
const AAC_OF_TWO: [u32; 3] = [256, 192, 128];

/// The most bits a second AAC gets for `channels` at `rate`: 3 a sample, as 256 kbit/s is for
/// stereo at 44.1 kHz. More would be spent on nothing in a recording of a low rate, and the encoder
/// of FFmpeg 9.1 never ends some sounds (a silence, then speech) between 4 and 4.4 bits a
/// sample.
fn aac_most(rate: u64, channels: u8) -> u64 {
    rate * u64::from(channels) * 3
}

/// [`kilobits`] for AAC at `rate`, 0 when it is not known.
fn aac_kilobits(of_two: u32, channels: u8, rate: u32) -> String {
    let wanted = u64::from(of_two) * u64::from(channels) / 2;
    match rate {
        0 => format!("{wanted}k"),
        rate => format!("{}k", wanted.min(aac_most(rate.into(), channels) / 1000)),
    }
}

/// The rate `format` is written at from `source`: the same where it takes it, else the next one up,
/// or its highest. Opus always works at 48 kHz. 0 is a rate that is not known.
fn output_rate(format: Format, source: u32) -> u32 {
    let next = |rates: &[u32]| {
        let higher = rates.iter().find(|&&rate| rate >= source);
        higher.or(rates.last()).map_or(source, |&rate| rate)
    };
    match format {
        Format::Opus => 48_000,
        _ if source == 0 => 0,
        Format::Mp3 => next(MP3_RATES),
        Format::M4a => next(AAC_RATES),
        Format::Ogg => source.min(VORBIS_MOST),
        _ => source,
    }
}

/// Where the channels of a source go in the new file.
struct Placed {
    /// How many channels the new file has.
    channels: u8,
    /// What puts them there, when `ffmpeg` cannot be left to it.
    filter: Option<String>,
    /// Channels are mixed together.
    folded: bool,
}

/// Where `channels` of the layout `named` go in `format`: each to its speaker, in that layout or
/// else in a larger one with silent channels; where no layout of the format has them all, they are
/// folded. A source that names no layout has the usual one for its number of channels.
fn place(format: Format, named: Option<&str>, channels: u8) -> Placed {
    let kept = Placed {
        channels,
        filter: None,
        folded: false,
    };
    // Mono and stereo go anywhere, and a WAV says any layout.
    if channels <= 2 || format == Format::Wav {
        return kept;
    }
    if format == Format::Mp3 {
        return Placed {
            channels: 2,
            filter: None,
            folded: true,
        };
    }
    let fits = |name: &str| match format {
        Format::Opus | Format::Ogg => VORBIS_LAYOUTS.contains(&name),
        Format::Alac => ALAC_LAYOUTS.contains(&name),
        // AIFF writes this one without saying which it is.
        Format::Aiff => name != "7.1(wide-side)",
        _ => true,
    };
    let count = |speakers: u16| speakers.count_ones() as u8;
    let usual = ["2.1", "4.0", "5.0", "5.1", "6.1", "7.1"];
    let name = named.or_else(|| usual.get(usize::from(channels) - 3).copied());
    let source = LAYOUTS
        .iter()
        .find(|layout| Some(layout.0) == name && count(layout.1) == channels);
    if let Some(&(name, speakers)) = source {
        if fits(name) {
            return kept;
        }
        // One of as many channels, then 5.1, then the smallest that has every speaker.
        let targets = || LAYOUTS.iter().filter(|layout| fits(layout.0));
        let preferred = targets()
            .filter(|layout| count(layout.1) == channels)
            .chain(targets().filter(|layout| layout.0 == FOLDED))
            .chain(targets().filter(|layout| count(layout.1) > channels));
        for &(target, others) in preferred {
            if let Some(filter) = pan(speakers, target, others) {
                return Placed {
                    channels: count(others),
                    filter: Some(filter),
                    folded: false,
                };
            }
        }
    } else if named.is_none() && format == Format::Aiff {
        // More channels than any layout, and none named: the new file names none either.
        return kept;
    }
    Placed {
        channels: 6,
        filter: Some(format!("aformat=channel_layouts={FOLDED}")),
        folded: true,
    }
}

/// The filter that copies each channel of `source` to its speaker in the layout `target` of
/// `speakers` and leaves the other channels silent; `None` when the target lacks a speaker. Side
/// and back pairs stand for each other where the source has only one of the two.
fn pan(source: u16, target: &str, speakers: u16) -> Option<String> {
    const BACK: u16 = 0x30;
    const SIDE: u16 = 0x600;
    let one_pair = source & BACK == 0 || source & SIDE == 0;
    let mut channels = Vec::new();
    for (from, bit) in bits(source).enumerate() {
        let other = match bit {
            0x10 | 0x20 => bit << 5,
            0x200 | 0x400 => bit >> 5,
            _ => 0,
        };
        let place = if speakers & bit != 0 {
            bit
        } else if one_pair && speakers & other != 0 {
            other
        } else {
            return None;
        };
        let to = bits(speakers).position(|b| b == place)?;
        channels.push((to, from));
    }
    channels.sort_unstable();
    let channels: String = channels
        .iter()
        .map(|(to, from)| format!("|c{to}={WHOLE}*c{from}"))
        .collect();
    Some(format!("pan={target}{channels}"))
}

/// The bits of `speakers`, lowest first: the order of the channels.
fn bits(speakers: u16) -> impl Iterator<Item = u16> {
    (0..16)
        .map(|n| 1 << n)
        .filter(move |bit| speakers & bit != 0)
}

/// Why a file is refused whose sound is all of codecs like `codec`, that nothing here reads.
pub(super) fn no_decoder(codec: &str) -> Refusal {
    Refusal::Unreadable(format!("no decoder for {codec:?}"))
}

pub(super) fn is_alac(codec: &AudioCodec) -> bool {
    matches!(codec, AudioCodec::Other(name) if name == "alac")
}

/// Whether the file is already what `format` would make, by its container and its codec together.
/// A WAV or AIFF is one whatever its samples are.
fn already(facts: &MediaFacts, codec: &AudioCodec, format: Format) -> bool {
    if facts.media.video.is_some() {
        return false;
    }
    let container = &facts.media.container;
    let samples = *codec == AudioCodec::Pcm
        || matches!(codec, AudioCodec::Other(name) if name.starts_with("adpcm"));
    match format {
        Format::Mp3 => *container == Container::Mp3 && *codec == AudioCodec::Mp3,
        Format::M4a => *container == Container::Mp4 && *codec == AudioCodec::Aac,
        Format::Alac => *container == Container::Mp4 && is_alac(codec),
        Format::Flac => *container == Container::Flac && *codec == AudioCodec::Flac,
        Format::Opus => *container == Container::Ogg && *codec == AudioCodec::Opus,
        Format::Ogg => *container == Container::Ogg && *codec == AudioCodec::Vorbis,
        Format::Wav => *container == Container::Wav && samples,
        Format::Aiff => *container == Container::Other("aiff".into()) && samples,
        _ => false,
    }
}

/// What makes `ffmpeg` write the file of a sound format.
fn muxer_args(format: Format) -> &'static [&'static str] {
    match format {
        Format::Mp3 => &["-id3v2_version", "3", "-f", "mp3"],
        Format::M4a | Format::Alac => &["-movflags", "+faststart", "-f", "ipod"],
        Format::Opus => &["-f", "opus"],
        Format::Ogg => &["-f", "ogg"],
        Format::Flac => &["-f", "flac"],
        // `-rf64 auto`: past 4 GiB the plain header cannot hold the size.
        Format::Wav => &["-rf64", "auto", "-f", "wav"],
        Format::Aiff => &["-write_id3v2", "1", "-f", "aiff"],
        _ => &[],
    }
}

/// Whether a file of `bytes` is more than `format` can say the size of. The sizes in an AIFF have
/// 32 bits, and `ffmpeg` writes a larger one with them wrapped and ends well. Every other format of
/// sound has a header for any size (WAV takes that of RF64, M4A that of 64 bits) or no size of the
/// whole file.
pub(super) fn past_limit(format: Format, bytes: u64) -> bool {
    format == Format::Aiff && bytes > u64::from(u32::MAX)
}

/// Which track of `facts` is converted: the one of stream `heard` when the file has it, else the
/// default one, else the first. One that nothing reads, which nobody hears either, gives way to the
/// next of these, and then to the first that can be read.
pub(super) fn chosen(facts: &MediaFacts, heard: Option<i64>, caps: &Capabilities) -> usize {
    let place = |stream| facts.audio.iter().position(|t| t.ff_index == stream);
    let heard = heard.and_then(place);
    let default = facts.media.audio.iter().position(|track| track.default);
    let mut wanted = heard.into_iter().chain(default).chain(0..facts.audio.len());
    let first = wanted.clone().next().unwrap_or(0);
    wanted
        .find(|&at| {
            let track = facts.audio.get(at);
            track.is_some_and(|track| caps.reads(facts, track))
        })
        .unwrap_or(first)
}

/// Puts silence before the sound of an encode, so that the new file begins where the source does.
/// The times are set anew, as `ffmpeg` counts those of some files (TS) from the first track it is
/// asked for.
fn delayed(args: &mut Vec<OsString>, delay: Duration) {
    let silence = format!(
        "asetpts=PTS-STARTPTS,adelay={:.6}s:all=1",
        delay.as_secs_f64()
    );
    // After a filter that places the channels, which then works on the samples of the source.
    match args.iter().position(|arg| arg == "-filter:a") {
        Some(at) => {
            let placing = &mut args[at + 1];
            placing.push(",");
            placing.push(silence);
        }
        None => args.extend(["-filter:a".into(), silence.into()]),
    }
}

/// The chapters of a sound that begins `delay` later than they are counted from; those over by then
/// are left out.
fn earlier(chapters: &[Chapter], delay: Duration) -> Vec<Chapter> {
    let delay = delay.as_secs_f64();
    let ends = chapters.iter().skip(1).map(|next| next.start);
    chapters
        .iter()
        .zip(ends.chain([f64::INFINITY]))
        .filter(|&(_, end)| end > delay)
        .map(|(chapter, _)| Chapter {
            start: (chapter.start - delay).max(0.0),
            title: chapter.title.clone(),
        })
        .collect()
}

/// The plan for the sound of `facts` in the sound format of `choice`, of the track [`chosen`].
pub(super) fn plan(
    facts: &MediaFacts,
    choice: Choice,
    caps: &Capabilities,
    heard: Option<i64>,
) -> Plan {
    let tracks = &facts.media.audio;
    let chosen = chosen(facts, heard, caps);
    let (Some(track), Some(sound_facts)) = (tracks.get(chosen), facts.audio.get(chosen)) else {
        return Plan::Refuse(Refusal::NoSound);
    };
    let format = choice.format;
    if already(facts, &track.codec, format)
        && (choice.quality == Quality::High || format.lossless())
    {
        return Plan::Skip(Skip::SameFormat);
    }
    if !caps.reads(facts, sound_facts) {
        return Plan::Refuse(no_decoder(&sound_facts.codec_name));
    }
    let hidden = facts
        .video_facts
        .copy_shows_more(sound_facts.ff_index, format);
    let codec = if hidden { &UNHELD } else { &track.codec };
    let mut sound = sound_args(sound_facts, codec, track.channels, choice, format);
    let delay = sound_facts.delay;
    if !sound.copied && !delay.is_zero() {
        delayed(&mut sound.args, delay);
    }
    // A copy cannot be given silence, and these formats do not say when their sound starts: the
    // chapters move to where the sound now is.
    let moved = sound.copied && !delay.is_zero() && matches!(format, Format::Mp3 | Format::Ogg);
    let chapters = match moved {
        true => Cow::Owned(earlier(&facts.chapters, delay)),
        false => Cow::Borrowed(&facts.chapters[..]),
    };
    // Opus and OGG keep chapters as comments, which are written here: the muxer of Opus rounds
    // the seconds of a time and keeps its fraction, which puts many a chapter a second late, and
    // that of Vorbis writes none.
    let commented = matches!(format, Format::Opus | Format::Ogg) && !facts.chapters.is_empty();
    // The muxers of FLAC and WAV write no chapters.
    let chapters_lost = match format {
        Format::Flac | Format::Wav => !facts.chapters.is_empty(),
        // The table of contents of ID3 counts its chapters in one byte.
        Format::Mp3 | Format::Aiff => facts.chapters.len() > MOST_ID3_CHAPTERS,
        _ => commented && facts.chapters.len() > MOST_CHAPTERS,
    };
    let cover = facts.cover.as_ref().and_then(|cover| {
        let mime = cover::mime(&cover.codec).filter(|_| cover::keeps(format, &cover.codec))?;
        let stream = cover.stream.clone()?;
        Some(Picture { stream, mime })
    });
    // Opus and OGG take theirs as a tag, which a metadata file brings.
    let (tagged, copied) = match format {
        Format::Opus | Format::Ogg => (cover, None),
        _ => (None, cover),
    };
    let mut tags = tags(facts, format);
    if commented {
        tags.set.extend(chapter_comments(&chapters));
    }
    // Those `ffmpeg` carries over keep the times of the source.
    let sections = if moved && !commented && !chapters.is_empty() {
        let end = facts.media.duration.unwrap_or(0.0) - delay.as_secs_f64();
        cover::chapter_sections(&chapters, end)
    } else {
        String::new()
    };
    let fed = tagged.is_some() || !tags.set.is_empty() || !sections.is_empty();
    let mut lost = Vec::new();
    // A picture too large is still asked for: `ffmpeg` or the taking out leaves it out.
    let too_large = facts
        .cover
        .as_ref()
        .and_then(|cover| cover.bytes)
        .is_some_and(|bytes| !cover::fits(format, bytes));
    let cover_lost = facts.cover.is_some() && (too_large || tagged.is_none() && copied.is_none());
    lost.extend(cover_lost.then_some(Loss::Cover));
    lost.extend(tags.lost.then_some(Loss::Tags));
    lost.extend(chapters_lost.then_some(Loss::Chapters));
    let bytes = estimate(facts, &sound);
    // Before hours are written for nothing, but only on a length that holds: what another
    // container says can be many times too long. What is not refused here is measured after the run.
    let holds = match &facts.media.container {
        Container::Wav | Container::Mp4 | Container::Matroska => true,
        Container::Other(name) => name == "aiff" || name == "w64",
        _ => false,
    };
    if holds && bytes.is_some_and(|bytes| past_limit(format, bytes.saturating_sub(OVERHEAD))) {
        return Plan::Refuse(Refusal::TooLong);
    }
    lost.extend(sound.lost);

    let mut args: Vec<OsString> = Vec::new();
    let mut add = |values: &[&str]| args.extend(values.iter().map(OsString::from));
    if fed {
        add(&["-f", "ffmetadata", "-i", "pipe:0"]);
    }
    add(&["-map", &format!("0:{}", sound_facts.ff_index)]);
    if let Some(cover) = &copied {
        add(&["-map", &cover.stream]);
    }
    // Ogg keeps its tags on each stream, and the other containers on the file.
    let origin = match facts.media.container {
        Container::Ogg => format!("0:s:a:{chosen}"),
        _ => "0".into(),
    };
    // The first to give a tag wins.
    if !tags.set.is_empty() {
        add(&["-map_metadata", "1"]);
    }
    add(&["-map_metadata", &origin]);
    // Ogg writes what its stream says before what the file says, and the stream would otherwise
    // keep what the source's says: the title of a track would take the place of that of a video.
    if matches!(format, Format::Opus | Format::Ogg) {
        match (fed, &facts.media.container) {
            (true, _) => add(&["-map_metadata:s:a", "1:g"]),
            (false, Container::Ogg) => {}
            (false, _) => add(&["-map_metadata:s:a", "0:g"]),
        }
    }
    if copied.is_none() {
        add(&["-vn"]);
    }
    add(&["-sn", "-dn"]);
    args.extend(sound.args);
    let mut add = |values: &[&str]| args.extend(values.iter().map(OsString::from));
    if copied.is_some() {
        add(&["-c:v", "copy", "-disposition:v", "attached_pic"]);
        // The kind of picture, which ID3 and FLAC read from here.
        add(&["-metadata:s:v", "comment=Cover (front)"]);
    }
    if commented {
        add(&["-map_chapters", "-1"]);
    }
    if !sections.is_empty() {
        add(&["-map_chapters", "1"]);
    }
    if let Some(language) = sound_facts.language.as_deref().filter(|l| is_language(l)) {
        // Set by hand: a metadata file takes the place of what the track says of itself in Opus
        // and OGG, and the muxers of the others write only what is said of the whole file.
        let value = format!("language={language}");
        match format {
            Format::Opus | Format::Ogg => add(&["-metadata:s:a:0", &value]),
            Format::Flac | Format::Mp3 | Format::Aiff => add(&["-metadata", &value]),
            _ => {}
        }
    }
    for name in &tags.dropped {
        add(&["-metadata", &format!("{name}=")]);
    }
    add(&["-threads", "1"]);
    args.extend(muxer_args(format).iter().map(OsString::from));
    Plan::Work(Work {
        lane: Lane::Light,
        lost,
        seconds: facts.media.duration,
        whole: whole(facts, sound_facts.ff_index),
        bytes,
        task: if fed {
            Task::FfmpegFed {
                args,
                tags: tags.set,
                sections,
                picture: tagged,
            }
        } else {
            Task::Ffmpeg(args)
        },
    })
}

/// What becomes of the tags of a source.
struct Tags {
    /// Those to set over what `ffmpeg` carries over.
    set: Vec<(String, String)>,
    /// The names to leave out.
    dropped: Vec<String>,
    /// Some of the usual tags will not be in the new file.
    lost: bool,
}

/// Whether `format`, of sound or of video, has a place for the usual tag `tag`.
fn holds_tag(format: Format, tag: &str) -> bool {
    match format {
        Format::Wav => WAV_TAGS.contains(&tag),
        Format::Mov => !NOT_IN_MOV.contains(&tag),
        _ => true,
    }
}

/// Whether `format` writes the usual tag `tag` where the source calls it `name`, so that it says the
/// same.
fn writes_name(format: Format, name: &str, tag: &str) -> bool {
    use Format::*;
    name.eq_ignore_ascii_case(tag) || !matches!(format, M4a | Alac | Wav | Mp4 | Mov)
}

/// Whether some usual tag of `facts`, carried over by `ffmpeg` as it is, is not in a file of `format`.
pub(super) fn loses_tags(facts: &MediaFacts, format: Format) -> bool {
    facts.tags.iter().any(|(name, _)| {
        usual_tag(name)
            .is_some_and(|tag| !holds_tag(format, tag) || !writes_name(format, name, tag))
    })
}

/// A tag under another name than the usual one gets that name where `format` needs it. What is
/// not ASCII, or has several values, is set from what the reader decoded, as `ffmpeg` copies bytes
/// that are no UTF-8 as they are. Then what `format` has no place for is looked for.
fn tags(facts: &MediaFacts, format: Format) -> Tags {
    let mut set = Vec::new();
    let mut dropped = Vec::new();
    let mut renamed = Vec::new();
    for tag in ["comment", "lyrics", "date", "album_artist"] {
        if facts.tags.iter().any(|(n, _)| n.eq_ignore_ascii_case(tag)) {
            continue;
        }
        let other = facts
            .tags
            .iter()
            .enumerate()
            .filter(|(_, (name, _))| {
                usual_tag(name) == Some(tag)
                    // ID3 writes languages as it read them, Vorbis comments their own names.
                    && match name.contains('-') {
                        true => !matches!(format, Format::Mp3 | Format::Aiff),
                        false => !matches!(format, Format::Flac | Format::Opus | Format::Ogg),
                    }
            })
            // One without a description first.
            .min_by_key(|(_, (name, _))| name.matches('-').count() > 1);
        if let Some((at, (name, value))) = other {
            renamed.push(at);
            set.push((tag.to_string(), value.clone()));
            // `=` would end the name on the command line.
            if name.len() <= LONGEST_NAME && !name.contains('=') {
                dropped.push(name.clone());
            }
        }
    }
    // The reader has the tags of the first stream of an Ogg file only.
    let several = facts.media.container == Container::Ogg && facts.audio.len() > 1;
    for (at, (name, value)) in facts.tags.iter().enumerate() {
        // Several values are one with `;`, and `ffmpeg` carries over the first only.
        let decoded = !value.is_ascii() || value.contains(';');
        if !several && decoded && !renamed.contains(&at) {
            set.push((name.clone(), value.clone()));
        }
    }
    let kept: Vec<bool> = facts
        .tags
        .iter()
        .enumerate()
        .map(|(at, (name, _))| {
            usual_tag(name).is_some_and(|tag| {
                holds_tag(format, tag) && (renamed.contains(&at) || writes_name(format, name, tag))
            })
        })
        .collect();
    // One that says what a kept one says is not lost.
    let said = |tag, value: &String| {
        facts
            .tags
            .iter()
            .zip(&kept)
            .any(|((name, other), &kept)| kept && usual_tag(name) == tag && other == value)
    };
    let lost = facts.tags_cut
        || facts.tags.iter().zip(&kept).any(|((name, value), &kept)| {
            value.contains(char::REPLACEMENT_CHARACTER) || !kept && !said(usual_tag(name), value)
        });
    Tags { set, dropped, lost }
}

/// The Vorbis comments of `chapters`, names and values.
fn chapter_comments(chapters: &[Chapter]) -> Vec<(String, String)> {
    let mut comments = Vec::new();
    for (i, chapter) in chapters.iter().take(MOST_CHAPTERS).enumerate() {
        let name = format!("CHAPTER{:03}", i + 1);
        // A cast from `f64` takes what is below zero for zero.
        let ms = (chapter.start * 1000.0).round() as u64;
        let time = format!(
            "{:02}:{:02}:{:02}.{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        );
        comments.push((name.clone(), time));
        if let Some(title) = &chapter.title {
            comments.push((format!("{name}NAME"), title.clone()));
        }
    }
    comments
}

/// Whether `code` says a language, and can stand on a command line. `und` says none.
fn is_language(code: &str) -> bool {
    (2..=35).contains(&code.len())
        && code != "und"
        && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The length of the sound of `facts` as its container says it, when that can be held against what
/// comes out: a song of one track in a container that counts its samples. A table of an MP3 may be
/// missing, the length of an Ogg may count the time before its first sample, a Matroska or WebM file lasts as long as the longest of its streams, a recording (TS)
/// often begins in the middle of a packet, and the sound of a video may end before its picture.
fn whole(facts: &MediaFacts, stream: i64) -> Option<Whole> {
    // A FLAC cut without encoding keeps the count of the whole in its header, and the chapters of
    // an MP4 may be said to go on past its sound.
    let end_tells = match &facts.media.container {
        Container::Flac => false,
        Container::Mp4 => facts.chapters.is_empty(),
        Container::Wav => true,
        Container::Other(name) if name == "aiff" || name == "w64" => true,
        _ => return None,
    };
    if facts.media.video.is_some() || facts.media.audio.len() != 1 {
        return None;
    }
    Some(Whole {
        seconds: facts.media.duration?,
        stream,
        end_tells,
    })
}

/// The estimate for a file holding `sound`, from the duration; `None` without one worth trusting.
fn estimate(facts: &MediaFacts, sound: &Sound) -> Option<u64> {
    // MP3 and ADTS AAC may not say how long they are, and the figure then made up from the bit rate
    // can be many times too short or too long. A WebM without a duration can also give one far too
    // short, which nothing here tells apart: its estimate stays low.
    if matches!(facts.media.container, Container::Mp3 | Container::Aac)
        || sound.bits_per_second == 0
    {
        return None;
    }
    let bytes = facts.media.duration? * sound.bits_per_second as f64 / 8.0;
    // A cast from `f64` stops at the largest number instead of wrapping.
    let mut bytes = bytes.ceil() as u64;
    // A copy of the only sound of a file cannot be bigger than that file.
    if sound.copied && facts.media.video.is_none() && facts.media.audio.len() == 1 {
        bytes = bytes.min(facts.bytes);
    }
    Some(bytes.saturating_add(OVERHEAD))
}
