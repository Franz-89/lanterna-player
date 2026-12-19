//! The parts of the speech child processes that every application shares: the slot that holds the
//! one running recognition server, a free loopback port, and the cancellable extraction of an
//! audio chunk with ffmpeg. How a child is started, kept from outliving Lanterna and killed is the
//! application's: it comes in through [`ManagedChild`] and the `spawn` argument of
//! [`extract_chunk_cancellable`].

use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::whisper::chunk_wav_args;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A free TCP port on the loopback interface.
pub fn free_port() -> io::Result<u16> {
    Ok(std::net::TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port())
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
    let args = chunk_wav_args(&request.media.to_string_lossy(), request.start, request.duration, request.audio_index);
    let mut cmd = Command::new(request.ffmpeg);
    cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = spawn(&mut cmd)
        .map_err(|e| ExtractError::Failed(format!("cannot run {}: {e}", request.ffmpeg.display())))?;
    let mut out = child.stdout.take().ok_or_else(|| ExtractError::Failed("no stdout".into()))?;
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
            Err(e) => return Err(ExtractError::Failed(e.to_string())),
        }
    };
    let wav = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(ExtractError::Failed(format!("ffmpeg failed ({status})")));
    }
    // A WAV header alone is 44 bytes.
    if wav.len() <= 44 { Err(ExtractError::Empty) } else { Ok(wav) }
}

#[cfg(test)]
mod tests;
