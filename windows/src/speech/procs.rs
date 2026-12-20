//! The child processes of the speech features: whisper-server in a job object that dies with
//! Lanterna, a cancellable ffmpeg, and a free local port.

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

pub use lanterna_core::speech::process::ExtractError;
use lanterna_core::speech::process::{ChunkRequest, ManagedChild, extract_chunk_cancellable};

/// The ffmpeg shipped beside the player.
pub(crate) fn bundled_ffmpeg() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name("ffmpeg.exe"))
}

/// A job object whose processes are all killed when the last handle closes, so a crash of
/// Lanterna cannot leave a recognizer behind.
struct Job(HANDLE);

// SAFETY: a job handle is a plain kernel handle usable from any thread.
unsafe impl Send for Job {}

impl Job {
    fn new_kill_on_close() -> io::Result<Job> {
        // SAFETY: a fresh unnamed job; the handle is owned by the returned value.
        unsafe {
            let handle = CreateJobObjectW(None, None).map_err(io::Error::other)?;
            let job = Job(handle);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .map_err(io::Error::other)?;
            Ok(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: terminating and closing the handle this value owns; the limit also kills on close.
        unsafe {
            let _ = TerminateJobObject(self.0, 1);
            let _ = CloseHandle(self.0);
        }
    }
}

#[link(name = "ntdll")]
unsafe extern "system" {
    /// Resumes every thread of a process (the counterpart of creating it suspended).
    fn NtResumeProcess(process: HANDLE) -> i32;
}

/// Puts the (suspended) `child` into `job` and lets it run. When that fails the child is killed: a
/// process that is not in the job would outlive a crash of Lanterna.
fn join_job_and_resume(child: &mut Child, job: HANDLE) -> io::Result<()> {
    let process = HANDLE(child.as_raw_handle());
    // SAFETY: the process handle is valid for as long as `child` lives; the job handle is the caller's.
    let joined = unsafe { AssignProcessToJobObject(job, process) }.map_err(io::Error::other);
    // SAFETY: as above; the process was created suspended and nothing else resumes it.
    let resumed = joined.and_then(|()| match unsafe { NtResumeProcess(process) } {
        status if status >= 0 => Ok(()),
        status => Err(io::Error::other(format!(
            "NtResumeProcess failed: 0x{status:08x}"
        ))),
    });
    if resumed.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    resumed
}

/// A running `whisper-server.exe`. Dropping it kills the process.
pub struct Server {
    child: Child,
    _job: Job,
}

impl Server {
    /// Starts `exe` with `args` and `envs` hidden, inside a kill-on-close job. Each entry in `envs`
    /// sets the variable when `Some` and removes it from the child's environment when `None`. Its
    /// output goes to `log` (or nowhere): an unread pipe would stall it.
    pub fn start(
        exe: &Path,
        args: &[OsString],
        envs: &[(OsString, Option<OsString>)],
        log: Option<File>,
    ) -> io::Result<Server> {
        let job = Job::new_kill_on_close()?;
        let mut cmd = Command::new(exe);
        // Suspended until it is in the job, so that it never runs outside it.
        cmd.args(args)
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0);
        for (key, value) in envs {
            match value {
                Some(val) => cmd.env(key, val),
                None => cmd.env_remove(key),
            };
        }
        if let Some(dir) = exe.parent() {
            cmd.current_dir(dir);
        }
        match log.map(|f| f.try_clone().map(|g| (f, g))) {
            Some(Ok((out, err))) => cmd.stdout(Stdio::from(out)).stderr(Stdio::from(err)),
            _ => cmd.stdout(Stdio::null()).stderr(Stdio::null()),
        };
        let mut child = cmd.spawn()?;
        join_job_and_resume(&mut child, job.0)?;
        Ok(Server { child, _job: job })
    }

    /// Kills the process now and waits for it on a thread of its own, so the caller (the window's
    /// thread when a run is cancelled) never blocks on a child that is slow to die.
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
}

impl Drop for Server {
    /// Dropping always waits for the exit, so that a slot that has been emptied (by a cancellation
    /// on another thread) never still has a child holding the model file.
    fn drop(&mut self) {
        // SAFETY: terminating the job this value owns; the job's own `Drop` closes the handle afterwards.
        unsafe {
            let _ = TerminateJobObject(self._job.0, 1);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl ManagedChild for Server {
    // A kill through the slot waits on a thread of its own; only `stop_and_wait` waits for the exit.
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
        cmd.creation_flags(CREATE_NO_WINDOW.0).spawn()
    })
}

#[cfg(test)]
mod tests;
