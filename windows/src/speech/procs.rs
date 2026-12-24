//! The servers of the speech features in a job object that dies with Lanterna, and where ffmpeg is.

use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

use lanterna_core::speech::process::TiedChild;

/// The ffmpeg shipped beside the player.
pub(crate) fn bundled_ffmpeg() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name("ffmpeg.exe"))
}

/// A job object whose processes are all killed when the last handle closes, so a crash of
/// Lanterna cannot leave a server behind.
pub struct Job(HANDLE);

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

/// Starts the prepared `command` hidden, inside a kill-on-close job of its own.
pub fn start_in_job(mut command: Command) -> io::Result<TiedChild<Job>> {
    let job = Job::new_kill_on_close()?;
    // Suspended until it is in the job, so that it never runs outside it.
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0)
        .spawn()?;
    join_job_and_resume(&mut child, job.0)?;
    Ok(TiedChild::new(child, job))
}

#[cfg(test)]
mod tests;
