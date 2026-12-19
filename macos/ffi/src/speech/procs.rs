//! The child processes of the speech features: whisper-server that dies with Lanterna, a
//! cancellable ffmpeg, and a free local port.

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use lanterna_core::speech::process::{ChunkRequest, ManagedChild, extract_chunk_cancellable};
pub use lanterna_core::speech::process::{
    ExtractError, PORT_ATTEMPTS, PortStartError, confirm_port_is_ours, generate_api_key,
    start_with_fresh_port,
};

/// When the process `pid` started, as `ps` words it (one-second resolution), or `None` when there is
/// no such process. A pid that was reused by another process has another start time.
fn process_start(pid: u32) -> Option<String> {
    let out = Command::new("/bin/ps")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    // Only the line end goes: `ps` pads the text, and the shell's command substitution keeps the padding.
    let text = String::from_utf8_lossy(&out.stdout)
        .trim_end_matches(['\n', '\r'])
        .to_string();
    (out.status.success() && !text.trim().is_empty()).then_some(text)
}

/// The shell script of the watchdog: waits until Lanterna (`parent`) or the child is gone, then kills
/// the child with SIGKILL, but only while `child` still is the process that started at `start`. A pid
/// that was reused by an unrelated process is left alone, and the loop ends when it notices.
fn watchdog_script(parent: u32, child: u32, start: &str) -> String {
    let same = format!("[ \"$(LC_ALL=C /bin/ps -o lstart= -p {child} 2>/dev/null)\" = '{start}' ]");
    format!(
        "while kill -0 {parent} 2>/dev/null && {same}; do sleep 1; done; {same} && kill -9 {child} 2>/dev/null"
    )
}

/// Makes a child end with Lanterna, so that a crash or a forced quit cannot leave a recognizer or an
/// ffmpeg behind. macOS has no "die with the parent" flag: a small watchdog shell, detached from the
/// app, kills the child as soon as Lanterna is gone.
fn die_with_parent(child: &Child) {
    let Some(start) = process_start(child.id()) else {
        // Already gone: nothing to watch, and its pid may be reused at any time.
        return;
    };
    let script = watchdog_script(std::process::id(), child.id(), &start);
    let _ = Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|mut watchdog| {
            // Reaped once it ends; it only ends after the child or Lanterna is gone.
            let _ = std::thread::Builder::new()
                .name("lanterna-speech-watchdog".into())
                .spawn(move || {
                    let _ = watchdog.wait();
                });
        });
}

/// A running `whisper-server`. Dropping it kills the process and waits for it.
pub struct Server {
    child: Child,
}

impl Server {
    /// Starts `exe` with `args` in its own folder, so that the libraries beside it are found. Its
    /// output goes to `log` (or nowhere): an unread pipe would stall it.
    pub fn start(exe: &Path, args: &[OsString], log: Option<File>) -> io::Result<Server> {
        let mut cmd = Command::new(exe);
        cmd.args(args).stdin(Stdio::null());
        if let Some(dir) = exe.parent().filter(|d| !d.as_os_str().is_empty()) {
            cmd.current_dir(dir);
        }
        match log.map(|f| f.try_clone().map(|g| (f, g))) {
            Some(Ok((out, err))) => cmd.stdout(Stdio::from(out)).stderr(Stdio::from(err)),
            _ => cmd.stdout(Stdio::null()).stderr(Stdio::null()),
        };
        let child = cmd.spawn()?;
        die_with_parent(&child);
        Ok(Server { child })
    }

    /// Kills the process now and waits for it on a thread of its own, so the caller never blocks on
    /// a child that is slow to die (stuck in uninterruptible I/O). The kernel reaps it whenever it
    /// can; the thread only collects the exit status.
    pub fn kill_detached(mut self) {
        let _ = self.child.kill();
        let spawned = std::thread::Builder::new()
            .name("lanterna-speech-reaper".into())
            .spawn(move || drop(self));
        if let Err(e) = spawned {
            // The closure (and the server in it) was dropped on this thread: it waited there.
            log::warn!("speech: cannot start the reaper thread: {e}");
        }
    }

    /// The process has ended (crashed or was killed).
    pub fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// The process id, for tests.
    #[cfg(test)]
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl ManagedChild for Server {
    // Killed on a thread of its own: the window's thread never waits for a child that is slow to die.
    const WAITS_FOR_EXIT: bool = false;

    fn exited(&mut self) -> bool {
        Server::exited(self)
    }

    fn kill(self) {
        self.kill_detached();
    }
}

/// Where the running server of a session lives (see [`lanterna_core::speech::process::ServerSlot`]).
pub type ServerSlot = lanterna_core::speech::process::ServerSlot<Server>;

/// Extracts one chunk as 16 kHz mono WAV with ffmpeg, which is killed as soon as `stop` is set.
pub fn extract_chunk(
    ffmpeg: &Path,
    media: &Path,
    start: f64,
    duration: f64,
    audio_index: u32,
    stop: &AtomicBool,
    timeout: Duration,
) -> Result<Vec<u8>, ExtractError> {
    let request = ChunkRequest {
        ffmpeg,
        media,
        start,
        duration,
        audio_index,
        timeout,
    };
    // A chunk takes seconds and ends when its pipe closes: no watchdog is needed.
    extract_chunk_cancellable(&request, stop, |cmd| cmd.spawn())
}

#[cfg(test)]
mod tests;
