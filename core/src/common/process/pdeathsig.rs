//! Makes the kernel end an ffmpeg child when Lanterna dies, where the system can do it.

use std::process::Command;

/// On Linux the kernel kills the child when its parent goes away, so a crash of Lanterna cannot leave
/// an ffmpeg running.
///
/// `PR_SET_PDEATHSIG` fires when the *thread* that spawned the child exits, not the process: the
/// thread that starts a child must outlive it (the runner waits for the child on that same thread).
/// If the parent died between the fork and the `prctl` the child ends at once.
///
/// macOS has no such setting and Windows ties the children to a job object through
/// [`super::children`], so there this does nothing.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
pub(super) fn die_with_parent(cmd: &mut Command) {
    use std::io;
    use std::os::unix::process::CommandExt;
    // SAFETY: `getpid` has no preconditions; the closure runs between fork and exec and calls only
    // async-signal-safe functions.
    unsafe {
        let parent = libc::getpid();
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

#[cfg(not(target_os = "linux"))]
pub(super) fn die_with_parent(_cmd: &mut Command) {}
