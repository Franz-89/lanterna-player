//! The ffmpeg arguments that decode one audio stream to 16 kHz mono 16-bit PCM, the format the
//! recognition and the subtitle timing read.

use std::ffi::{OsStr, OsString};

/// Sample rate of the decoded audio.
pub(crate) const SAMPLE_RATE: usize = 16_000;

/// What the decoded audio is for; the two uses cut the audio at different places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PcmUse {
    /// A chunk for the recognition: cut on the input, nothing but the audio stream kept, a missing
    /// stream gives no audio instead of an error.
    Chunk,
    /// A whole track for the subtitle timing: cut on the output, resampled so that gaps keep their
    /// length, without the metadata of the file.
    Track,
}

/// The arguments up to the codec, for `duration` seconds from `start` of the stream `map` (an ffmpeg
/// stream specifier such as `0:a:1`) of `input`. The caller adds the output format and where it goes
/// (`-f wav -`, `-f s16le pipe:1`).
pub(crate) fn pcm_args(
    input: &OsStr,
    start: f64,
    duration: f64,
    map: &str,
    kind: PcmUse,
) -> Vec<OsString> {
    fn add(args: &mut Vec<OsString>, items: &[&str]) {
        args.extend(items.iter().map(OsString::from));
    }
    let mut args: Vec<OsString> = Vec::new();
    let seconds = |v: f64| format!("{:.3}", if kind == PcmUse::Chunk { v.max(0.0) } else { v });
    match kind {
        PcmUse::Chunk => {
            add(
                &mut args,
                &["-nostdin", "-hide_banner", "-loglevel", "error"],
            );
            add(
                &mut args,
                &["-ss", &seconds(start), "-t", &seconds(duration), "-i"],
            );
            args.push(input.to_owned());
            add(
                &mut args,
                &["-map", &format!("{map}?"), "-vn", "-sn", "-dn"],
            );
            add(
                &mut args,
                &["-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"],
            );
        }
        PcmUse::Track => {
            add(
                &mut args,
                &["-nostdin", "-v", "error", "-ss", &seconds(start), "-i"],
            );
            args.push(input.to_owned());
            add(&mut args, &["-t", &seconds(duration), "-map", map]);
            add(&mut args, &["-ac", "1", "-ar", "16000"]);
            add(
                &mut args,
                &["-af", "aresample=async=1:first_pts=0", "-c:a", "pcm_s16le"],
            );
            add(&mut args, &["-map_metadata", "-1"]);
        }
    }
    args
}

#[cfg(test)]
mod tests;
