//! Asks the Windows Restart Manager to close programs that use the files about to be replaced.
//!
//! The files of the install folder are used only to discover who is using them. Only processes whose
//! image is the install folder's own `lanterna.exe`, its command line `bin\lanterna.exe` or its
//! `ffmpeg.exe` (checked by path and creation time) are ever shut down, in a separate session that is registered with those processes alone. Any other user
//! of the files, a reboot request or a lookup error makes the install fail before the swap. The
//! shutdown is never forced.
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_MORE_DATA, ERROR_SUCCESS, FILETIME, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RM_UNIQUE_PROCESS, RmCancelCurrentTask, RmEndSession,
    RmGetList, RmRegisterResources, RmShutdown, RmStartSession,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use crate::fs_ops::is_reparse_point;
use crate::win::{wide, win32};

const POLL: Duration = Duration::from_millis(100);

/// Coordinates a cancellation with the moment the shutdown starts.
#[derive(Default)]
struct ShutdownGate {
    started: bool,
    stopped: bool,
}

/// Set while a shutdown worker runs, so two shutdowns never overlap.
static SHUTDOWN_ACTIVE: AtomicBool = AtomicBool::new(false);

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
    fn walk(
        root: &Path,
        prefix: &str,
        only: Option<&[String]>,
        found: &mut Vec<PathBuf>,
    ) -> io::Result<()> {
        let entries = match std::fs::read_dir(root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let meta = std::fs::symlink_metadata(entry.path())?;
            if is_reparse_point(&meta) {
                continue;
            }
            if meta.is_dir() {
                walk(&entry.path(), &rel, only, found)?;
            } else {
                let key = rel.to_lowercase();
                let program = key.ends_with(".exe") || key.ends_with(".dll");
                if program
                    && only.is_none_or(|list| list.iter().any(|known| known.to_lowercase() == key))
                {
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
        win32(unsafe { RmStartSession(&mut handle, None, PWSTR(key.as_mut_ptr())) }).map_err(
            |error| {
                io::Error::new(
                    error.kind(),
                    format!("Cannot start the Restart Manager: {error}"),
                )
            },
        )?;
        Ok(Self(handle))
    }

    fn register_files(&self, files: &[PathBuf]) -> io::Result<()> {
        let names = files.iter().map(wide).collect::<io::Result<Vec<_>>>()?;
        let pointers: Vec<PCWSTR> = names.iter().map(|name| PCWSTR(name.as_ptr())).collect();
        // SAFETY: the pointers refer to NUL-terminated buffers in `names`, alive during the call.
        win32(unsafe { RmRegisterResources(self.0, Some(&pointers), None, None) })
    }

    fn register_processes(&self, processes: &[RM_UNIQUE_PROCESS]) -> io::Result<()> {
        // SAFETY: the slice is valid for the call.
        win32(unsafe { RmRegisterResources(self.0, None, Some(processes), None) })
    }

    /// The programs that use the registered files. A reboot request or an error is a failure.
    fn users(&self) -> io::Result<Vec<RM_PROCESS_INFO>> {
        let mut capacity = 0u32;
        let mut list: Vec<RM_PROCESS_INFO> = Vec::new();
        for _ in 0..8 {
            let mut needed = 0u32;
            let mut have = capacity;
            let mut reasons = 0u32;
            let first = list.as_mut_ptr();
            // SAFETY: `list` holds `capacity` initialised entries and the counters match it.
            let status = unsafe {
                RmGetList(
                    self.0,
                    &mut needed,
                    &mut have,
                    (capacity > 0).then_some(first),
                    &mut reasons,
                )
            };
            if status == ERROR_SUCCESS {
                if reasons != 0 {
                    return Err(io::Error::other(format!(
                        "Windows would need a restart to replace files that are in use (reason {reasons})"
                    )));
                }
                list.truncate(have as usize);
                return Ok(list);
            }
            if status != ERROR_MORE_DATA {
                return win32(status).map(|()| Vec::new());
            }
            capacity = needed.saturating_add(4);
            list = vec![RM_PROCESS_INFO::default(); capacity as usize];
        }
        Err(io::Error::other(
            "The list of running programs keeps changing",
        ))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: ends the session this value started.
        let _ = unsafe { RmEndSession(self.0) };
    }
}

fn app_name(info: &RM_PROCESS_INFO) -> String {
    let name = &info.strAppName;
    String::from_utf16_lossy(
        &name[..name
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(name.len())],
    )
}

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: an owned handle returned by OpenProcess.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A verified Lanterna process: its handle pins the identity, so a reused PID cannot be mistaken for it.
struct Lanterna {
    handle: Process,
    id: RM_UNIQUE_PROCESS,
    /// It is the command line, which has the player's name in a folder of its own.
    command: bool,
}

/// Helper programs the player starts from its own install folder. Casting runs `ffmpeg.exe`, which
/// keeps running (or stays behind) when Lanterna is killed, and holds the install's files.
const HELPER_IMAGES: [&str; 1] = ["ffmpeg.exe"];

/// Whether two paths name one file, compared as Windows compares paths.
fn same_path(a: &Path, b: &Path) -> bool {
    matches!((crate::path_key(a), crate::path_key(b)), (Ok(a), Ok(b)) if a == b)
}

/// Whether `image` is the command line installed with `player`.
fn is_command_image(image: &Path, player: &Path) -> bool {
    player
        .parent()
        .is_some_and(|dir| same_path(image, &dir.join(crate::COMMAND_DIR).join(crate::PLAYER)))
}

/// Whether `image` is `player`, its command line, or one of its helper programs in the same
/// folder.
fn is_player_image(image: &Path, player: &Path) -> bool {
    same_path(image, player)
        || is_command_image(image, player)
        || player.parent().is_some_and(|dir| {
            HELPER_IMAGES
                .iter()
                .any(|helper| same_path(image, &dir.join(helper)))
        })
}

fn same_time(a: FILETIME, b: FILETIME) -> bool {
    a.dwLowDateTime == b.dwLowDateTime && a.dwHighDateTime == b.dwHighDateTime
}

/// The process behind `info` when it is the Lanterna of this install, otherwise `None`.
fn verify(info: &RM_PROCESS_INFO, player: &Path) -> Option<Lanterna> {
    // SAFETY: plain query of a process by id; the handle is owned by `Process`.
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            info.Process.dwProcessId,
        )
    }
    .ok()
    .map(Process)?;
    let (mut created, mut unused) = (FILETIME::default(), FILETIME::default());
    let (mut kernel, mut user) = (FILETIME::default(), FILETIME::default());
    // SAFETY: the handle is open and the outputs are live locals.
    unsafe { GetProcessTimes(handle.0, &mut created, &mut unused, &mut kernel, &mut user) }.ok()?;
    if !same_time(created, info.Process.ProcessStartTime) {
        return None;
    }
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: `buffer` and `length` describe the same live memory.
    unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .ok()?;
    let image = PathBuf::from(
        <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(
            &buffer[..length as usize],
        ),
    );
    is_player_image(&image, player).then_some(Lanterna {
        handle,
        id: info.Process,
        command: is_command_image(&image, player),
    })
}

