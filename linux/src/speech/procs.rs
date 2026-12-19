//! The child processes of the speech features: whisper-server that dies with Lanterna, a
//! cancellable ffmpeg, and a free local port.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use lanterna_core::speech::whisper::chunk_wav_args;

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

/// A free TCP port on the loopback interface.
pub fn free_port() -> io::Result<u16> {
    Ok(std::net::TcpListener::bind(("127.0.0.1", 0))?
        .local_addr()?
        .port())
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

/// Where the running server of a session lives, so that another thread can kill it: killing it
/// makes the request in progress fail at once.
#[derive(Default)]
pub struct ServerSlot(Mutex<Option<Server>>);

impl ServerSlot {
    pub fn set(&self, server: Server) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(server);
    }

    /// Takes the server out and kills it. The lock is free again before the process is waited for,
    /// and the wait happens on another thread: this is called from the window's thread.
    pub fn kill(&self) {
        let server = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(server) = server {
            server.kill_detached();
        }
    }

    /// Takes the server out, kills it and waits until its process has exited, so that the model
    /// file it had open is free (a file about to be deleted).
    pub fn stop_and_wait(&self) {
        let server = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(server);
    }

    #[cfg(test)]
    pub fn is_running(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// The server is gone or has died.
    pub fn exited(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
            .is_none_or(Server::exited)
    }
}

/// Why [`extract_chunk`] did not give audio.
#[derive(Debug, PartialEq, Eq)]
pub enum ExtractError {
    Stopped,
    /// ffmpeg could not run or failed; the text is for the log.
    Failed(String),
    /// ffmpeg ran, but this part has no sound (past the end, or no audio stream).
    Empty,
}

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
    let args = chunk_wav_args(&media.to_string_lossy(), start, duration, audio_index);
    let mut cmd = Command::new(ffmpeg);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    die_with_parent(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| ExtractError::Failed(format!("cannot run {}: {e}", ffmpeg.display())))?;
    let mut out = child
        .stdout
        .take()
        .ok_or_else(|| ExtractError::Failed("no stdout".into()))?;
    let reader = std::thread::spawn(move || {
        let mut wav = Vec::new();
        let _ = out.read_to_end(&mut wav);
        wav
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        if stop.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            return Err(ExtractError::Stopped);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(ExtractError::Failed("ffmpeg timed out".into()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => return Err(ExtractError::Failed(e.to_string())),
        }
    };
    let wav = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(ExtractError::Failed(format!("ffmpeg failed ({status})")));
    }
    // A WAV header alone is 44 bytes.
    if wav.len() <= 44 {
        Err(ExtractError::Empty)
    } else {
        Ok(wav)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alive(pid: u32) -> bool {
        // SAFETY: signal 0 only checks that the process exists.
        unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
    }

    #[test]
    fn killing_the_slot_does_not_wait_for_the_process() {
        // A signal the process ignores cannot stop `kill`, but SIGKILL still ends it; the call returns
        // at once whatever the process does.
        let slot = ServerSlot::default();
        slot.set(Server::start(Path::new("/bin/sleep"), &["30".into()], &[], None).unwrap());
        let began = Instant::now();
        slot.kill();
        assert!(began.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_free_port_can_be_bound_again() {
        let port = free_port().unwrap();
        assert!(port > 0);
        assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok());
    }

    #[test]
    fn a_missing_ffmpeg_is_a_failure_not_a_panic() {
        let stop = AtomicBool::new(false);
        let err = extract_chunk(
            Path::new("/no/such/ffmpeg"),
            Path::new("a.mkv"),
            0.0,
            30.0,
            0,
            &stop,
            Duration::from_secs(1),
        );
        assert!(matches!(err, Err(ExtractError::Failed(text)) if text.contains("cannot run")));
    }

    #[test]
    fn a_stopped_extraction_kills_ffmpeg_at_once() {
        // `sleep` stands in for an ffmpeg that takes long.
        let stop = AtomicBool::new(true);
        let began = Instant::now();
        let err = extract_chunk(
            Path::new("/bin/sleep"),
            Path::new("a.mkv"),
            0.0,
            30.0,
            0,
            &stop,
            Duration::from_secs(60),
        );
        assert_eq!(err, Err(ExtractError::Stopped));
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    /// A long-running program stands in for the server: it must end when the slot is killed.
    #[test]
    fn killing_the_slot_ends_the_process_and_a_dead_one_is_noticed() {
        let args: Vec<OsString> = vec!["30".into()];
        let slot = ServerSlot::default();
        assert!(slot.exited(), "an empty slot counts as gone");
        let server = Server::start(Path::new("/bin/sleep"), &args, &[], None).unwrap();
        let pid = server.pid();
        slot.set(server);
        assert!(slot.is_running() && !slot.exited() && alive(pid));
        slot.kill();
        assert!(!slot.is_running());
        // Reaped by a thread of its own, so it takes a moment.
        let gone = Instant::now() + Duration::from_secs(5);
        while alive(pid) && Instant::now() < gone {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(pid), "the process was killed and reaped");

        // A process that ends by itself is seen as exited.
        slot.set(Server::start(Path::new("/bin/sleep"), &["0".into()], &[], None).unwrap());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !slot.exited() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(slot.exited());
        slot.kill();
    }
}
