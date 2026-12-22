//! The parts of the speech child processes that every application shares: the slot that holds the
//! one running recognition server, a free loopback port, and the cancellable extraction of an
//! audio chunk with ffmpeg. How a child is kept from outliving Lanterna is the application's: it
//! gives a [`TiedChild`] whatever ties the process to the app, and the `spawn` argument of
//! [`extract_chunk_cancellable`].

use std::ffi::OsString;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::model_policy::{Gpu, GpuInfo, Placement};
use super::whisper::chunk_wav_args;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A free TCP port on the loopback interface.
pub fn free_port() -> io::Result<u16> {
    Ok(std::net::TcpListener::bind(("127.0.0.1", 0))?
        .local_addr()?
        .port())
}

/// Why one try of [`start_with_fresh_port`] did not give a server.
#[derive(Debug, PartialEq, Eq)]
pub enum PortStartError<E> {
    /// The port was taken by someone else between choosing it and the child's own bind (the child
    /// quit, or the port is not held by it): another port is tried.
    PortTaken,
    /// Any other failure; the start is not repeated.
    Failed(E),
    /// No free port could be found at all.
    NoPort,
}

/// How many ports [`start_with_fresh_port`] tries.
pub const PORT_ATTEMPTS: u32 = 3;

/// Runs `start(port)` on a fresh free port, and again on another one (up to `attempts` tries) while it
/// answers [`PortStartError::PortTaken`]. The port is chosen before the child binds it, so another
/// process can win the race; `start` must spawn the child, wait until it is ready, and call
/// [`confirm_port_is_ours`] before it answers `Ok`.
pub fn start_with_fresh_port<T, E>(
    attempts: u32,
    mut start: impl FnMut(u16) -> Result<T, PortStartError<E>>,
) -> Result<T, PortStartError<E>> {
    let mut last = PortStartError::NoPort;
    for _ in 0..attempts.max(1) {
        let Ok(port) = free_port() else {
            return Err(PortStartError::NoPort);
        };
        match start(port) {
            Err(PortStartError::PortTaken) => last = PortStartError::PortTaken,
            other => return other,
        }
    }
    Err(last)
}

/// After the server answered its health check: whether the server on `port` is the child we spawned.
/// True only when the child is still running after `settle` (a child that could not bind the port
/// quits at once) and something does hold the port (nobody does when the child died and an impostor
/// answered, or when the child listens elsewhere).
pub fn confirm_port_is_ours(
    port: u16,
    mut child_exited: impl FnMut() -> bool,
    settle: Duration,
) -> bool {
    let deadline = Instant::now() + settle;
    loop {
        if child_exited() {
            return false;
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(10).min(settle));
    }
    std::net::TcpListener::bind(("127.0.0.1", port)).is_err()
}

/// A random key for the translation server (`llama-server --api-key`), 32 hex digits: from the
/// system's random source where there is one, else mixed from the clock, the process and the
/// randomly seeded hasher of the standard library.
pub fn generate_api_key() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut bytes = [0u8; 16];
    let from_os = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();
    if !from_os {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        for (i, chunk) in bytes.chunks_mut(8).enumerate() {
            let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
            hasher.write_u128(nanos);
            hasher.write_u32(std::process::id());
            hasher.write_usize(i);
            chunk.copy_from_slice(&hasher.finish().to_le_bytes());
        }
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A child process the [`ServerSlot`] holds. Dropping it must kill the process and wait for it.
pub trait ManagedChild: Send + 'static {
    /// Whether [`ManagedChild::kill`] and dropping wait for the process to exit. The slot then stays
    /// locked until the exit, so another thread that finds it empty knows the child is gone.
    const WAITS_FOR_EXIT: bool;

    /// The process has ended (crashed or was killed).
    fn exited(&mut self) -> bool;

    /// Kills the process; when [`ManagedChild::WAITS_FOR_EXIT`] is false the wait for it happens on
    /// a thread of its own, so the caller never blocks.
    fn kill(self);
}

/// How a server is started: its program, arguments, environment and where its output goes.
pub struct ServerLaunch<'a> {
    pub exe: &'a Path,
    pub args: &'a [OsString],
    /// Sets the variable when `Some` and removes it from the child's environment when `None`.
    pub envs: &'a [(OsString, Option<OsString>)],
    /// The file the output goes to; `None` drops it (an unread pipe would stall the server).
    pub log: Option<&'a Path>,
}

