//! A long ffmpeg run followed through `-progress`: no total limit, only a watch on its advance.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use super::{CANCELLED, DISK_FULL, STALLED, STDERR_LIMIT, UNREADABLE, pdeathsig, spawn_adopted};
use crate::common::priority;

/// What every run starts with: never read the keyboard, say only errors on stderr, report progress
/// on stdout, write over the output.
const LEADING: [&str; 8] = [
    "-nostdin",
    "-hide_banner",
    "-v",
    "error",
    "-progress",
    "pipe:1",
    "-nostats",
    "-y",
];
/// How late a cancel or a stall may be noticed; a report or the end of the output wakes at once.
const POLL: Duration = Duration::from_millis(20);

/// A child that is ended and reaped with its owner, so that no way out of a run leaves it behind.
struct Reaped(Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        // Both do nothing to a child already waited for.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The values of `-progress` that show whether the work advances. `out_time_ms` is left out: despite
/// its name it holds microseconds too.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Progress {
    out_time_us: Option<i64>,
    frame: Option<u64>,
    total_size: Option<u64>,
}

impl Progress {
    /// Takes one `key=value` line. A line without its line break was cut and says nothing, as does
    /// a value that is not a number (`N/A`).
    fn read(&mut self, line: &[u8]) {
        let Some(line) = line
            .strip_suffix(b"\n")
            .and_then(|line| std::str::from_utf8(line).ok())
        else {
            return;
        };
        let Some((key, value)) = line.trim_end().split_once('=') else {
            return;
        };
        match key {
            "out_time_us" => self.out_time_us = value.parse().ok().or(self.out_time_us),
            "frame" => self.frame = value.parse().ok().or(self.frame),
            "total_size" => self.total_size = value.parse().ok().or(self.total_size),
            _ => {}
        }
    }

    /// The seconds written so far.
    fn seconds(&self) -> Option<f64> {
        self.out_time_us.map(|us| us.max(0) as f64 / 1e6)
    }
}

/// Sends the values at the end of each report, until the output ends.
fn read_progress(out: ChildStdout, reports: &Sender<Progress>) {
    let mut out = BufReader::new(out);
    let mut line = Vec::new();
    let mut progress = Progress::default();
    while out.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
        if line.starts_with(b"progress=") {
            if reports.send(progress).is_err() {
                return;
            }
        } else {
            progress.read(&line);
        }
        line.clear();
    }
}

/// What a run that ended well said it could not do with all of what it was given.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Said {
    /// Some of an input could not be decoded or taken apart.
    pub undecoded: bool,
    /// A picture was too large for the output, which is without it.
    pub picture_dropped: bool,
}

impl Said {
    fn read(&mut self, line: &[u8]) {
        let line = String::from_utf8_lossy(line);
        let error = [
            "] Decoding error: ",
            "] Error submitting packet to decoder: ",
            "] Error during demuxing: ",
        ];
        // PCM has no packet to lose but a last one cut short.
        self.undecoded |=
            error.iter().any(|said| line.contains(said)) && !line.contains("[dec:pcm_");
        self.picture_dropped |= line.contains("] Picture block too big");
    }
}

/// The longest line looked at; FFmpeg's own are far shorter, but it may quote a tag.
const LINE: usize = 4096;

