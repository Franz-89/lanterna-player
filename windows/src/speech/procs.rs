//! The child processes of the speech features: whisper-server in a job object that dies with
//! Lanterna, a cancellable ffmpeg, and a free local port.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

use lanterna_core::speech::whisper::chunk_wav_args;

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
        status => Err(io::Error::other(format!("NtResumeProcess failed: 0x{status:08x}"))),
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

/// A free TCP port on the loopback interface.
pub fn free_port() -> io::Result<u16> {
    Ok(std::net::TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port())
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
        cmd.args(args).stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0);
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

    /// The process has ended (crashed or was killed).
    pub fn exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// Terminates the process (and everything in its job) and waits for the child to exit so any
    /// open handles (such as a memory-mapped model file) are released before returning.
    pub fn stop_and_wait(self) {
        drop(self);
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

/// Where the running server of a session lives, so that another thread can kill it: killing it
/// makes the request in progress fail at once.
#[derive(Default)]
pub struct ServerSlot(Mutex<Option<Server>>);

impl ServerSlot {
    pub fn set(&self, server: Server) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(server);
    }

    /// Kills the server and returns once its process has exited. The slot stays locked until then,
    /// so another thread that finds it empty knows the child is gone.
    pub fn kill(&self) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        drop(slot.take());
    }

    /// Stops the running server and waits until its process has exited.
    pub fn stop_and_wait(&self) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(server) = slot.take() {
            server.stop_and_wait();
        }
    }

    #[cfg(test)]
    pub fn is_running(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// The server is gone or has died.
    pub fn exited(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).as_mut().is_none_or(Server::exited)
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
    let mut child = Command::new(ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map_err(|e| ExtractError::Failed(format!("cannot run {}: {e}", ffmpeg.display())))?;
    let mut out = child.stdout.take().ok_or_else(|| ExtractError::Failed("no stdout".into()))?;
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
    if wav.len() <= 44 { Err(ExtractError::Empty) } else { Ok(wav) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_free_port_can_be_bound_again() {
        let port = free_port().unwrap();
        assert!(port > 0);
        assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok());
    }

    #[test]
    fn a_missing_ffmpeg_is_a_failure_not_a_panic() {
        let stop = AtomicBool::new(false);
        let err = extract_chunk(Path::new("Z:/no/ffmpeg.exe"), Path::new("a.mkv"), 0.0, 30.0, 0, &stop, Duration::from_secs(1));
        assert!(matches!(err, Err(ExtractError::Failed(text)) if text.contains("cannot run")));
    }

    /// When the job refuses the process it is killed, not left running outside it.
    #[test]
    fn a_process_the_job_refuses_is_killed() {
        let system = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| "C:/Windows".into());
        let mut child = Command::new(system.join("System32").join("PING.EXE"))
            .args(["-n", "30", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0)
            .spawn()
            .unwrap();
        assert!(join_job_and_resume(&mut child, HANDLE::default()).is_err());
        assert!(matches!(child.try_wait(), Ok(Some(_))), "the child is gone");
    }

    /// A long-running program stands in for the server: the job must end it when the slot is killed.
    #[test]
    fn killing_the_slot_ends_the_process_and_a_dead_one_is_noticed() {
        let system = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| "C:/Windows".into());
        let ping = system.join("System32").join("PING.EXE");
        let args: Vec<OsString> = ["-n", "30", "127.0.0.1"].map(Into::into).to_vec();
        let slot = ServerSlot::default();
        assert!(slot.exited(), "an empty slot counts as gone");
        slot.set(Server::start(&ping, &args, &[], None).unwrap());
        assert!(slot.is_running() && !slot.exited());
        slot.kill();
        assert!(!slot.is_running());

        // A process that ends by itself is seen as exited.
        let quick: Vec<OsString> = ["-n", "1", "127.0.0.1"].map(Into::into).to_vec();
        slot.set(Server::start(&ping, &quick, &[], None).unwrap());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !slot.exited() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(slot.exited());
        slot.kill();
    }

    /// A cancellation that empties the slot must not return before the child has let go of its files.
    #[test]
    fn killing_the_slot_returns_only_when_the_child_released_its_file() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let model = dir.path().join("model.gguf");
        std::fs::write(&model, b"model").unwrap();
        let held = std::fs::OpenOptions::new().write(true).share_mode(0).open(&model).unwrap();
        let system = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| "C:/Windows".into());
        let args: Vec<OsString> = ["-n", "30", "127.0.0.1"].map(Into::into).to_vec();
        let slot = ServerSlot::default();
        slot.set(Server::start(&system.join("System32").join("PING.EXE"), &args, &[], Some(held)).unwrap());
        assert!(std::fs::remove_file(&model).is_err(), "the child holds the file");
        slot.kill();
        assert!(std::fs::remove_file(&model).is_ok(), "the slot is empty and the child is gone");
    }

    #[test]
    fn a_started_server_sees_the_given_environment_and_not_the_parents() {
        struct EnvGuard {
            key: &'static str,
            prev: Option<OsString>,
        }
        impl Drop for EnvGuard {
            fn drop(&mut self) {
                // SAFETY: restoring a test-only env override after the child processes have exited.
                unsafe {
                    match &self.prev {
                        Some(v) => std::env::set_var(self.key, v),
                        None => std::env::remove_var(self.key),
                    }
                }
            }
        }

        let key = "GGML_VK_VISIBLE_DEVICES";
        let _guard = EnvGuard { key, prev: std::env::var_os(key) };
        // SAFETY: isolated to this test; no other test reads `GGML_VK_VISIBLE_DEVICES`.
        unsafe { std::env::set_var(key, "9") };

        let dir = tempfile::tempdir().unwrap();
        let system = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| "C:/Windows".into());
        let cmd = system.join("System32").join("cmd.exe");
        let args: Vec<OsString> = ["/C", "set"].map(Into::into).to_vec();

        let run_and_find = |name: &str, envs: &[(OsString, Option<OsString>)]| -> Option<String> {
            let log_path = dir.path().join(name);
            let log = File::create(&log_path).unwrap();
            let mut server = Server::start(&cmd, &args, envs, Some(log)).unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            while !server.exited() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(server.exited(), "cmd.exe did not finish in time");
            drop(server);
            let output = std::fs::read_to_string(&log_path).unwrap();
            output.lines().find_map(|line| {
                let (k, v) = line.split_once('=')?;
                k.eq_ignore_ascii_case(key).then(|| v.trim_end().to_string())
            })
        };

        // Explicit value overrides the parent's "9".
        let pinned = run_and_find("pinned.log", &[(OsString::from(key), Some(OsString::from("1")))]);
        assert_eq!(pinned.as_deref(), Some("1"));

        // `None` removes the variable so the parent's "9" is not inherited.
        let removed = run_and_find("removed.log", &[(OsString::from(key), None)]);
        assert_eq!(removed, None);
    }
}