impl ServerLaunch<'_> {
    /// The command, ready to spawn once the application has added what its system needs. It runs in
    /// the program's own folder, so that the libraries beside it are found.
    pub fn command(&self) -> Command {
        let mut cmd = Command::new(self.exe);
        cmd.args(self.args).stdin(Stdio::null());
        for (key, value) in self.envs {
            match value {
                Some(value) => cmd.env(key, value),
                None => cmd.env_remove(key),
            };
        }
        if let Some(dir) = self.exe.parent().filter(|d| !d.as_os_str().is_empty()) {
            cmd.current_dir(dir);
        }
        let log = self
            .log
            .and_then(|path| std::fs::File::create(path).ok())
            .and_then(|out| out.try_clone().ok().map(|err| (out, err)));
        match log {
            Some((out, err)) => cmd.stdout(Stdio::from(out)).stderr(Stdio::from(err)),
            None => cmd.stdout(Stdio::null()).stderr(Stdio::null()),
        };
        cmd
    }
}

/// A running server process and what ties it to the application (`tie`: a job object on Windows,
/// nothing where the system or a watchdog does it). Dropping it kills the process and waits for it.
pub struct TiedChild<T: Send + 'static = ()> {
    child: Child,
    tie: Option<T>,
}

impl<T: Send + 'static> TiedChild<T> {
    pub fn new(child: Child, tie: T) -> TiedChild<T> {
        TiedChild {
            child,
            tie: Some(tie),
        }
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }
}

impl<T: Send + 'static> Drop for TiedChild<T> {
    /// Always waits for the exit, so that a slot that has been emptied (by a cancellation on another
    /// thread) never still has a child holding the model file.
    fn drop(&mut self) {
        // The tie goes first: a job object ends every process of the server, not only the first.
        drop(self.tie.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl<T: Send + 'static> ManagedChild for TiedChild<T> {
    // Killed on a thread of its own: the window's thread never waits for a child that is slow to die.
    const WAITS_FOR_EXIT: bool = false;

    fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// Kills the process now and waits for it on a thread of its own, so the caller never blocks on
    /// a child that is slow to die (stuck in uninterruptible I/O). The thread only collects the exit
    /// status.
    fn kill(mut self) {
        let _ = self.child.kill();
        let spawned = std::thread::Builder::new()
            .name("lanterna-speech-reaper".into())
            .spawn(move || drop(self));
        if let Err(e) = spawned {
            // The closure (and the server in it) was dropped on this thread: it waited there.
            log::warn!("speech: cannot start the reaper thread: {e}");
        }
    }
}

/// Where the running server of a session lives, so that another thread can kill it: killing it
/// makes the request in progress fail at once.
pub struct ServerSlot<P: ManagedChild>(Mutex<Option<P>>);

impl<P: ManagedChild> Default for ServerSlot<P> {
    fn default() -> Self {
        ServerSlot(Mutex::new(None))
    }
}

impl<P: ManagedChild> ServerSlot<P> {
    pub fn set(&self, server: P) {
        *lock(&self.0) = Some(server);
    }

    /// Takes the server out and kills it. A child that does not wait for the exit is killed with
    /// the lock already free: this is called from the window's thread.
    pub fn kill(&self) {
        let mut slot = lock(&self.0);
        let server = slot.take();
        if !P::WAITS_FOR_EXIT {
            drop(slot);
        }
        if let Some(server) = server {
            server.kill();
        }
    }

    /// Takes the server out, kills it and waits until its process has exited, so that the model
    /// file it had open is free (a file about to be deleted).
    pub fn stop_and_wait(&self) {
        let mut slot = lock(&self.0);
        let server = slot.take();
        if !P::WAITS_FOR_EXIT {
            drop(slot);
        }
        drop(server);
    }

    pub fn is_running(&self) -> bool {
        lock(&self.0).is_some()
    }

    /// The server is gone or has died.
    pub fn exited(&self) -> bool {
        lock(&self.0).as_mut().is_none_or(P::exited)
    }
}

/// Why [`extract_chunk_cancellable`] did not give audio.
#[derive(Debug, PartialEq, Eq)]
pub enum ExtractError {
    Stopped,
    /// ffmpeg could not run or failed; the text is for the log.
    Failed(String),
    /// ffmpeg ran, but this part has no sound (past the end, or no audio stream).
    Empty,
}

/// One chunk of audio to cut out with ffmpeg.
pub struct ChunkRequest<'a> {
    pub ffmpeg: &'a Path,
    pub media: &'a Path,
    pub start: f64,
    pub duration: f64,
    pub audio_index: u32,
    /// ffmpeg is killed when it takes longer.
    pub timeout: Duration,
}

