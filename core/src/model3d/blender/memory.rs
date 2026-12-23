//! How much memory a run of Blender may use: three quarters of the physical memory, for the whole
//! process tree. A heavy scene can ask for far more than the machine has, and the machine would then
//! swap until the user cannot work. A run that goes past the limit is stopped like one that takes too
//! long: it is not Blender failing on the file, so nothing is remembered about it.

/// The share of the physical memory a run may use, in percent.
const SHARE: u64 = 75;

/// The most memory one run may use, or `u64::MAX` when the size of the memory is not known.
pub(crate) fn default_limit() -> u64 {
    physical().map_or(u64::MAX, |total| total / 100 * SHARE)
}

/// Notes `now` in `highest` and returns the most seen so far.
#[cfg(any(unix, test))]
fn keep_highest(highest: &std::sync::atomic::AtomicU64, now: u64) -> u64 {
    highest
        .fetch_max(now, std::sync::atomic::Ordering::SeqCst)
        .max(now)
}

#[cfg(windows)]
pub(super) use windows_job::Watch;

#[cfg(unix)]
pub(super) use unix_group::Watch;

#[cfg(windows)]
#[allow(unsafe_code)]
fn physical() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: `status` is a valid structure with its length set.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullTotalPhys).filter(|t| *t > 0)
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn physical() -> Option<u64> {
    // SAFETY: `sysconf` only reads system constants.
    let (pages, size) = unsafe {
        (
            libc::sysconf(libc::_SC_PHYS_PAGES),
            libc::sysconf(libc::_SC_PAGESIZE),
        )
    };
    (pages > 0 && size > 0).then(|| pages as u64 * size as u64)
}

/// Windows: the run is also put in a job of its own (inside the application's), which refuses it more
/// than a little past the limit and says the most it ever used.
#[cfg(windows)]
mod windows_job {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_JOB_MEMORY,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject,
    };

    pub(in super::super) struct Watch(Option<HANDLE>);

    // SAFETY: a job handle is a plain kernel handle usable from any thread.
    #[allow(unsafe_code)]
    unsafe impl Send for Watch {}

    impl Watch {
        /// Puts `child` in a job whose hard limit is a tenth above `limit`. Without a job (it cannot be made)
        /// there is nothing to watch.
        #[allow(unsafe_code)]
        pub(in super::super) fn start(child: &Child, _pid: u32, limit: u64) -> Watch {
            // SAFETY: a fresh unnamed job; the process handle is valid while `child` lives.
            unsafe {
                let Ok(job) = CreateJobObjectW(None, None) else {
                    return Watch(None);
                };
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_JOB_MEMORY;
                info.JobMemoryLimit =
                    usize::try_from(limit.saturating_add(limit / 10)).unwrap_or(usize::MAX);
                let set = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if set.is_err()
                    || AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())).is_err()
                {
                    let _ = CloseHandle(job);
                    return Watch(None);
                }
                Watch(Some(job))
            }
        }

        /// The most memory the run has used so far (committed bytes of the whole tree).
        #[allow(unsafe_code)]
        pub(in super::super) fn peak(&self) -> Option<u64> {
            let job = self.0?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            // SAFETY: `info` is a valid structure of the size given.
            unsafe {
                QueryInformationJobObject(
                    Some(job),
                    JobObjectExtendedLimitInformation,
                    (&raw mut info).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                    None,
                )
            }
            .ok()?;
            Some(info.PeakJobMemoryUsed as u64)
        }
    }

    impl Drop for Watch {
        #[allow(unsafe_code)]
        fn drop(&mut self) {
            if let Some(job) = self.0.take() {
                // SAFETY: the handle was made by `start` and is closed once.
                let _ = unsafe { CloseHandle(job) };
            }
        }
    }
}

/// Unix: the resident memory of the process group, read from the system.
#[cfg(unix)]
mod unix_group {
    use std::process::Child;

    pub(in super::super) struct Watch {
        group: u32,
        /// The most seen so far: the group is gone when the run has ended, and a look then says nothing.
        highest: std::sync::atomic::AtomicU64,
    }

