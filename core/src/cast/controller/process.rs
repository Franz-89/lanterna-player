//! Running ffmpeg and ffprobe: capture with timeout or cancellation, and the wait for the TV's first request.

use super::*;

pub(super) const STDERR_LIMIT: u64 = 64 * 1024;
pub(super) const PROBE_STDERR_LIMIT: u64 = 1024 * 1024;

/// Waits until the server has served a request after `baseline` or `timeout` passes. Returns true
/// when the timeout passed with no request (and nobody cancelled): the TV is not connecting.
pub(crate) fn watch_for_request(
    requests: impl Fn() -> u64,
    baseline: u64,
    timeout: Duration,
    poll: Duration,
    cancelled: impl Fn() -> bool,
) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if cancelled() || requests() > baseline {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        thread::sleep(poll.min(deadline - now));
    }
}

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

/// Drains stdout on a reader thread while the caller owns the child and polls for cancellation.
pub(crate) fn run_pipe_cancellable<T: Send + 'static>(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
    cancel: &AtomicBool,
    read: impl FnOnce(std::process::ChildStdout) -> std::io::Result<T> + Send + 'static,
) -> std::result::Result<T, String> {
    let (status, stdout, stderr) = run_pipes(program, args, timeout, cancel, STDERR_LIMIT, read)?;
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
    run_pipes(
        program,
        args,
        timeout,
        cancel,
        PROBE_STDERR_LIMIT,
        |mut out| std::io::copy(&mut out, &mut std::io::sink()),
    )
    .map(|(_, _, stderr)| stderr)
}

type PipeOutput<T> = (
    std::process::ExitStatus,
    std::result::Result<T, String>,
    String,
);

fn run_pipes<T: Send + 'static>(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
    cancel: &AtomicBool,
    stderr_limit: u64,
    read: impl FnOnce(std::process::ChildStdout) -> std::io::Result<T> + Send + 'static,
) -> std::result::Result<PipeOutput<T>, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot run {}: {e}", program.display()))?;
    crate::cast::children::adopt(&child);
    let out = child.stdout.take().ok_or("no stdout")?;
    let err = child.stderr.take().ok_or("no stderr")?;
    let out_thread = thread::spawn(move || read(out));
    let err_thread = thread::spawn(move || read_stderr(err, stderr_limit));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if cancel.load(Ordering::SeqCst) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(CANCELLED.to_string());
            }
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!("timed out after {} s", timeout.as_secs_f32()));
            }
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(e.to_string());
            }
        }
    };
    let stdout = out_thread
        .join()
        .map_err(|_| "ffmpeg output reader failed".to_string())
        .and_then(|output| output.map_err(|e| e.to_string()));
    let stderr = err_thread.join().unwrap_or_default();
    status.map(|status| (status, stdout, stderr))
}

pub(super) fn read_stderr(mut err: impl Read, limit: u64) -> String {
    let mut bytes = Vec::new();
    let _ = err.by_ref().take(limit).read_to_end(&mut bytes);
    // Keep draining so the process never blocks on a full pipe.
    let _ = std::io::copy(&mut err, &mut std::io::sink());
    String::from_utf8_lossy(&bytes).trim().to_string()
}
