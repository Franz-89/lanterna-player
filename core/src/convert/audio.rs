//! The plan of a file that becomes sound only.

use std::ffi::OsString;

use super::Refusal;
use super::plan::{Lane, Loss, Plan, Skip, Task, Work};
use super::read::MediaFacts;
use crate::cast::media::Container;

/// Room in an estimate for headers, tags and the padding of an encoder.
const OVERHEAD: u64 = 64 * 1024;
/// How many times its source a WAV is taken to be when the length of the sound is not known:
/// 48 kHz stereo in 16 bits against sound of 32 kbit/s.
const UNKNOWN_GROWTH: u64 = 48;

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
        bytes: pcm_bytes(
            facts.media.duration,
            sound.sample_rate,
            track.channels,
            facts.bytes,
        ),
        task: Task::Ffmpeg(args.map(OsString::from).to_vec()),
    })
}

/// The estimate for 16-bit PCM: from the length of the sound, or else from the size of the source.
fn pcm_bytes(seconds: Option<f64>, rate: u32, channels: u8, source: u64) -> u64 {
    let samples = match seconds {
        // A cast from `f64` stops at the largest number instead of wrapping.
        Some(seconds) if rate > 0 => {
            (seconds * f64::from(rate) * f64::from(channels) * 2.0).ceil() as u64
        }
        _ => source.saturating_mul(UNKNOWN_GROWTH),
    };
    samples.saturating_add(OVERHEAD)
}
