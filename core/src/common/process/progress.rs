//! A long ffmpeg run followed through `-progress`: no total limit, only a watch on its advance.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::wait::{Ending, Reaped, Turns};
use super::{
    CANCELLED, DISK_FULL, ENCODER, ENOUGH, MUXER, STALLED, STDERR_LIMIT, STUCK, UNREADABLE,
    WORDLESS, pdeathsig, spawn_adopted,
};
use crate::common::priority;
use crate::common::util::lock;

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
/// What the slowest disk reads and writes in a second, in bytes.
const SLOWEST_BYTES: f64 = 10_000_000.0;

/// How long the slowest disk takes to read, or to write, `bytes`.
pub(crate) fn time_to_read(bytes: u64) -> Duration {
    Duration::from_secs_f64(bytes as f64 / SLOWEST_BYTES)
}

/// The values of `-progress` that show whether the work advances. `out_time_ms` is left out: despite
/// its name it holds microseconds too.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Progress {
    out_time_us: Option<i64>,
    frame: Option<u64>,
    /// The time, in seconds, of the last picture that a filter of the run has written of.
    picture: Option<f64>,
    total_size: Option<u64>,
    /// It is the last report.
    ended: bool,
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
        if line.starts_with("frame:") {
            self.picture = picture_time(line).or(self.picture);
            return;
        }
        let Some((key, value)) = line.trim_end().split_once('=') else {
            return;
        };
        match key {
            "out_time_us" => self.out_time_us = value.parse().ok().or(self.out_time_us),
            "frame" => self.frame = value.parse().ok().or(self.frame),
            "total_size" => self.total_size = value.parse().ok().or(self.total_size),
            "progress" => self.ended = value == "end",
            _ => {}
        }
    }

    /// The seconds written so far.
    fn seconds(&self) -> Option<f64> {
        self.out_time_us.map(|us| us.max(0) as f64 / 1e6)
    }
}

/// The time of a picture, from the line `frame:12   pts:12      pts_time:1` of the filter
/// `metadata`.
fn picture_time(line: &str) -> Option<f64> {
    let (_, time) = line.split_once("pts_time:")?;
    time.trim_end()
        .parse()
        .ok()
        .filter(|time: &f64| time.is_finite())
}

/// The values of a report, and when it came.
#[derive(Debug, Clone, Copy)]
struct Report {
    at: Instant,
    values: Progress,
}

/// When a run that does not advance is given up.
///
/// While it works, `ffmpeg` reports twice a second, also when its encoder hangs: the values then stand
/// still. It says nothing only while it moves the index of the file to the front, once everything is
/// written.
#[derive(Debug, Clone, Copy)]
struct Patience {
    stall: Duration,
    /// The run ends with that move.
    rewrites: bool,
}

impl Patience {
    /// How long a run that has said `seen` may be silent. The move reads and writes the whole file.
    fn silence(&self, seen: &Progress) -> Duration {
        let bytes = match self.rewrites {
            true => 2 * seen.total_size.unwrap_or(0),
            false => 0,
        };
        self.stall + time_to_read(bytes)
    }
}

/// What a run is known to have done, and since when it has not moved.
struct Watch {
    patience: Patience,
    seen: Progress,
    /// When a value changed last.
    moved: Instant,
    /// When a report came last.
    heard: Instant,
    /// When the computer woke last: what came before that says nothing of how long ago it was.
    awake: Instant,
    turns: Turns,
}

impl Watch {
    fn new(patience: Patience, now: Instant) -> Watch {
        Watch {
            patience,
            seen: Progress::default(),
            moved: now,
            heard: now,
            awake: now,
            turns: Turns::new(now),
        }
    }

    /// Begins a turn of the loop, before what came in it is looked at.
    fn turn(&mut self, now: Instant) {
        if self.turns.slept(now) {
            (self.moved, self.heard, self.awake) = (now, now, now);
        }
    }

    /// Takes a report: whether the run stands still for too long.
    fn stands_still(&mut self, Report { at, values }: Report) -> bool {
        // It may have waited in the queue since before a sleep.
        let at = at.max(self.awake);
        self.heard = at;
        if values != self.seen {
            (self.seen, self.moved) = (values, at);
        }
        at.saturating_duration_since(self.moved) >= self.patience.stall
    }

