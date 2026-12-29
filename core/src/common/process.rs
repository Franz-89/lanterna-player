//! Running ffmpeg and ffprobe for every feature: capture with a timeout or a cancel flag, and the
//! hook that ties each child to the application.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::common::priority;

pub mod children;
pub(crate) mod pcm;
pub mod pdeathsig;
mod progress;
mod wait;
pub(crate) use progress::{
    Ended, Feed, Source, file_arg, run_progress_feeding, run_progress_seen, spawn_source,
    time_to_read,
};
#[cfg(test)]
pub(crate) use progress::{run_progress, run_progress_fed};
use wait::{Countdown, Ending, Reaped};

pub(crate) const STDERR_LIMIT: u64 = 64 * 1024;
pub(crate) const PROBE_STDERR_LIMIT: u64 = 1024 * 1024;

/// Runs a program to the end, collecting stdout, within `timeout`; the process is killed when it
/// runs out. The error is a short text for the user's log.
pub(crate) fn run_capture(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
) -> std::result::Result<Vec<u8>, String> {
    run_capture_cancellable(program, args, timeout, &AtomicBool::new(false))
}

/// What [`run_capture_cancellable`] says when `cancel` ended the run.
pub(crate) const CANCELLED: &str = "cancelled";
/// How the error of a run that took longer than it may begins.
pub(crate) const TIMED_OUT: &str = "timed out";

/// What [`run_progress_seen`] says when the pictures it reads are enough for its caller.
pub(crate) const ENOUGH: &str = "enough";
/// What [`run_progress_seen`] says when the work stopped advancing.
pub(crate) const STALLED: &str = "stalled";

/// What [`run_progress_seen`] says when the work stopped advancing and the process does not end either: it
/// was left behind, with its output open.
pub(crate) const STUCK: &str = "stuck";

/// What [`run_progress_seen`] says when a volume it was writing to has no room left.
pub(crate) const DISK_FULL: &str = "disk full";

/// What the error of [`run_progress_seen`] starts with when a muxer refused a stream or its times; the
/// words of `ffmpeg` follow.
pub(crate) const MUXER: &str = "muxer: ";

/// What the error of [`run_progress_seen`] starts with when the encoder of a video could not be opened, or
/// gave up later; its words follow.
pub(crate) const ENCODER: &str = "encoder: ";

/// What the error of [`run_progress_seen`] starts with when `ffmpeg` ended without a word, as it does when
/// a driver it has loaded brings it down.
pub(crate) const WORDLESS: &str = "ffmpeg failed (";

/// What the error of [`run_progress_seen`] starts with when an input could not be read to its end; the
/// reason follows.
pub(crate) const UNREADABLE: &str = "unreadable: ";

/// Like [`run_capture`], and the process is killed as soon as `cancel` is set: the error is then [`CANCELLED`].
pub(crate) fn run_capture_cancellable(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
    cancel: &AtomicBool,
) -> std::result::Result<Vec<u8>, String> {
    run_pipe_cancellable(program, args, timeout, cancel, |mut out| {
        let mut bytes = Vec::new();
        out.read_to_end(&mut bytes)?;
        Ok(bytes)
    })
}

/// Like [`run_capture_cancellable`] for background work, at its priority: the program gets `input`
/// on its standard input and one more variable in its environment.
pub(crate) fn run_fed(
    program: &Path,
    args: &[OsString],
    (name, value): (&'static str, &'static str),
    input: Vec<u8>,
    timeout: Duration,
    cancel: &AtomicBool,
) -> std::result::Result<Vec<u8>, String> {
    let read = |mut out: std::process::ChildStdout| {
        let mut bytes = Vec::new();
        out.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    run_pipe_spawned(program, args, timeout, cancel, read, move |cmd| {
        cmd.env(name, value).stdin(Stdio::piped());
        priority::lower_child(cmd);
        let mut child = spawn_adopted(cmd)?;
        if let Some(mut stdin) = child.stdin.take() {
            // A broken pipe is the program giving up, which its status says.
            thread::spawn(move || stdin.write_all(&input));
        }
        Ok(child)
    })
}

/// Drains stdout on a reader thread while the caller owns the child and polls for cancellation.
pub(crate) fn run_pipe_cancellable<T: Send + 'static>(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
    cancel: &AtomicBool,
    read: impl FnOnce(std::process::ChildStdout) -> std::io::Result<T> + Send + 'static,
) -> std::result::Result<T, String> {
    run_pipe_spawned(program, args, timeout, cancel, read, spawn_adopted)
}

