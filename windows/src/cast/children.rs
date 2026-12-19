//! The `ffmpeg` children of casting live in a job object that kills them when Lanterna ends: a
//! crash or a hard kill must not leave `ffmpeg.exe` running from the install folder, where it
//! would block an update or an uninstall.

use std::os::windows::io::AsRawHandle;
use std::process::Child;
use std::sync::OnceLock;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};

/// The kernel handle of the job. Never closed: it lives as long as the process, and closing it (the
/// end of the process included) is what kills the children.
struct JobHandle(HANDLE);

// SAFETY: a job handle is a plain kernel handle usable from any thread.
unsafe impl Send for JobHandle {}
// SAFETY: as above; the handle is only read.
unsafe impl Sync for JobHandle {}

static JOB: OnceLock<Option<JobHandle>> = OnceLock::new();

fn create_job() -> Option<JobHandle> {
    // SAFETY: a fresh unnamed job whose handle this process keeps.
    unsafe {
        let handle = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .ok()?;
        Some(JobHandle(handle))
    }
}

/// Puts a freshly spawned cast child into the job. A failure is only logged: casting works without it.
fn join_job(child: &Child) {
    let Some(job) = JOB.get_or_init(create_job) else {
        log::warn!("cast: cannot create the job object for ffmpeg");
        return;
    };
    // SAFETY: the process handle is valid while `child` lives; the job handle is never closed.
    if let Err(e) = unsafe { AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())) } {
        log::warn!("cast: cannot put ffmpeg in the job object: {e}");
    }
}

/// Registers the job with the core, once: every `ffmpeg` that casting starts joins it.
pub fn install() {
    lanterna_core::cast::children::set_child_hook(join_job);
}
