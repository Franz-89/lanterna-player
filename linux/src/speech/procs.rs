//! The child processes of the speech features: whisper-server that dies with Lanterna, a
//! cancellable ffmpeg, and a free local port.

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use lanterna_core::speech::process::{ChunkRequest, ManagedChild, extract_chunk_cancellable};
pub use lanterna_core::speech::process::{ExtractError, free_port};

/// Makes the kernel kill the child when its parent goes away, so a crash of Lanterna cannot leave a
/// recognizer or an ffmpeg behind.
///
/// `PR_SET_PDEATHSIG` fires when the *thread* that spawned the child exits, not the process: the
/// worker thread that starts a child must outlive it, or end it first (the worker kills its server
/// when it finishes). If the parent died between the fork and the `prctl` the child ends at once.
fn die_with_parent(cmd: &mut Command) {
    // SAFETY: the closure runs between fork and exec and calls only async-signal-safe functions.
    let parent = unsafe { libc::getpid() };
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(
                libc::PR_SET_PDEATHSIG,
                libc::SIGKILL as libc::c_ulong,
                0,
                0,
                0,
            ) != 0
            {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() != parent {
                libc::_exit(1);
            }
            Ok(())
        });
    }
}

/// A running `whisper-server`. Dropping it kills the process and waits for it.
pub struct Server {
    child: Child,
}

impl Server {
    /// Starts `exe` with `args` and `envs` in its own folder, so that the libraries beside it are
    /// found. Each entry of `envs` sets the variable when `Some` and removes it from the child's
    /// environment when `None`. Its output goes to `log` (or nowhere): an unread pipe would stall it.
    pub fn start(
        exe: &Path,
        args: &[OsString],
        envs: &[(OsString, Option<OsString>)],
        log: Option<File>,
    ) -> io::Result<Server> {
        let mut cmd = Command::new(exe);
        cmd.args(args).stdin(Stdio::null());
        for (key, value) in envs {
            match value {
                Some(value) => cmd.env(key, value),
                None => cmd.env_remove(key),
            };
        }
        if let Some(dir) = exe.parent().filter(|d| !d.as_os_str().is_empty()) {
            cmd.current_dir(dir);
        }
        match log.map(|f| f.try_clone().map(|g| (f, g))) {
            Some(Ok((out, err))) => cmd.stdout(Stdio::from(out)).stderr(Stdio::from(err)),
            _ => cmd.stdout(Stdio::null()).stderr(Stdio::null()),
        };
        die_with_parent(&mut cmd);
        Ok(Server {
            child: cmd.spawn()?,
        })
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
    extract_chunk_cancellable(&request, stop, |cmd| {
        die_with_parent(cmd);
        cmd.spawn()
    })
}

#[cfg(test)]
mod tests;