    impl Watch {
        pub(in super::super) fn start(_child: &Child, pid: u32, _limit: u64) -> Watch {
            // The child made its own group (see `prepare_process`): the group id is its process id.
            Watch {
                group: pid,
                highest: std::sync::atomic::AtomicU64::new(0),
            }
        }

        /// The most resident memory the processes of the group have had at one of the looks (the run
        /// looks every half second, and a peak between two looks is not seen).
        pub(in super::super) fn peak(&self) -> Option<u64> {
            let now = resident_of_group(self.group).unwrap_or(0);
            Some(super::keep_highest(&self.highest, now))
        }
    }

    #[cfg(target_os = "linux")]
    #[allow(unsafe_code)]
    fn resident_of_group(group: u32) -> Option<u64> {
        // SAFETY: `sysconf` only reads a system constant.
        let page = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
        let mut pages = 0u64;
        for entry in std::fs::read_dir("/proc").ok()?.flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            // A process may end between the listing and the read.
            if let Ok(stat) = std::fs::read_to_string(entry.path().join("stat"))
                && let Some(resident) = resident_pages_in_group(&stat, group)
            {
                pages += resident;
            }
        }
        Some(pages * page)
    }

    #[cfg(not(target_os = "linux"))]
    fn resident_of_group(group: u32) -> Option<u64> {
        let out = std::process::Command::new("/bin/ps")
            .args(["-axo", "pgid=,rss="])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        Some(resident_in_ps_listing(
            &String::from_utf8_lossy(&out.stdout),
            group,
        ))
    }

    /// The resident pages of the process whose `/proc/<pid>/stat` text is `stat`, when it is in `group`.
    #[cfg(any(target_os = "linux", test))]
    pub(super) fn resident_pages_in_group(stat: &str, group: u32) -> Option<u64> {
        // The name is in parentheses and may hold spaces and parentheses: the fields follow the last one.
        let rest = &stat[stat.rfind(')')? + 1..];
        let fields: Vec<&str> = rest.split_whitespace().collect();
        // After the name: state, ppid, pgrp, ... and `rss` is field 24 of the line (index 21 here).
        let pgrp: u32 = fields.get(2)?.parse().ok()?;
        let rss: i64 = fields.get(21)?.parse().ok()?;
        (pgrp == group).then(|| u64::try_from(rss).unwrap_or(0))
    }

    /// The bytes of resident memory `ps -axo pgid=,rss=` lists for the processes of `group` (it prints KiB).
    #[cfg(any(not(target_os = "linux"), test))]
    pub(super) fn resident_in_ps_listing(listing: &str, group: u32) -> u64 {
        listing
            .lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                let pgid: u32 = words.next()?.parse().ok()?;
                let kib: u64 = words.next()?.parse().ok()?;
                (pgid == group).then_some(kib * 1024)
            })
            .sum()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_proc_line_is_read_past_a_name_with_parentheses() {
            let stat = "42 (blender (x) y) S 1 4000 4000 0 -1 4194304 100 0 0 0 1 2 0 0 20 0 3 0 5 123456 777 18446744073709551615";
            assert_eq!(resident_pages_in_group(stat, 4000), Some(777));
            assert_eq!(resident_pages_in_group(stat, 4001), None);
        }

        #[test]
        fn a_listing_of_ps_is_summed_for_one_group() {
            let listing = "  1 100\n 77 2048\n 77 1024\n 78 9\n junk\n";
            assert_eq!(resident_in_ps_listing(listing, 77), 3072 * 1024);
            assert_eq!(resident_in_ps_listing(listing, 5), 0);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_highest_value_seen_is_kept() {
        let highest = std::sync::atomic::AtomicU64::new(0);
        assert_eq!(super::keep_highest(&highest, 5), 5);
        assert_eq!(super::keep_highest(&highest, 9), 9);
        // The group is gone at the end of the run: the look then sees nothing.
        assert_eq!(super::keep_highest(&highest, 0), 9);
    }

    use super::*;

    #[test]
    fn the_limit_is_three_quarters_of_the_memory_or_none() {
        let limit = default_limit();
        match physical() {
            Some(total) => assert_eq!(limit, total / 100 * 75),
            None => assert_eq!(limit, u64::MAX),
        }
    }
}
