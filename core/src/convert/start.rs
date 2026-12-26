//! What `ffmpeg` says of a file that libmpv does not: how long after it a sound track starts, how wide
//! its samples are, and whether the picture is turned by a matrix.

use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::Failure;
use crate::common::priority;
use crate::common::process::{CANCELLED, children, file_arg, run_stderr_spawned};

#[cfg(test)]
mod tests;

/// A track is late from here on; less is what encoders leave before the first sample.
const LATE: f64 = 0.02;
/// How much of a file `ffmpeg` may read to find where its tracks start, in microseconds and in
/// bytes. By default it stops at 5 seconds or 5 MB, and a track that begins later has no start.
const LOOK: [&str; 4] = ["-analyzeduration", "60M", "-probesize", "100M"];
/// The longest delay believed of a file that does not say how long it is.
const LONGEST: f64 = 3600.0;
const TIMEOUT: Duration = Duration::from_secs(30);

/// What is known of a track beyond what libmpv says.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Said {
    /// How long after the file the track starts; zero when that is not said or is not worth acting
    /// on.
    pub delay: Duration,
    /// The samples take 16 bits or fewer.
    pub up_to_16_bits: bool,
    /// The samples are integers that take more than 24 bits.
    pub over_24_bits: bool,
}

/// Asks about the stream `stream` of `source`.
pub(super) fn ask(
    program: &Path,
    source: &Path,
    stream: i64,
    cancel: &AtomicBool,
) -> Result<Said, Failure> {
    // A file that cannot be read fails in the run that converts it.
    Ok(
        header(program, source, &LOOK, cancel)?.map_or_else(Said::default, |header| Said {
            delay: late(&header, stream),
            up_to_16_bits: up_to_16_bits(&header, stream),
            over_24_bits: over_24_bits(&header, stream),
        }),
    )
}

/// Whether `source` turns or mirrors its picture by a matrix, which `ffmpeg` applies when it
/// encodes.
pub(super) fn has_display_matrix(
    program: &Path,
    source: &Path,
    cancel: &AtomicBool,
) -> Result<bool, Failure> {
    let header = header(program, source, &[], cancel)?.unwrap_or_default();
    // Older versions write the name as one word.
    let header = header.to_ascii_lowercase();
    Ok(header.contains("display matrix") || header.contains("displaymatrix"))
}

/// What `ffmpeg` says that `source` holds, read with the options `look`; `None` when it does not in
/// time. It runs at the priority of the run that converts.
fn header(
    program: &Path,
    source: &Path,
    look: &[&str],
    cancel: &AtomicBool,
) -> Result<Option<String>, Failure> {
    let mut args = vec![OsString::from("-nostdin"), "-hide_banner".into()];
    args.extend(look.iter().map(OsString::from));
    args.push("-i".into());
    args.push(file_arg(source));
    // With no output it ends with an error, after saying what the file holds.
    let said = run_stderr_spawned(program, &args, TIMEOUT, cancel, |command| {
        priority::lower_child(command);
        let child = command.spawn()?;
        children::adopt(&child);
        Ok(child)
    });
    match said {
        Ok(header) => Ok(Some(header)),
        Err(e) if e == CANCELLED => Err(Failure::Cancelled),
        Err(e) => {
            log::warn!("convert: cannot ask what a file holds: {e}");
            Ok(None)
        }
    }
}

/// The line of `header` that describes the stream `stream`.
fn stream_line(header: &str, stream: i64) -> Option<&str> {
    let name = format!("Stream #0:{stream}");
    header.lines().map(str::trim_start).find(|line| {
        line.strip_prefix(&name)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
    })
}

/// Whether the stream has samples of one of `formats`.
fn has_samples(header: &str, stream: i64, formats: &[&str]) -> bool {
    stream_line(header, stream).is_some_and(|line| {
        line.split(", ")
            .any(|part| part.split(' ').next().is_some_and(|f| formats.contains(&f)))
    })
}

fn up_to_16_bits(header: &str, stream: i64) -> bool {
    has_samples(header, stream, &["u8", "u8p", "s16", "s16p"])
}

/// Whether the stream has 32-bit samples of which no fewer bits are said to be used.
fn over_24_bits(header: &str, stream: i64) -> bool {
    has_samples(header, stream, &["s32", "s32p"])
        && stream_line(header, stream).is_some_and(|line| !line.contains(" bit)"))
}

/// The seconds that `header` says the file lasts.
fn length(header: &str) -> Option<f64> {
    let line = duration_line(header)?;
    let said = line.strip_prefix("Duration: ")?.split(',').next()?;
    said.split(':').try_fold(0.0, |sum, part| {
        Some(sum * 60.0 + part.parse::<f64>().ok()?)
    })
}

fn duration_line(header: &str) -> Option<&str> {
    header
        .lines()
        .map(str::trim_start)
        .find(|line| line.starts_with("Duration:"))
}

/// The delay that `header` tells: the start of the stream less that of the file, each 0 when not
/// printed. One past the end of the file is a fault of its times. That end is the one `header` says:
/// libmpv's of a TS is too early until it has read to it.
fn late(header: &str, stream: i64) -> Duration {
    // Digits, a point and a sign, up to what follows.
    let number = |text: &str| {
        let end = text.find(|c: char| !c.is_ascii_digit() && c != '.' && c != '-');
        text[..end.unwrap_or(text.len())].parse::<f64>().ok()
    };
    let after = |line: &str, label: &str| line.split_once(label).and_then(|(_, rest)| number(rest));
    let Some(line) = stream_line(header, stream) else {
        return Duration::ZERO;
    };
    // What is printed as its start is then that of the file, or nothing.
    if line.contains(", 0 channels") {
        log::warn!("convert: a sound track starts too far into its file to tell when");
        return Duration::ZERO;
    }
    let file = duration_line(header)
        .and_then(|line| after(line, ", start: "))
        .unwrap_or(0.0);
    let delay = after(line, ", start ").unwrap_or(0.0) - file;
    Duration::try_from_secs_f64(delay)
        .ok()
        .filter(|_| delay > LATE && delay < length(header).unwrap_or(LONGEST))
        .unwrap_or_default()
}