/// The command line is at work, and an update would cut it short.
#[derive(Debug)]
pub(crate) struct CommandAtWork;

impl std::fmt::Display for CommandAtWork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "Lanterna cannot be updated while its command line is working. Try again when it has finished.",
        )
    }
}

impl std::error::Error for CommandAtWork {}

fn busy(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::ResourceBusy, message)
}

fn still_running(cause: &str) -> io::Error {
    busy(format!(
        "Lanterna cannot be updated because it is still running. Close it and try again. ({cause})"
    ))
}

/// Shuts the given processes down in a session of their own, which the worker ends.
fn shutdown(
    processes: Vec<RM_UNIQUE_PROCESS>,
    timeout: Duration,
    check_cancelled: &dyn Fn() -> io::Result<()>,
) -> io::Result<()> {
    if SHUTDOWN_ACTIVE.swap(true, Ordering::SeqCst) {
        return Err(busy(
            "A previous attempt to close Lanterna is still in progress".into(),
        ));
    }
    let published = Arc::new(AtomicU32::new(0));
    let (sender, receiver) = mpsc::channel();
    let worker_handle = Arc::clone(&published);
    let gate = Arc::new(Mutex::new(ShutdownGate::default()));
    let worker_gate = Arc::clone(&gate);
    std::thread::spawn(move || {
        let result = (|| {
            let session = Session::start()?;
            worker_handle.store(session.0, Ordering::SeqCst);
            session.register_processes(&processes)?;
            {
                // Cancelling while the resources were still being registered must not close anything.
                let mut state = worker_gate
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if state.stopped {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "stopped before the shutdown",
                    ));
                }
                state.started = true;
            }
            // SAFETY: the session is owned by this thread and lives until the end of this closure.
            let status = unsafe { RmShutdown(session.0, 0, None) };
            log::info!("Restart Manager shutdown returned {}", status.0);
            win32(status)
        })();
        worker_handle.store(0, Ordering::SeqCst);
        SHUTDOWN_ACTIVE.store(false, Ordering::SeqCst);
        let _ = sender.send(result);
    });
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let stop = check_cancelled()
            .err()
            .or_else(|| remaining.is_zero().then(|| still_running("timed out")));
        if let Some(error) = stop {
            let started = {
                let mut state = gate.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                state.stopped = true;
                state.started
            };
            if started {
                // The task may not have begun yet, so ask again until the worker is done.
                let give_up = Instant::now() + Duration::from_secs(5);
                loop {
                    let session = published.load(Ordering::SeqCst);
                    if session != 0 {
                        // SAFETY: only asks the session of the worker, if it still runs, to stop.
                        let _ = unsafe { RmCancelCurrentTask(session) };
                    }
                    match receiver.recv_timeout(Duration::from_millis(50)) {
                        Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < give_up => {}
                        _ => break,
                    }
                }
            }
            return Err(error);
        }
        match receiver.recv_timeout(remaining.min(POLL)) {
            Ok(result) => return result.map_err(|error| still_running(&error.to_string())),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(still_running("Restart Manager stopped unexpectedly"));
            }
        }
    }
}

