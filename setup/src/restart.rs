//! Asks the Windows Restart Manager to close programs that use the files about to be replaced.
//!
//! Only files below the install folder are ever registered, so no other program is affected. The
//! shutdown is never forced: a program that does not close in time makes the install fail cleanly.
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::System::RestartManager::{CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmCancelCurrentTask,
    RmEndSession, RmGetList, RmRegisterResources, RmShutdown, RmStartSession};
use windows::core::{PCWSTR, PWSTR};

use crate::fs_ops::is_reparse_point;
use crate::win::{wide, win32};

/// `RmStatusRunning` of `RM_APP_STATUS`.
const RM_STATUS_RUNNING: u32 = 1;
const POLL: Duration = Duration::from_millis(100);

/// Failure to check for programs using the installation.
#[derive(Debug)]
pub(crate) struct ManagerError(io::Error);

impl std::fmt::Display for ManagerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for ManagerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

fn manager_error(error: io::Error) -> io::Error {
    io::Error::new(error.kind(), ManagerError(error))
}

/// Executables and libraries of the install that the swap replaces. `only` limits the list to
/// these relative paths (any case, `/` separated), for a folder shared with other files.
pub(crate) fn replaceable_files(dir: &Path, only: Option<&[String]>) -> io::Result<Vec<PathBuf>> {
    fn walk(root: &Path, prefix: &str, only: Option<&[String]>, found: &mut Vec<PathBuf>) -> io::Result<()> {
        let entries = match std::fs::read_dir(root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else { continue };
            let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            let meta = std::fs::symlink_metadata(entry.path())?;
            if is_reparse_point(&meta) {
                continue;
            }
            if meta.is_dir() {
                walk(&entry.path(), &rel, only, found)?;
            } else {
                let key = rel.to_lowercase();
                let program = key.ends_with(".exe") || key.ends_with(".dll");
                if program && only.is_none_or(|list| list.iter().any(|known| known.to_lowercase() == key)) {
                    found.push(entry.path());
                }
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    walk(dir, "", only, &mut found)?;
    // The running setup or uninstaller is never asked to close itself.
    if let Ok(current) = std::env::current_exe() {
        found.retain(|path| !path.as_os_str().eq_ignore_ascii_case(current.as_os_str()));
    }
    Ok(found)
}

struct Session(u32);

impl Session {
    fn start() -> io::Result<Self> {
        let mut handle = 0u32;
        let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
        // SAFETY: both pointers refer to live locals, and `key` has the size the API requires.
        win32(unsafe { RmStartSession(&mut handle, None, PWSTR(key.as_mut_ptr())) })
            .map_err(|error| io::Error::new(error.kind(), format!("Cannot start the Restart Manager: {error}")))?;
        Ok(Self(handle))
    }

    fn register(&self, files: &[PathBuf]) -> io::Result<()> {
        let names = files.iter().map(wide).collect::<io::Result<Vec<_>>>()?;
        let pointers: Vec<PCWSTR> = names.iter().map(|name| PCWSTR(name.as_ptr())).collect();
        // SAFETY: the pointers refer to NUL-terminated buffers in `names`, alive during the call.
        win32(unsafe { RmRegisterResources(self.0, Some(&pointers), None, None) })
    }

    /// Names of the programs that currently use the registered files.
    fn users(&self) -> io::Result<Vec<String>> {
        let mut capacity = 0u32;
        let mut list: Vec<RM_PROCESS_INFO> = Vec::new();
        for _ in 0..8 {
            let mut needed = 0u32;
            let mut have = capacity;
            let mut reasons = 0u32;
            let first = list.as_mut_ptr();
            // SAFETY: `list` holds `capacity` initialised entries and the counters match it.
            let status = unsafe {
                RmGetList(self.0, &mut needed, &mut have, (capacity > 0).then_some(first), &mut reasons)
            };
            if status == ERROR_SUCCESS {
                list.truncate(have as usize);
                // A program that was shut down stays in the list as stopped: only running ones count.
                return Ok(list.iter().filter(|info| info.AppStatus & RM_STATUS_RUNNING != 0).map(|info| {
                    let name = &info.strAppName;
                    String::from_utf16_lossy(&name[..name.iter().position(|unit| *unit == 0).unwrap_or(name.len())])
                }).collect());
            }
            if status != ERROR_MORE_DATA {
                return win32(status).map(|()| Vec::new());
            }
            capacity = needed.saturating_add(4);
            list = vec![RM_PROCESS_INFO::default(); capacity as usize];
        }
        Err(io::Error::other("The list of running programs keeps changing"))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: ends the session this value started.
        let _ = unsafe { RmEndSession(self.0) };
    }
}

/// Closes the programs that use `files`. `on_closing` runs once, when there is something to close.
/// Fails, leaving everything untouched, when a program is still running after `timeout`.
pub(crate) fn close_users(files: &[PathBuf], timeout: Duration, on_closing: &mut dyn FnMut(),
    check_cancelled: impl Fn() -> io::Result<()>) -> io::Result<()>
{
    if files.is_empty() {
        return Ok(());
    }
    let session = Session::start().map_err(manager_error)?;
    session.register(files).map_err(manager_error)?;
    let users = session.users().map_err(manager_error)?;
    if users.is_empty() {
        return Ok(());
    }
    log::info!("Closing before the update: {}", users.join(", "));
    on_closing();
    check_cancelled()?;
    let deadline = Instant::now() + timeout;
    let handle = session.0;
    let (sender, receiver) = mpsc::channel();
    // RmShutdown blocks until the programs answer, so it runs where it can be given up on.
    let worker = std::thread::spawn(move || {
        // SAFETY: the session outlives this thread: it is joined before the session ends.
        let status = unsafe { RmShutdown(handle, 0, None) };
        log::info!("Restart Manager shutdown returned {}", status.0);
        let _ = sender.send(win32(status));
    });
    let result = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let stop = check_cancelled().err().or_else(|| remaining.is_zero().then(||
            io::Error::new(io::ErrorKind::TimedOut, "timed out")));
        if let Some(error) = stop {
            // SAFETY: cancels the shutdown of the session still owned by this function.
            let _ = unsafe { RmCancelCurrentTask(handle) };
            break Err(error);
        }
        match receiver.recv_timeout(remaining.min(POLL)) {
            Ok(result) => break result,
            Err(mpsc::RecvTimeoutError::Disconnected) => break Err(io::Error::other("Restart Manager stopped unexpectedly")),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    };
    let _ = worker.join();
    if let Err(error) = result {
        if error.kind() == io::ErrorKind::Interrupted {
            return Err(error);
        }
        let left = session.users();
        log::info!("After the failed shutdown still using the files: {left:?}");
        return Err(still_running(&left.unwrap_or(users), &error));
    }
    // The programs asked to close may need a moment to leave.
    loop {
        check_cancelled()?;
        let left = session.users().unwrap_or_default();
        if left.is_empty() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(still_running(&left, &io::Error::new(io::ErrorKind::TimedOut, "timed out")));
        }
        std::thread::sleep(POLL);
    }
}

fn still_running(users: &[String], cause: &io::Error) -> io::Error {
    io::Error::new(io::ErrorKind::ResourceBusy, format!(
        "Lanterna cannot be updated because it is still running ({}). Close it and try again. ({cause})",
        if users.is_empty() { "unknown program".to_owned() } else { users.join(", ") }))
}
