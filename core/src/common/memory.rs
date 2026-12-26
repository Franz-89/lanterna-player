//! The memory of this computer, as each system says it.

#[cfg(test)]
mod tests;

/// Bytes of memory, as they are at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Memory {
    pub total: u64,
    /// What a program can have now without the system writing others out.
    pub free: u64,
}

impl Memory {
    /// Of this computer, now; `None` when the system does not say. No program is run and nothing
    /// is waited for.
    pub(crate) fn now() -> Option<Memory> {
        let total = physical()?;
        let free = system::free()?.min(total);
        Some(Memory { total, free })
    }
}

/// The bytes of physical memory; `None` when the system does not say.
pub(crate) fn physical() -> Option<u64> {
    system::physical().filter(|bytes| *bytes > 0)
}

#[cfg(windows)]
mod system {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    #[allow(unsafe_code)]
    fn status() -> Option<MEMORYSTATUSEX> {
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..MEMORYSTATUSEX::default()
        };
        // SAFETY: `status` is a valid structure with its length set.
        unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
        Some(status)
    }

    pub(super) fn physical() -> Option<u64> {
        status().map(|status| status.ullTotalPhys)
    }

    /// Windows gives no more than its page file can stand for, whatever is free.
    pub(super) fn free() -> Option<u64> {
        status().map(|status| status.ullAvailPhys.min(status.ullAvailPageFile))
    }
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn pages(name: libc::c_int) -> Option<u64> {
    // SAFETY: `sysconf` only reads system constants.
    let (pages, size) = unsafe { (libc::sysconf(name), libc::sysconf(libc::_SC_PAGESIZE)) };
    (pages > 0 && size > 0).then(|| pages as u64 * size as u64)
}

#[cfg(target_os = "linux")]
mod system {
    pub(super) fn physical() -> Option<u64> {
        super::pages(libc::_SC_PHYS_PAGES)
    }

    pub(super) fn free() -> Option<u64> {
        super::available(&std::fs::read_to_string("/proc/meminfo").ok()?)
    }
}

#[cfg(target_os = "macos")]
mod system {
    pub(super) fn physical() -> Option<u64> {
        super::pages(libc::_SC_PHYS_PAGES)
    }

    /// The free pages, those read ahead included, and those the system gives back without writing
    /// them out. The purgeable ones are among the others, so they are not added.
    #[allow(unsafe_code, deprecated)]
    pub(super) fn free() -> Option<u64> {
        let mut statistics = std::mem::MaybeUninit::<libc::vm_statistics64>::zeroed();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        // SAFETY: `statistics` has the `count` integers the call may write, all of them valid
        // when zero.
        let statistics = unsafe {
            let done = libc::host_statistics64(
                libc::mach_host_self(),
                libc::HOST_VM_INFO64,
                statistics.as_mut_ptr().cast(),
                &mut count,
            );
            if done != libc::KERN_SUCCESS {
                return None;
            }
            statistics.assume_init()
        };
        let pages = u64::from(statistics.free_count) + u64::from(statistics.inactive_count);
        // SAFETY: `sysconf` only reads a system constant.
        let size = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
        Some(pages * size)
    }
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
mod system {
    pub(super) fn physical() -> Option<u64> {
        super::pages(libc::_SC_PHYS_PAGES)
    }

    pub(super) fn free() -> Option<u64> {
        None
    }
}

/// The `MemAvailable` of `/proc/meminfo`, which is in KiB.
#[cfg(any(target_os = "linux", test))]
fn available(meminfo: &str) -> Option<u64> {
    let line = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let kib: u64 = line.split_whitespace().next()?.parse().ok()?;
    kib.checked_mul(1024)
}