/// The last `limit` bytes of `err`, read to its end: the reason of a failure comes last. With it,
/// what any of its lines says of an output that is not whole.
fn read_tail(mut err: impl Read, limit: u64) -> (Vec<u8>, Said) {
    let limit = limit as usize;
    let mut tail = Vec::new();
    let mut said = Said::default();
    let mut line = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        match err.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                tail.extend_from_slice(&chunk[..read]);
                for &byte in &chunk[..read] {
                    if byte == b'\n' || byte == b'\r' {
                        said.read(&line);
                        line.clear();
                    } else if line.len() < LINE {
                        line.push(byte);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
        if tail.len() > 2 * limit {
            tail.drain(..tail.len() - limit);
        }
    }
    tail.drain(..tail.len().saturating_sub(limit));
    said.read(&line);
    (tail, said)
}

/// The last line with something on it, unchanged: it may name a path.
fn last_line(text: &[u8]) -> String {
    String::from_utf8_lossy(text)
        .split(['\r', '\n'])
        .rfind(|line| !line.trim().is_empty())
        .unwrap_or("")
        .to_string()
}

/// `file:<absolute path>`, so that ffmpeg takes no name for an option or a protocol. An absolute
/// path is kept as it is: making it absolute again would drop a trailing dot on Windows.
pub(crate) fn file_arg(path: &Path) -> OsString {
    let mut arg = OsString::from("file:");
    match std::path::absolute(path) {
        Ok(absolute) if !path.is_absolute() => arg.push(absolute),
        _ => arg.push(path),
    }
    arg
}

/// Whether a line of `stderr` ends with what the system says of a volume with no room. It is rarely
/// the last one: closing the file and the run itself have their own.
fn says_disk_full(stderr: &[u8]) -> bool {
    String::from_utf8_lossy(stderr)
        .split(['\r', '\n'])
        .map(str::trim_end)
        .any(|line| {
            line.ends_with("No space left on device") || line.ends_with("Disk quota exceeded")
        })
}

/// What ffmpeg says of an input whose content is damaged, not of one that cannot be read.
const DAMAGED: [&str; 3] = [
    "Invalid data found when processing input",
    "Cannot allocate memory",
    "Not yet implemented in FFmpeg, patches welcome",
];

/// Why an input could not be read, from the line ffmpeg says it with. It takes such an error for the
/// end of the input and may end well. FFmpeg 6.1 and later say it as
/// `[in#…] Error during demuxing: <reason>`, earlier ones as `<input>: <reason>`, the input being the
/// argument after `-i`: the whole of it, whatever words its name holds.
fn read_error(stderr: &[u8], args: &[OsString]) -> Option<String> {
    let inputs: Vec<&[u8]> = args
        .windows(2)
        .filter(|pair| pair[0] == "-i")
        .map(|pair| pair[1].as_encoded_bytes())
        .collect();
    let reason = |line: &[u8]| {
        let said = if line.starts_with(b"[in#") {
            let line = String::from_utf8_lossy(line);
            line.split_once("] Error during demuxing: ")?.1.to_string()
        } else {
            let after = inputs
                .iter()
                .find_map(|&input| line.strip_prefix(input)?.strip_prefix(b": "))?;
            String::from_utf8_lossy(after).into_owned()
        };
        let said = said.trim_end();
        (!DAMAGED.contains(&said)).then(|| said.to_string())
    };
    stderr.split(|&b| b == b'\r' || b == b'\n').find_map(reason)
}

/// Runs ffmpeg to the end. No total limit: it is stopped when `out_time_us`, `frame` and
/// `total_size` all stand still for `stall` ([`STALLED`]), or when `cancel` is set ([`CANCELLED`]).
/// `on_time` gets the seconds written so far, each time they grow, on the calling thread.
///
/// `args` are the inputs, the streams and the outputs, paths as [`file_arg`]. The error of a failed
/// run is [`DISK_FULL`] when the volume of an output filled up, else the last line of stderr. A run
/// whose input could not be read is a failed one however it ends: [`UNREADABLE`] and the reason.
/// One that ends well returns what it could not do all the same.
pub(crate) fn run_progress(
    program: &Path,
    args: &[OsString],
    stall: Duration,
    cancel: &AtomicBool,
    on_time: &(dyn Fn(f64) + Sync),
) -> Result<Said, String> {
    run_progress_fed(program, args, &[], stall, cancel, on_time)
}

/// Like [`run_progress`], and the parts of `input`, when there are some, are written one after
/// the other to the standard input of ffmpeg, for an argument `pipe:0`.
pub(crate) fn run_progress_fed(
    program: &Path,
    args: &[OsString],
    input: &[Arc<[u8]>],
    stall: Duration,
    cancel: &AtomicBool,
    on_time: &(dyn Fn(f64) + Sync),
) -> Result<Said, String> {
    if cancel.load(Ordering::SeqCst) {
        return Err(CANCELLED.into());
    }
    let mut cmd = Command::new(program);
    cmd.args(LEADING)
        .args(args)
        .stdin(match input {
            [] => Stdio::null(),
            _ => Stdio::piped(),
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    pdeathsig::die_with_parent(&mut cmd);
    priority::lower_child(&mut cmd);
    let mut child = Reaped(
        spawn_adopted(&mut cmd).map_err(|e| format!("cannot run {}: {e}", program.display()))?,
    );
    let out = child.0.stdout.take().ok_or("no stdout")?;
    let err = child.0.stderr.take().ok_or("no stderr")?;
    // On a thread: ffmpeg may not take it all before it has something to say.
    let feeding = child.0.stdin.take().map(|mut stdin| {
        let input = input.to_vec();
        // It fails only when ffmpeg has ended, which says why itself.
        thread::spawn(move || input.iter().try_for_each(|part| stdin.write_all(part)))
    });
    let (send, reports) = mpsc::channel();
    let out_thread = thread::spawn(move || read_progress(out, &send));
    let err_thread = thread::spawn(move || read_tail(err, STDERR_LIMIT));
    let status = watch(&mut child.0, &reports, stall, cancel, on_time);
    // Ends what `watch` left running, so that the pipes close.
    drop(child);
    let _ = out_thread.join();
    if let Some(feeding) = feeding {
        let _ = feeding.join();
    }
    let (stderr, said) = err_thread.join().unwrap_or_default();
    let status = status?;
    if says_disk_full(&stderr) {
        return Err(DISK_FULL.into());
    }
    if let Some(reason) = read_error(&stderr, args) {
        return Err(format!("{UNREADABLE}{reason}"));
    }
    if status.success() {
        return Ok(said);
    }
    let line = last_line(&stderr);
    Err(if line.is_empty() {
        format!("ffmpeg failed ({status})")
    } else {
        line
    })
}

/// Follows the reports until the child ends; an error leaves it running.
fn watch(
    child: &mut Child,
    reports: &Receiver<Progress>,
    stall: Duration,
    cancel: &AtomicBool,
    on_time: &(dyn Fn(f64) + Sync),
) -> Result<ExitStatus, String> {
    let mut seen = Progress::default();
    let mut moved = Instant::now();
    let mut told = None;
    let mut reporting = true;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(CANCELLED.into());
        }
        if reporting {
            match reports.recv_timeout(POLL) {
                Ok(progress) if progress != seen => {
                    seen = progress;
                    moved = Instant::now();
                    if let Some(time) = progress.seconds()
                        && told.is_none_or(|told| time > told)
                    {
                        told = Some(time);
                        on_time(time);
                    }
                }
                Ok(_) => {}
                // Judged only with no report waiting: a slow `on_time` or a thread that was not
                // scheduled leaves newer ones queued.
                Err(RecvTimeoutError::Timeout) if moved.elapsed() >= stall => {
                    return Err(STALLED.into());
                }
                Err(RecvTimeoutError::Timeout) => {}
                // The end of the output counts as an advance: the exit has the whole limit.
                Err(RecvTimeoutError::Disconnected) => {
                    reporting = false;
                    moved = Instant::now();
                }
            }
        } else {
            // The output has ended, so the exit is a moment away, unless the program hangs.
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => return Ok(status),
                None if moved.elapsed() >= stall => return Err(STALLED.into()),
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
    }
}

#[cfg(test)]
mod tests;