    /// Whether it says nothing for too long.
    fn is_silent(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.heard) >= self.patience.silence(&self.seen)
    }

    /// The output has ended, which counts as an advance: the exit has the whole limit.
    fn output_ended(&mut self, now: Instant) {
        self.moved = now;
    }

    /// Whether the exit takes too long.
    fn does_not_exit(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.moved) >= self.patience.stall
    }
}

/// Sends the values at the end of each report, until the output ends.
fn read_progress(out: ChildStdout, reports: &Sender<Report>) {
    let mut out = BufReader::new(out);
    let mut line = Vec::new();
    let mut progress = Progress::default();
    while out.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
        let picture = progress.picture;
        progress.read(&line);
        // Nothing else is said while pictures are read and nothing is written yet.
        if line.starts_with(b"progress=") || progress.picture != picture {
            let report = Report {
                at: Instant::now(),
                values: progress,
            };
            if reports.send(report).is_err() {
                return;
            }
        }
        line.clear();
    }
}

/// What a run that ended well did not do with all of what it was given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Ended {
    /// Lines of subtitles were left out.
    pub subtitles_lost: bool,
    /// Some of an input could not be decoded or taken apart.
    pub undecoded: bool,
    /// A picture was too large for the output, which is without it.
    pub picture_dropped: bool,
}

impl Ended {
    fn read(&mut self, line: &[u8]) {
        let line = String::from_utf8_lossy(line);
        let says = |words: &[&str]| words.iter().any(|said| line.contains(said));
        // A line that is not UTF-8, in the words of every version, and any other in those of the
        // newer ones.
        self.subtitles_lost |= says(&[
            "Invalid UTF-8 in decoded subtitles",
            "Error decoding subtitles",
        ]);
        // PCM has no packet to lose but a last one cut short.
        self.undecoded |= says(&[
            "] Decoding error: ",
            "] Error submitting packet to decoder: ",
            "] Error during demuxing: ",
        ]) && !line.contains("[dec:pcm_");
        self.picture_dropped |= line.contains("] Picture block too big");
    }
}

/// The longest line looked at; FFmpeg's own are far shorter, but it may quote a tag.
const LINE: usize = 4096;

