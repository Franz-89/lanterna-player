//! Work that must not be felt by the rest of the system: a little below normal priority, never the
//! system's background modes.

use std::process::Command;

#[cfg(unix)]
const NICE: libc::c_int = 5;

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests;

/// Makes the program `cmd` starts run below normal priority; on Windows also without a window, so
/// its streams must be piped or closed.
pub fn lower_child(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, DETACHED_PROCESS};
        // No console at all: `CREATE_NO_WINDOW` makes a hidden one for each program, which costs
        // half again of a short run. One call: each `creation_flags` replaces the flags of the one
        // before.
        cmd.creation_flags(DETACHED_PROCESS.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
    }
    #[cfg(unix)]
    #[allow(unsafe_code)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: the closure runs between fork and exec; `setpriority` is a plain system call, and
        // the closure neither allocates nor locks.
        unsafe {
            cmd.pre_exec(|| {
                // A refusal leaves the child at the priority it has.
                libc::setpriority(libc::PRIO_PROCESS, 0, NICE);
                Ok(())
            });
        }
    }
}

/// Lowers the priority of the calling thread.
#[allow(unsafe_code)]
pub fn lower_thread() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        // SAFETY: the pseudo handle of the calling thread needs no closing.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
    // On Linux a nice value belongs to a thread, and `who` 0 is the calling one.
    #[cfg(target_os = "linux")]
    // SAFETY: `setpriority` only reads its integer arguments.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, NICE);
    }
    // On macOS a nice value belongs to the whole process; a thread has its quality of service.
    #[cfg(target_os = "macos")]
    // SAFETY: changes only the calling thread; the arguments are a valid class and offset.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_DEFAULT, 0);
    }
}
