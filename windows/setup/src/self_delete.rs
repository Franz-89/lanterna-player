//! Native self-removal of the uninstaller: a copy in the temporary folder removes the install folder.
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use windows::Win32::Foundation::{
    CloseHandle, DUPLICATE_HANDLE_OPTIONS, DuplicateHandle, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetCurrentProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

use crate::fs_ops::Scratch;
use crate::win::com_error;

pub(crate) const STALE_PREFIX: &str = "Lanterna-uninstall-";
pub(crate) const WAIT_FLAG: &str = "--wait-handle";
const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(600);
const WAIT_MILLISECONDS: u32 = 120_000;

/// Copies `exe` into a new folder under `temp_dir` and starts the copy hidden. The copy receives an
/// inheritable handle of this process and waits for it to end before it removes anything.
pub(crate) fn relaunch(
    exe: &Path,
    temp_dir: &Path,
    args: impl IntoIterator<Item = OsString>,
) -> io::Result<()> {
    let scratch = Scratch::new(temp_dir, STALE_PREFIX)?;
    let copy = scratch.path().join("lanterna-uninstall.exe");
    fs::copy(exe, &copy)?;
    let mut inheritable = HANDLE::default();
    // A real, inheritable, synchronize-only handle of this very process. Child processes inherit it.
    unsafe {
        let current = GetCurrentProcess();
        DuplicateHandle(
            current,
            current,
            current,
            &mut inheritable,
            PROCESS_SYNCHRONIZE.0,
            true,
            DUPLICATE_HANDLE_OPTIONS(0),
        )
        .map_err(com_error)?;
    }
    let spawned = Command::new(&copy)
        .args(args)
        .arg(format!("{WAIT_FLAG}={}", inheritable.0 as usize))
        .current_dir(temp_dir)
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    // The child owns its inherited copy. This process no longer needs its own.
    let _ = unsafe { CloseHandle(inheritable) };
    spawned?;
    // The copy cannot delete itself while it runs. The next setup removes stale copies.
    let _kept = scratch.keep();
    Ok(())
}

/// Waits until the process behind an inherited handle has ended, then closes the handle.
pub(crate) fn wait_for_exit(handle: usize) -> io::Result<()> {
    let handle = HANDLE(handle as *mut std::ffi::c_void);
    // The handle value was inherited from the parent and is owned by this process.
    let status = unsafe { WaitForSingleObject(handle, WAIT_MILLISECONDS) };
    let _ = unsafe { CloseHandle(handle) };
    if status == WAIT_OBJECT_0 {
        Ok(())
    } else {
        Err(io::Error::other(
            "The original uninstaller did not exit in time",
        ))
    }
}

/// Best-effort removal of copies left by earlier uninstallations. Running copies stay.
pub(crate) fn clean_stale(temp_dir: &Path, keep: Option<&OsStr>) {
    let Ok(entries) = fs::read_dir(temp_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let is_copy = name
            .to_str()
            .and_then(|name| name.strip_prefix(STALE_PREFIX))
            .is_some_and(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|time| time.elapsed().ok())
            .is_some_and(|age| age > STALE_AFTER);
        if is_copy
            && old
            && keep != Some(name.as_os_str())
            && entry
                .file_type()
                .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink())
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}