/// Closes the Lanterna that uses `files`. `on_closing` runs once, when there is something to close.
/// Returns at the deadline at the latest, and fails, leaving everything untouched, when anything
/// else uses the files or Lanterna does not leave. With `spare_command` nothing is closed while the
/// command line runs, so its work is not cut short.
pub(crate) fn close_users(
    files: &[PathBuf],
    player: &Path,
    spare_command: bool,
    timeout: Duration,
    on_closing: &mut dyn FnMut(),
    check_cancelled: impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let deadline = Instant::now() + timeout;
    let found = {
        let session = Session::start().map_err(manager_error)?;
        session.register_files(files).map_err(manager_error)?;
        session.users().map_err(manager_error)?
    };
    if found.is_empty() {
        return Ok(());
    }
    let mut ours = Vec::new();
    let mut others = Vec::new();
    for info in &found {
        match verify(info, player) {
            Some(process) => ours.push(process),
            None => others.push(app_name(info)),
        }
    }
    if !others.is_empty() {
        return Err(busy(format!(
            "Lanterna cannot be updated because other programs use its files: {}. Close them and try again.",
            others.join(", ")
        )));
    }
    if spare_command && ours.iter().any(|process| process.command) {
        return Err(io::Error::new(io::ErrorKind::ResourceBusy, CommandAtWork));
    }
    log::info!(
        "Closing before the update: {}",
        found.iter().map(app_name).collect::<Vec<_>>().join(", ")
    );
    on_closing();
    check_cancelled()?;
    shutdown(
        ours.iter().map(|process| process.id).collect(),
        deadline.saturating_duration_since(Instant::now()),
        &check_cancelled,
    )?;
    for process in &ours {
        check_cancelled()?;
        let left = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(u128::from(u32::MAX - 1)) as u32;
        // SAFETY: waits on a handle this function owns.
        if unsafe { WaitForSingleObject(process.handle.0, left) } != WAIT_OBJECT_0 {
            return Err(still_running("it did not exit in time"));
        }
    }
    // Nothing may use the files any more, not even an instance started in the meantime.
    let session = Session::start()?;
    session.register_files(files)?;
    let left = session.users()?;
    if left.is_empty() {
        Ok(())
    } else {
        Err(still_running(
            &left.iter().map(app_name).collect::<Vec<_>>().join(", "),
        ))
    }
}

#[cfg(test)]
mod tests;