/// The last `limit` bytes of `err`, read to its end: the reason of a failure comes last. With it,
/// what any of its lines says of an output that is not whole.
fn read_tail(mut err: impl Read, limit: u64) -> (Vec<u8>, Ended) {
    let limit = limit as usize;
    let mut tail = Vec::new();
    let mut ended = Ended::default();
    let mut line = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        match err.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                tail.extend_from_slice(&chunk[..read]);
                for &byte in &chunk[..read] {
                    if byte == b'\n' || byte == b'\r' {
                        ended.read(&line);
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
    ended.read(&line);
    (tail, ended)
}

/// How much of what `ffmpeg` said goes in the log of a failed run.
const LOGGED: usize = 4096;

/// The end of what `ffmpeg` said, as the log has it.
fn logged(said: &[u8]) -> String {
    let end = &said[said.len().saturating_sub(LOGGED)..];
    String::from_utf8_lossy(end).trim_end().to_string()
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

/// What ffmpeg says when a container refuses a stream or its times.
const REFUSED: [&str; 6] = [
    "Could not write header",
    "Could not find tag for codec",
    "Error submitting a packet to the muxer",
    "Error muxing a packet",
    "non monotonically increasing dts",
    "Can't write packet with unknown timestamp",
];
/// The same lines follow these, which are of the disk and not of the file.
const OF_THE_DISK: [&str; 5] = [
    // More than 4 GB on FAT32, as Linux says it.
    "File too large",
    "Input/output error",
    "Permission denied",
    "No such file or directory",
    "Broken pipe",
];

/// The line with which a muxer refused what it was given, when the run failed for that.
fn refused(stderr: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stderr);
    if OF_THE_DISK.iter().any(|words| text.contains(words)) {
        return None;
    }
    text.split(['\r', '\n'])
        .find(|line| REFUSED.iter().any(|words| line.contains(words)))
        .map(str::to_string)
}

/// What `ffmpeg` itself says of any encoder that cannot be opened or gives up, after the encoder's own
/// words. Those differ (AMF: "encoder->Init() failed with error 5"; NVENC: "OpenEncodeSessionEx
/// failed: incompatible client key (21)", also of one session too many; VideoToolbox: "Cannot create
/// compression session: -12903"), and do not tell a busy encoder from one that cannot do the work.
const GAVE_UP: [&str; 4] = [
    "Error while opening encoder",
    "Encoding hardware device setup failed",
    "Error submitting video frame to the encoder",
    "video encoding failed",
];

/// The words of the encoder of a video that could not be opened or gave up, or of what VA-API needs
/// before it: its device, and the filter that uploads the pictures. "Could not open encoder before
/// EOF" is not one: no picture reached it. Nor is a device or a filter of the decoder.
fn encoder_gave_up(stderr: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stderr);
    let mut own = "";
    for line in text.split(['\r', '\n']).filter(|line| !line.is_empty()) {
        let speaker = line.split_once(" @ ").map_or("", |(name, _)| name);
        if speaker.starts_with('[') && speaker.contains("hwupload") {
            return Some(line.to_string());
        }
        if line.contains("for option 'init_hw_device'") {
            return Some(if own.is_empty() { line } else { own }.to_string());
        }
        if line.starts_with("[vost#") && GAVE_UP.iter().any(|words| line.contains(words)) {
            return Some(if own.is_empty() { line } else { own }.to_string());
        }
        own = line;
    }
    None
}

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
/// `total_size` and the picture last written of all stand still for `stall` ([`STALLED`], or [`STUCK`] when the process then does not
/// end), or when `cancel` is set ([`CANCELLED`]). Time asleep does not count. With
/// `+faststart` the silence of the pass that moves the index has the time to read and write the file.
/// `on_time` gets the seconds written so far, each time they grow, on the calling thread.
///
/// `args` are the inputs, the streams and the outputs, paths as [`file_arg`]. The error of a failed
/// run is [`DISK_FULL`] when the volume of an output filled up, [`ENCODER`] and its words when the
/// encoder of a video could not be opened or gave up, [`MUXER`] and its words when a muxer refused a
/// stream or its times, else the last line of stderr, or [`WORDLESS`] and the status. A run whose input
/// could not be read is a failed one however it ends: [`UNREADABLE`] and the reason. One that ends well
/// returns what it could not do all the same.
#[cfg(test)]
pub(crate) fn run_progress(
    program: &Path,
    args: &[OsString],
    stall: Duration,
    cancel: &AtomicBool,
    on_time: &(dyn Fn(f64) + Sync),
) -> Result<Ended, String> {
    run_progress_fed(program, args, &[], stall, cancel, on_time)
}

/// Like [`run_progress_fed`], for a run one of whose filters writes of each picture it is given on
/// the standard output (`metadata=mode=print:file=pipe\:1:direct=1`): `on_picture` gets the time of
/// each and says how long the run may stand still from there, or `None` to end it, which is then
/// [`ENOUGH`].
pub(crate) fn run_progress_seen(
    program: &Path,
    args: &[OsString],
    input: &[Arc<[u8]>],
    stall: Duration,
    cancel: &AtomicBool,
    on_picture: &dyn Fn(f64) -> Option<Duration>,
    on_time: &(dyn Fn(f64) + Sync),
) -> Result<Ended, String> {
    run_ended_by(
        Ending::KILL,
        program,
        args,
        (!input.is_empty()).then(|| parts(input)),
        stall,
        cancel,
        on_picture,
        on_time,
    )
}

/// What writes the standard input of a run, for an argument `pipe:0`.
pub(crate) struct Feed {
    /// Runs on a thread of its own, and ends once a write fails: `ffmpeg` has ended.
    pub write: Box<dyn FnOnce(ChildStdin) + Send>,
    /// Ends what `write` waits for. Called once the run is over, before `write` is waited for.
    pub stop: Box<dyn FnOnce()>,
}

fn parts(input: &[Arc<[u8]>]) -> Feed {
    let input = input.to_vec();
    Feed {
        // It fails only when ffmpeg has ended, which says why itself.
        write: Box::new(move |mut stdin| {
            let _ = input.iter().try_for_each(|part| stdin.write_all(part));
        }),
        stop: Box::new(|| {}),
    }
}

/// Like [`run_progress_seen`], with a standard input that `feed` writes as the run goes.
pub(crate) fn run_progress_feeding(
    program: &Path,
    args: &[OsString],
    feed: Feed,
    stall: Duration,
    cancel: &AtomicBool,
    on_time: &(dyn Fn(f64) + Sync),
) -> Result<Ended, String> {
    let on_picture = |_: f64| Some(stall);
    run_ended_by(
        Ending::KILL,
        program,
        args,
        Some(feed),
        stall,
        cancel,
        &on_picture,
        on_time,
    )
}

/// A run of ffmpeg that writes its output to a pipe, for another run to be fed with. It is ended
/// with its owner.
pub(crate) struct Source {
    child: Arc<Mutex<Reaped>>,
    errors: thread::JoinHandle<(Vec<u8>, Ended)>,
    args: Vec<OsString>,
}

/// Starts `args`, which write to `pipe:1`, and gives what comes out of it.
pub(crate) fn spawn_source(
    program: &Path,
    args: Vec<OsString>,
) -> Result<(Source, ChildStdout), String> {
    let mut cmd = Command::new(program);
    cmd.args(["-nostdin", "-hide_banner", "-v", "error"])
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    pdeathsig::die_with_parent(&mut cmd);
    priority::lower_child(&mut cmd);
    let child =
        spawn_adopted(&mut cmd).map_err(|e| format!("cannot run {}: {e}", program.display()))?;
    let mut child = Reaped::new(child, Ending::KILL);
    let out = child.child().stdout.take().ok_or("no stdout")?;
    let err = child.child().stderr.take().ok_or("no stderr")?;
    let source = Source {
        child: Arc::new(Mutex::new(child)),
        errors: thread::spawn(move || read_tail(err, STDERR_LIMIT)),
        args,
    };
    Ok((source, out))
}

impl Source {
    /// Kills the run from another thread.
    pub fn killer(&self) -> impl FnOnce() + use<> {
        let child = Arc::clone(&self.child);
        move || {
            let _ = lock(&child).child().kill();
        }
    }

    /// Waits for the run, whose output has been read or let go. The error is as that of
    /// [`run_progress_seen`].
    pub fn finish(self) -> Result<(), String> {
        let status = loop {
            let ended = lock(&self.child).child().try_wait();
            match ended.map_err(|e| e.to_string())? {
                Some(status) => break status,
                None => thread::sleep(Duration::from_millis(1)),
            }
        };
        let (stderr, _) = self.errors.join().unwrap_or_default();
        if !status.success() {
            log::warn!(
                "ffmpeg failed ({status:?}): {:?}\n{}",
                self.args,
                logged(&stderr)
            );
        }
        if let Some(reason) = read_error(&stderr, &self.args) {
            return Err(format!("{UNREADABLE}{reason}"));
        }
        if status.success() {
            return Ok(());
        }
        let line = last_line(&stderr);
        Err(if line.is_empty() {
            format!("{WORDLESS}{status})")
        } else {
            line
        })
    }
}

/// Like [`run_progress`], and the parts of `input`, when there are some, are written one after
/// the other to the standard input of ffmpeg, for an argument `pipe:0`.
#[cfg(test)]
pub(crate) fn run_progress_fed(
    program: &Path,
    args: &[OsString],
    input: &[Arc<[u8]>],
    stall: Duration,
    cancel: &AtomicBool,
    on_time: &(dyn Fn(f64) + Sync),
) -> Result<Ended, String> {
    run_progress_seen(
        program,
        args,
        input,
        stall,
        cancel,
        &|_| Some(stall),
        on_time,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_ended_by(
    ending: Ending,
    program: &Path,
    args: &[OsString],
    feed: Option<Feed>,
    stall: Duration,
    cancel: &AtomicBool,
    on_picture: &dyn Fn(f64) -> Option<Duration>,
    on_time: &(dyn Fn(f64) + Sync),
) -> Result<Ended, String> {
    if cancel.load(Ordering::SeqCst) {
        return Err(CANCELLED.into());
    }
    let mut cmd = Command::new(program);
    cmd.args(LEADING)
        .args(args)
        .stdin(match feed {
            None => Stdio::null(),
            Some(_) => Stdio::piped(),
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    pdeathsig::die_with_parent(&mut cmd);
    priority::lower_child(&mut cmd);
    let mut child = Reaped::new(
        spawn_adopted(&mut cmd).map_err(|e| format!("cannot run {}: {e}", program.display()))?,
        ending,
    );
    let out = child.child().stdout.take().ok_or("no stdout")?;
    let err = child.child().stderr.take().ok_or("no stderr")?;
    // On a thread: ffmpeg may not take it all before it has something to say.
    let feeding = feed.and_then(|Feed { write, stop }| {
        let stdin = child.child().stdin.take()?;
        Some((thread::spawn(move || write(stdin)), stop))
    });
    let (send, reports) = mpsc::channel();
    let out_thread = thread::spawn(move || read_progress(out, &send));
    let err_thread = thread::spawn(move || read_tail(err, STDERR_LIMIT));
    let patience = Patience {
        stall,
        rewrites: args.iter().any(|arg| arg == "+faststart"),
    };
    let status = watch(
        child.child(),
        &reports,
        patience,
        cancel,
        on_picture,
        on_time,
    );
    // Ends what `watch` left running, so that the pipes close. The threads of one that does not end go
    // on for as long as it does.
    let ended = child.end();
    let feeding = feeding.map(|(thread, stop)| {
        stop();
        thread
    });
    if !ended {
        return Err(match status {
            Err(error) if error != STALLED => error,
            _ => STUCK.into(),
        });
    }
    let _ = out_thread.join();
    if let Some(feeding) = feeding {
        let _ = feeding.join();
    }
    let (stderr, ended) = err_thread.join().unwrap_or_default();
    let failed = match &status {
        Ok(status) => !status.success(),
        Err(error) => error == STALLED,
    };
    // The error is one line, and the cause is often another.
    if failed {
        log::warn!(
            "ffmpeg failed ({status:?}): {} {args:?}\n{}",
            program.display(),
            logged(&stderr)
        );
    }
    let status = status?;
    if says_disk_full(&stderr) {
        return Err(DISK_FULL.into());
    }
    if let Some(reason) = read_error(&stderr, args) {
        return Err(format!("{UNREADABLE}{reason}"));
    }
    if status.success() {
        return Ok(ended);
    }
    if let Some(words) = encoder_gave_up(&stderr) {
        return Err(format!("{ENCODER}{words}"));
    }
    if let Some(line) = refused(&stderr) {
        return Err(format!("{MUXER}{line}"));
    }
    let line = last_line(&stderr);
    Err(if line.is_empty() {
        format!("{WORDLESS}{status})")
    } else {
        line
    })
}

/// Follows the reports until the child ends; an error leaves it running.
fn watch(
    child: &mut Child,
    reports: &Receiver<Report>,
    patience: Patience,
    cancel: &AtomicBool,
    on_picture: &dyn Fn(f64) -> Option<Duration>,
    on_time: &(dyn Fn(f64) + Sync),
) -> Result<ExitStatus, String> {
    let mut watch = Watch::new(patience, Instant::now());
    let mut told = None;
    let mut seen = None;
    let mut reporting = true;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(CANCELLED.into());
        }
        if reporting {
            let news = reports.recv_timeout(POLL);
            let now = Instant::now();
            watch.turn(now);
            match news {
                Ok(report) => {
                    if watch.stands_still(report) {
                        return Err(STALLED.into());
                    }
                    if let Some(time) = report.values.picture
                        && seen != Some(time)
                    {
                        seen = Some(time);
                        let Some(stall) = on_picture(time) else {
                            return Err(ENOUGH.into());
                        };
                        watch.patience.stall = stall;
                    }
                    if let Some(time) = report.values.seconds()
                        && told.is_none_or(|told| time > told)
                    {
                        told = Some(time);
                        on_time(time);
                    }
                }
                Err(RecvTimeoutError::Timeout) if watch.is_silent(now) => {
                    return Err(STALLED.into());
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    reporting = false;
                    watch.output_ended(now);
                }
            }
        } else {
            let now = Instant::now();
            watch.turn(now);
            // The output has ended, so the exit is a moment away, unless the program hangs.
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => return Ok(status),
                None if watch.does_not_exit(now) => return Err(STALLED.into()),
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
    }
}

#[cfg(test)]
mod tests;
