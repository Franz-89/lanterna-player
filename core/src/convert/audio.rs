//! The plan of a file that becomes sound only, and the `ffmpeg` arguments of a sound track.

use std::ffi::OsString;

use super::plan::{Lane, Loss, Plan, Skip, Task, Work};
use super::read::{AudioFacts, MediaFacts};
use super::{Choice, Format, Quality, Refusal};
use crate::cast::media::{AudioCodec, Container};

#[cfg(test)]
mod tests;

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

/// The sound of one output: what `ffmpeg` is asked for it, and what that means.
pub(crate) struct Sound {
    /// The options of the sound stream, for an output; no mapping and no muxer.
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
    let high = choice.quality == Quality::High;
    let copied = match format {
        Format::Mp3 => high && *codec == AudioCodec::Mp3,
        Format::M4a => high && *codec == AudioCodec::Aac,
        Format::Opus => high && *codec == AudioCodec::Opus,
        Format::Ogg => high && *codec == AudioCodec::Vorbis,
        Format::Flac => *codec == AudioCodec::Flac,
        Format::Alac => is_alac(codec),
        Format::Wav | Format::Aiff => track.codec_name == pcm,
        _ => false,
    };

    let channels = match channels {
        0 => 2,
        known => known,
    };
    let most = match format {
        Format::Mp3 => 2,
        Format::M4a | Format::Opus | Format::Flac | Format::Alac => 8,
        _ => u8::MAX,
    };
    let out = if copied { channels } else { channels.min(most) };
    let rate = if copied {
        track.sample_rate
    } else {
        output_rate(format, track.sample_rate)
    };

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
            }
            Format::M4a => {
                add("-c:a", "aac");
                add("-b:a", &kilobits([256, 192, 128][level], out));
            }
            Format::Opus => {
                add("-c:a", "libopus");
                add("-b:a", &kilobits([192, 128, 80][level], out));
            }
            Format::Ogg => {
                add("-c:a", "libvorbis");
                add("-q:a", ["8", "6", "3"][level]);
            }
            Format::Flac => {
                add("-c:a", "flac");
                add("-compression_level", "5");
                // Without it a decoder of a lossy source gives 24 bits of noise to keep.
                add("-sample_fmt", if wide { "s32" } else { "s16" });
            }
            Format::Alac => {
                add("-c:a", "alac");
                add("-sample_fmt", if wide { "s32p" } else { "s16p" });
            }
            _ => add("-c:a", pcm),
        }
        if rate != track.sample_rate {
            add("-ar", &rate.to_string());
        }
        if out < channels {
            add("-ac", &out.to_string());
        }
        if let Some(layout) = layout(format, out) {
            add("-filter:a", &format!("aformat=channel_layouts={layout}"));
        }
    }

    let level = choice.quality as usize;
    // For stereo.
    let kilobits_of_two = match format {
        Format::Mp3 => Some([260, 200, 140][level]),
        Format::M4a => Some([256, 192, 128][level]),
        Format::Opus => Some([192, 128, 80][level]),
        Format::Ogg => Some([256, 192, 112][level]),
        _ => None,
    };
    let bits_per_second = match kilobits_of_two {
        Some(of_two) => of_two * 500 * u64::from(out),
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
        lost: (out < channels)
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

/// The layout to ask for `channels` where the encoder would not take another of as many: `libopus`
/// refuses 5.1 with the speakers at the sides, and ALAC drops channels of a layout it lacks.
fn layout(format: Format, channels: u8) -> Option<&'static str> {
    let layouts = match format {
        Format::Opus => ["3.0", "quad", "5.0", "5.1", "6.1", "7.1"],
        Format::Alac => ["3.0", "4.0", "5.0", "5.1", "6.1(back)", "7.1(wide)"],
        _ => return None,
    };
    layouts.get(usize::from(channels).checked_sub(3)?).copied()
}

fn is_alac(codec: &AudioCodec) -> bool {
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

/// The plan for the sound of `facts` in the sound format of `choice`: that of the default track, or
/// the first one.
pub(super) fn plan(facts: &MediaFacts, choice: Choice) -> Plan {
    let tracks = &facts.media.audio;
    let chosen = tracks.iter().position(|track| track.default).unwrap_or(0);
    let (Some(track), Some(sound_facts)) = (tracks.get(chosen), facts.audio.get(chosen)) else {
        return Plan::Refuse(Refusal::NoSound);
    };
    let format = choice.format;
    if already(facts, &track.codec, format)
        && (choice.quality == Quality::High || format.lossless())
    {
        return Plan::Skip(Skip::SameFormat);
    }
    let sound = sound_args(sound_facts, &track.codec, track.channels, choice, format);
    // The muxers of FLAC, OGG (Vorbis) and WAV write no chapters.
    let chapters_lost =
        facts.chapters > 0 && matches!(format, Format::Flac | Format::Ogg | Format::Wav);
    let mut lost = Vec::new();
    lost.extend(facts.cover.is_some().then_some(Loss::Cover));
    lost.extend(chapters_lost.then_some(Loss::Chapters));
    let bytes = estimate(facts, &sound);
    lost.extend(sound.lost);

    let stream = format!("0:{}", sound_facts.ff_index);
    let mapping = ["-map", &stream, "-map_metadata", "0", "-vn", "-sn", "-dn"];
    let mut args: Vec<OsString> = mapping.map(OsString::from).to_vec();
    args.extend(sound.args);
    args.extend(["-threads", "1"].map(OsString::from));
    args.extend(muxer_args(format).iter().map(OsString::from));
    Plan::Work(Work {
        lane: Lane::Light,
        lost,
        seconds: facts.media.duration,
        bytes,
        task: Task::Ffmpeg(args),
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