/// Extracts one chunk as 16 kHz mono WAV with ffmpeg, which is killed as soon as `stop` is set.
/// `spawn` starts the prepared command (arguments, `stdin` closed, `stdout` piped): the
/// application adds what its system needs (no console window, dying with Lanterna) and spawns it.
pub fn extract_chunk_cancellable(
    request: &ChunkRequest,
    stop: &AtomicBool,
    spawn: impl FnOnce(&mut Command) -> io::Result<Child>,
) -> Result<Vec<u8>, ExtractError> {
    let args = chunk_wav_args(
        &request.media.to_string_lossy(),
        request.start,
        request.duration,
        request.audio_index,
    );
    let mut cmd = Command::new(request.ffmpeg);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn(&mut cmd).map_err(|e| {
        ExtractError::Failed(format!("cannot run {}: {e}", request.ffmpeg.display()))
    })?;
    // What ffmpeg complains about, for the log; read to the end so that it never blocks on a full pipe.
    let diagnostics = child.stderr.take().map(|mut err| {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = (&mut err).take(64 * 1024).read_to_end(&mut text);
            let _ = io::copy(&mut err, &mut io::sink());
            text
        })
    });
    let mut out = child
        .stdout
        .take()
        .ok_or_else(|| ExtractError::Failed("no stdout".into()))?;
    let reader = std::thread::spawn(move || {
        let mut wav = Vec::new();
        let _ = out.read_to_end(&mut wav);
        wav
    });
    let deadline = Instant::now() + request.timeout;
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
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(ExtractError::Failed(e.to_string()));
            }
        }
    };
    let wav = reader.join().unwrap_or_default();
    let complaint = diagnostics
        .and_then(|d| d.join().ok())
        .map(|text| first_line(&text))
        .unwrap_or_default();
    if !status.success() {
        return Err(ExtractError::Failed(if complaint.is_empty() {
            format!("ffmpeg failed ({status})")
        } else {
            format!("ffmpeg failed ({status}): {complaint}")
        }));
    }
    // A WAV header alone is 44 bytes.
    if wav.len() <= 44 {
        Err(ExtractError::Empty)
    } else {
        Ok(wav)
    }
}

/// The first non-empty line of what a program printed, cut to a length that suits a log line.
fn first_line(text: &[u8]) -> String {
    String::from_utf8_lossy(text)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(200).collect())
        .unwrap_or_default()
}

/// Silence after which whisper-server is stopped, seconds.
pub const IDLE_STOP_SECS: u64 = 60;

/// Threads for the processor part: half of the logical processors, between 2 and 8.
pub fn thread_count(logical: usize) -> u32 {
    (logical / 2).clamp(2, 8) as u32
}

/// Arguments of `whisper-server` on `127.0.0.1:<port>`.
pub fn server_args(model: &Path, port: u16, threads: u32, cpu_only: bool) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "-m".into(),
        model.as_os_str().to_owned(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string().into(),
    ];
    args.extend(["-t".into(), threads.to_string().into()]);
    if cpu_only {
        args.push("-ng".into());
    }
    args
}

/// Arguments of `llama-server` for the translation model on `127.0.0.1:<port>`: on the graphics
/// card, every layer offloaded; on the processor, no offloading (`-ngl 0 --device none`) and the
/// given thread count; always a context for a batch of ten lines (one slot, so the context is not shared between parallel
/// requests whatever the build's default) and no web page.
pub fn llama_args(model: &Path, port: u16, placement: Placement, threads: u32) -> Vec<OsString> {
    llama_args_with_key(model, port, placement, threads, None)
}

/// [`llama_args`] plus `--api-key <key>`: the server then refuses requests without
/// `Authorization: Bearer <key>` (except `/health`). Give the same key to [`ChatClient::with_api_key`].
pub fn llama_args_with_key(
    model: &Path,
    port: u16,
    placement: Placement,
    threads: u32,
    api_key: Option<&str>,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "-m".into(),
        model.as_os_str().to_owned(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string().into(),
    ];
    match placement {
        Placement::Gpu => {
            args.extend(["-ngl", "99", "-c", "4096", "-np", "1", "--no-webui"].map(OsString::from))
        }
        Placement::Cpu => args.extend(
            [
                "-ngl",
                "0",
                "--device",
                "none",
                "-t",
                threads.to_string().as_str(),
                "-c",
                "4096",
                "-np",
                "1",
                "--no-webui",
            ]
            .map(OsString::from),
        ),
    }
    if let Some(key) = api_key {
        args.extend(["--api-key".into(), key.into()]);
    }
    args
}

/// Environment overrides for `whisper-server` and `llama-server`: pins `GGML_VK_VISIBLE_DEVICES` to
/// the Vulkan device the hardware reading chose on the graphics card path, and removes it on the
/// processor path so the child cannot inherit a setting of the parent.
pub fn server_env(gpu: &GpuInfo, placement: Placement) -> Vec<(OsString, Option<OsString>)> {
    let value = match placement {
        Placement::Gpu if gpu.kind != Gpu::None => Some(OsString::from(gpu.index.to_string())),
        _ => None,
    };
    vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), value)]
}

#[cfg(test)]
mod tests;
