//! The memory of this computer.

#[cfg(test)]
mod tests;

/// Bytes of memory, as they are at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Memory {
    pub total: u64,
    /// What a program can still be given without another one having to give up its own.
    pub free: u64,
}

impl Memory {
    /// Of this computer, now; `None` when the system does not say. On macOS it runs a program.
    pub(crate) fn now() -> Option<Memory> {
        let total = physical()?;
        let free = free()?.min(total);
        Some(Memory { total, free })
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn status() -> Option<windows::Win32::System::SystemInformation::MEMORYSTATUSEX> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: `status` is a valid structure with its length set.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status)
}

/// The physical memory.
#[cfg(windows)]
pub(crate) fn physical() -> Option<u64> {
    status()
        .map(|status| status.ullTotalPhys)
        .filter(|&total| total > 0)
}

/// Windows gives no more than its page file can stand for, whatever is free.
#[cfg(windows)]
fn free() -> Option<u64> {
    status().map(|status| status.ullAvailPhys.min(status.ullAvailPageFile))
}

/// The physical memory.
#[cfg(unix)]
#[allow(unsafe_code)]
pub(crate) fn physical() -> Option<u64> {
    // SAFETY: `sysconf` only reads system constants.
    let (pages, size) = unsafe {
        (
            libc::sysconf(libc::_SC_PHYS_PAGES),
            libc::sysconf(libc::_SC_PAGESIZE),
        )
    };
    (pages > 0 && size > 0).then(|| pages as u64 * size as u64)
}

#[cfg(target_os = "linux")]
fn free() -> Option<u64> {
    in_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn free() -> Option<u64> {
    let program = std::path::Path::new("/usr/bin/vm_stat");
    let limit = std::time::Duration::from_secs(2);
    let said = super::process::run_capture(program, &[], limit).ok()?;
    in_vm_stat(&String::from_utf8_lossy(&said))
}

/// `MemAvailable` of `/proc/meminfo`.
#[cfg(any(target_os = "linux", test))]
fn in_meminfo(text: &str) -> Option<u64> {
    let line = text
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let kib: u64 = line.split_whitespace().next()?.parse().ok()?;
    kib.checked_mul(1024)
}

/// The pages `vm_stat` calls free or that the system takes back first, in bytes.
#[cfg(any(all(unix, not(target_os = "linux")), test))]
fn in_vm_stat(text: &str) -> Option<u64> {
    let (_, size) = text.split_once("page size of ")?;
    let size: u64 = size.split_whitespace().next()?.parse().ok()?;
    let pages = |name: &str| -> Option<u64> {
        let line = text.lines().find_map(|line| line.strip_prefix(name))?;
        line.trim().trim_end_matches('.').parse().ok()
    };
    let others = ["Pages inactive:", "Pages speculative:", "Pages purgeable:"];
    let others: u64 = others.into_iter().filter_map(pages).sum();
    pages("Pages free:")?.checked_add(others)?.checked_mul(size)
}