/// Like [`run_pipe_cancellable`], and `spawn` starts the prepared command (arguments, `stdin` closed,
/// output piped): the caller adds what its system needs and spawns it.
pub(crate) fn run_pipe_spawned<T: Send + 'static>(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
    cancel: &AtomicBool,
    read: impl FnOnce(std::process::ChildStdout) -> std::io::Result<T> + Send + 'static,
    spawn: impl FnOnce(&mut Command) -> std::io::Result<Child>,
) -> std::result::Result<T, String> {
    let limits = Limits {
        timeout,
        stderr: STDERR_LIMIT,
        ending: Ending::KILL,
    };
    let (status, stdout, stderr) = run_pipes(program, args, limits, cancel, read, spawn)?;
    if status.success() {
        stdout
    } else {
        Err(format!(
            "ffmpeg failed ({status}): {}",
            stderr.lines().next().unwrap_or("")
        ))
    }
}

/// Collects diagnostic output even when the program exits unsuccessfully, discarding stdout.
pub(crate) fn run_stderr_cancellable(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
    cancel: &AtomicBool,
) -> std::result::Result<String, String> {
    run_stderr_spawned(program, args, timeout, cancel, spawn_adopted)
}

/// Like [`run_stderr_cancellable`], and `spawn` starts the prepared command, as for
/// [`run_pipe_spawned`].
pub(crate) fn run_stderr_spawned(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
    cancel: &AtomicBool,
    spawn: impl FnOnce(&mut Command) -> std::io::Result<Child>,
) -> std::result::Result<String, String> {
    let limits = Limits {
        timeout,
        stderr: PROBE_STDERR_LIMIT,
        ending: Ending::KILL,
    };
    run_pipes(
        program,
        args,
        limits,
        cancel,
        |mut out| std::io::copy(&mut out, &mut std::io::sink()),
        spawn,
    )
    .map(|(_, _, stderr)| stderr)
}

/// Starts the command and hands the child to the application's hook (see [`children`]).
fn spawn_adopted(cmd: &mut Command) -> std::io::Result<Child> {
    let child = cmd.spawn()?;
    children::adopt(&child);
    Ok(child)
}

type PipeOutput<T> = (
    std::process::ExitStatus,
    std::result::Result<T, String>,
    String,
);

/// What bounds a run of [`run_pipes`].
struct Limits {
    timeout: Duration,
    /// The bytes of stderr that are kept.
    stderr: u64,
    ending: Ending,
}

fn run_pipes<T: Send + 'static>(
    program: &Path,
    args: &[OsString],
    limits: Limits,
    cancel: &AtomicBool,
    read: impl FnOnce(std::process::ChildStdout) -> std::io::Result<T> + Send + 'static,
    spawn: impl FnOnce(&mut Command) -> std::io::Result<Child>,
) -> std::result::Result<PipeOutput<T>, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    pdeathsig::die_with_parent(&mut cmd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = Reaped::new(
        spawn(&mut cmd).map_err(|e| format!("cannot run {}: {e}", program.display()))?,
        limits.ending,
    );
    let out = child.child().stdout.take().ok_or("no stdout")?;
    let err = child.child().stderr.take().ok_or("no stderr")?;
    let out_thread = thread::spawn(move || read(out));
    let err_thread = thread::spawn(move || read_stderr(err, limits.stderr));
    let mut countdown = Countdown::new(limits.timeout, Instant::now());
    let status = loop {
        match child.child().try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if cancel.load(Ordering::SeqCst) => break Err(CANCELLED.to_string()),
            Ok(None) if countdown.over(Instant::now()) => {
                break Err(format!(
                    "{TIMED_OUT} after {} s",
                    limits.timeout.as_secs_f32()
                ));
            }
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(e) => break Err(e.to_string()),
        }
    };
    // The readers of one that does not end go on for as long as it does.
    if !child.end() {
        return Err(status.err().unwrap_or_else(|| STUCK.into()));
    }
    let stdout = out_thread
        .join()
        .map_err(|_| "ffmpeg output reader failed".to_string())
        .and_then(|output| output.map_err(|e| e.to_string()));
    let stderr = err_thread.join().unwrap_or_default();
    status.map(|status| (status, stdout, stderr))
}

pub(crate) fn read_stderr(mut err: impl Read, limit: u64) -> String {
    let mut bytes = Vec::new();
    let _ = err.by_ref().take(limit).read_to_end(&mut bytes);
    // Keep draining so the process never blocks on a full pipe.
    let _ = std::io::copy(&mut err, &mut std::io::sink());
    String::from_utf8_lossy(&bytes).trim().to_string()
}

#[cfg(test)]
mod tests;
