//! The memory of this computer, as each system says it; `None` when it does not.

/// The bytes of physical memory.
pub(crate) fn physical() -> Option<u64> {
    system::physical().filter(|bytes| *bytes > 0)
}

/// The bytes a program can have now without the system writing others out.
pub(crate) fn free() -> Option<u64> {
    system::free()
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
        status().map(|s| s.ullTotalPhys)
    }

    pub(super) fn free() -> Option<u64> {
        status().map(|s| s.ullAvailPhys)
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

    /// The free pages and those the system gives back without writing them out.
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
        .find_map(|l| l.strip_prefix("MemAvailable:"))?;
    let kib: u64 = line.split_whitespace().next()?.parse().ok()?;
    kib.checked_mul(1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_available_memory_is_read_in_bytes() {
        let meminfo = "MemTotal:  16000 kB\nMemFree:  1000 kB\nMemAvailable:    5000 kB\n";
        assert_eq!(available(meminfo), Some(5000 * 1024));
        assert_eq!(available("MemTotal: 1 kB\n"), None);
    }

    #[test]
    fn this_computer_says_its_memory() {
        let total = physical().unwrap();
        let free = free();
        assert!(free.is_none_or(|free| free > 0 && free <= total));
    }
}
