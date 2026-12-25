//! How long after its file a sound track starts, which libmpv does not say: `ffmpeg` does, in
//! what it prints of a file.

use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::Failure;
use crate::common::process::{CANCELLED, file_arg, run_stderr_cancellable};

#[cfg(test)]
mod tests;

/// A track is late from here on; less is what encoders leave before the first sample.
const LATE: f64 = 0.02;
/// The longest delay believed of a file that does not say how long it is.
const LONGEST: f64 = 3600.0;
const TIMEOUT: Duration = Duration::from_secs(30);

/// How long after `source` its stream `stream` starts; zero when that is not said or is not worth
/// acting on. `duration` is that of the file, past which a delay is a fault of its times.
pub(super) fn delay(
    program: &Path,
    source: &Path,
    stream: i64,
    duration: Option<f64>,
    cancel: &AtomicBool,
) -> Result<Duration, Failure> {
    let mut args: Vec<OsString> = ["-nostdin", "-hide_banner", "-i"]
        .map(OsString::from)
        .to_vec();
    args.push(file_arg(source));
    // With no output it ends with an error, after saying what the file holds.
    match run_stderr_cancellable(program, &args, TIMEOUT, cancel) {
        Ok(header) => Ok(late(&header, stream, duration)),
        Err(e) if e == CANCELLED => Err(Failure::Cancelled),
        // A file that cannot be read fails in the run that converts it.
        Err(e) => {
            log::warn!("convert: cannot ask when a track starts: {e}");
            Ok(Duration::ZERO)
        }
    }
}

/// The delay that `header` tells: the start of the stream less that of the file, each 0 when not
/// printed.
fn late(header: &str, stream: i64, duration: Option<f64>) -> Duration {
    // Digits, a point and a sign, up to what follows.
    let number = |text: &str| {
        let end = text.find(|c: char| !c.is_ascii_digit() && c != '.' && c != '-');
        text[..end.unwrap_or(text.len())].parse::<f64>().ok()
    };
    let after = |line: &str, label: &str| line.split_once(label).and_then(|(_, rest)| number(rest));
    let name = format!("Stream #0:{stream}");
    let mut file = 0.0;
    for line in header.lines().map(str::trim_start) {
        if line.starts_with("Duration:") {
            file = after(line, ", start: ").unwrap_or(0.0);
        }
        let ours = line
            .strip_prefix(&name)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()));
        if ours {
            let delay = after(line, ", start ").unwrap_or(0.0) - file;
            return Duration::try_from_secs_f64(delay)
                .ok()
                .filter(|_| delay > LATE && delay < duration.unwrap_or(LONGEST))
                .unwrap_or_default();
        }
    }
    Duration::ZERO
}
