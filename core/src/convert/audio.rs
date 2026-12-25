//! The plan of a file that becomes sound only.

use std::ffi::OsString;

use super::Refusal;
use super::plan::{Lane, Loss, Plan, Skip, Task, Work};
use super::read::MediaFacts;
use crate::cast::media::Container;

/// Room in an estimate for headers, tags and the padding of an encoder.
const OVERHEAD: u64 = 64 * 1024;

/// The plan for a WAV of the sound of `facts`: 16-bit PCM from the default track, or the first one.
pub(super) fn wav(facts: &MediaFacts) -> Plan {
    let tracks = &facts.media.audio;
    let chosen = tracks.iter().position(|track| track.default).unwrap_or(0);
    let (Some(track), Some(sound)) = (tracks.get(chosen), facts.audio.get(chosen)) else {
        return Plan::Refuse(Refusal::NoSound);
    };
    // Whatever its samples are.
    if facts.media.container == Container::Wav {
        return Plan::Skip(Skip::SameFormat);
    }
    let lost = [
        (facts.cover.is_some(), Loss::Cover),
        (facts.chapters > 0, Loss::Chapters),
    ];
    let stream = format!("0:{}", sound.ff_index);
    // `-rf64 auto`: past 4 GiB the plain header cannot hold the size.
    #[rustfmt::skip]
    let args = [
        "-map", &stream, "-map_metadata", "0", "-vn", "-sn", "-dn",
        "-c:a", "pcm_s16le", "-threads", "1", "-rf64", "auto", "-f", "wav",
    ];
    Plan::Work(Work {
        lane: Lane::Light,
        lost: lost.iter().filter(|l| l.0).map(|l| l.1).collect(),
        seconds: facts.media.duration,
        bytes: pcm_bytes(facts, sound.sample_rate, track.channels),
        task: Task::Ffmpeg(args.map(OsString::from).to_vec()),
    })
}

/// The estimate for 16-bit PCM of the sound of `facts`, from its duration; `None` without one worth
/// trusting.
fn pcm_bytes(facts: &MediaFacts, rate: u32, channels: u8) -> Option<u64> {
    // MP3 and ADTS AAC may not say how long they are, and the figure then made up from the bit rate
    // can be many times too short or too long. A WebM without a duration can also give one far too
    // short, which nothing here tells apart: its estimate stays low.
    if matches!(facts.media.container, Container::Mp3 | Container::Aac) || rate == 0 {
        return None;
    }
    let samples = facts.media.duration? * f64::from(rate) * f64::from(channels) * 2.0;
    // A cast from `f64` stops at the largest number instead of wrapping.
    Some((samples.ceil() as u64).saturating_add(OVERHEAD))
}
