//! Single instance: a second `lanterna.exe [file ...]` hands its selection to the running window
//! (named mutex scoped to the user session, `WM_COPYDATA` to a window found by class name) and
//! exits. The check costs a few microseconds for the first instance.

use std::ffi::c_void;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, GetClassNameW, GetPropW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SendMessageTimeoutW, SetPropW, WM_COPYDATA,
};
use windows::core::{BOOL, PCWSTR, w};

use crate::util::wide;

/// Class name of the main window (shared with the window module and the test scripts).
pub const MAIN_CLASS_NAME: &str = "LanternaMain";
/// Marks `WM_COPYDATA` messages that carry NUL-separated paths to open.
const OPEN_REQUEST: usize = 0x4C4E_5441;
/// How long a second instance waits for the first one's window to appear.
const WAIT_FOR_WINDOW: Duration = Duration::from_secs(5);

/// What the first instance is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// An empty selection only brings the window forward.
    pub files: Vec<PathBuf>,
}

static PENDING: Mutex<Vec<Request>> = Mutex::new(Vec::new());

/// Hash of the profile directory: instances with different profiles do not hand off to each other.
pub fn instance_key(profile: Option<&Path>) -> u32 {
    let text = profile.map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
    text.bytes().fold(0x811C_9DC5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// Keeps the instance mutex alive for the life of the process.
pub struct Guard(HANDLE);

impl Drop for Guard {
    fn drop(&mut self) {
        // SAFETY: the handle was created by `claim` and is closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Outcome of [`claim`].
pub enum Role {
    /// This process is the (only) instance: start the application.
    Primary(Option<Guard>),
    /// The request went to the running instance: exit.
    HandedOff,
}

/// Becomes the primary instance, or hands the selection to the running one.
pub fn claim(key: u32, files: &[PathBuf]) -> Role {
    let name = wide(&format!("Local\\Lanterna.Instance.{key:08x}"));
    // SAFETY: the name is NUL terminated and outlives the call.
    let (mutex, already) = unsafe {
        let mutex = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
        (mutex, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    let Ok(mutex) = mutex else { return Role::Primary(None) };
    if !already {
        return Role::Primary(Some(Guard(mutex)));
    }
    // SAFETY: the duplicate handle is not needed.
    unsafe {
        let _ = CloseHandle(mutex);
    }
    let absolute: Vec<_> = files.iter().map(|f| std::path::absolute(f).unwrap_or_else(|_| f.clone())).collect();
    let started = Instant::now();
    loop {
        if let Some(hwnd) = find_window(key) {
            return if send(hwnd, &absolute) { Role::HandedOff } else { Role::Primary(None) };
        }
        if started.elapsed() > WAIT_FOR_WINDOW {
            // The other instance never showed a window (it is shutting down): run on our own.
            return Role::Primary(None);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Tags the main window so other instances of the same profile can find it.
pub fn tag_window(hwnd: HWND, key: u32) {
    // SAFETY: setting a property on our own window; 0 would read as "absent", hence the offset.
    unsafe {
        let _ = SetPropW(hwnd, w!("Lanterna.Instance"), Some(HANDLE((key as usize + 1) as *mut c_void)));
    }
}

fn find_window(key: u32) -> Option<HWND> {
    struct Search {
        key: usize,
        found: Option<HWND>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the `Search` passed by `find_window` below.
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut class = [0u16; 32];
        // SAFETY: plain queries on a window handle supplied by the system.
        let (len, tag) = unsafe { (GetClassNameW(hwnd, &mut class), GetPropW(hwnd, w!("Lanterna.Instance"))) };
        let name = String::from_utf16_lossy(&class[..len.max(0) as usize]);
        if name == MAIN_CLASS_NAME && tag.0 as usize == search.key.wrapping_add(1) {
            search.found = Some(hwnd);
            return false.into();
        }
        true.into()
    }
    let mut search = Search { key: key as usize, found: None };
    // SAFETY: `search` outlives the enumeration.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&raw mut search as isize));
    }
    search.found
}

/// Lets the running instance take the foreground, then sends it the request.
fn encode(files: &[PathBuf]) -> Vec<u16> {
    let mut payload = Vec::new();
    for (i, file) in files.iter().enumerate() {
        if i > 0 {
            payload.push(0);
        }
        payload.extend(file.as_os_str().encode_wide());
    }
    payload
}

fn send(hwnd: HWND, files: &[PathBuf]) -> bool {
    let payload = encode(files);
    let data = COPYDATASTRUCT {
        dwData: OPEN_REQUEST,
        cbData: (payload.len() * 2) as u32,
        lpData: payload.as_ptr() as *mut c_void,
    };
    // SAFETY: `data` and `payload` outlive the synchronous call.
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        // This process was just started by the user, so it may hand over the right to the foreground.
        let _ = AllowSetForegroundWindow(pid);
        let mut result = 0usize;
        SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&raw const data as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            5000,
            Some(&mut result),
        )
        .0 != 0
    }
}

/// Reads a `WM_COPYDATA` of ours. `None` when the message is somebody else's.
pub fn decode(lparam: LPARAM) -> Option<Request> {
    if lparam.0 == 0 {
        return None;
    }
    // SAFETY: for WM_COPYDATA, `lparam` points to a COPYDATASTRUCT valid during the message.
    unsafe {
        let data = &*(lparam.0 as *const COPYDATASTRUCT);
        if data.dwData != OPEN_REQUEST || !data.cbData.is_multiple_of(2) {
            return None;
        }
        let units = data.cbData as usize / 2;
        if units == 0 {
            return Some(Request { files: Vec::new() });
        }
        if data.lpData.is_null() {
            return None;
        }
        let text = std::slice::from_raw_parts(data.lpData as *const u16, units);
        let files = text.split(|&unit| unit == 0).filter(|path| !path.is_empty())
            .map(|path| PathBuf::from(std::ffi::OsString::from_wide(path))).collect();
        Some(Request { files })
    }
}

/// Queues a request for the UI thread (the handler runs inside a sent message).
pub fn push(request: Request) {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).push(request);
}

pub fn take_pending() -> Vec<Request> {
    std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_have_distinct_keys() {
        assert_eq!(instance_key(None), instance_key(None));
        assert_ne!(instance_key(None), instance_key(Some(Path::new("C:\\a"))));
        assert_eq!(instance_key(Some(Path::new("C:\\A"))), instance_key(Some(Path::new("c:\\a"))));
    }

    #[test]
    fn requests_survive_the_copy_data_round_trip() {
        let paths = ["C:\\Video\\Caff\u{e8}.mp4", "D:\\Other videos\\a.mkv"].map(PathBuf::from);
        let payload = encode(&paths);
        let data = COPYDATASTRUCT { dwData: OPEN_REQUEST, cbData: (payload.len() * 2) as u32, lpData: payload.as_ptr() as *mut c_void };
        let request = decode(LPARAM(&raw const data as isize)).expect("our request");
        assert_eq!(request.files, paths);
        let focus_only = COPYDATASTRUCT { dwData: OPEN_REQUEST, cbData: 0, lpData: std::ptr::null_mut() };
        assert_eq!(decode(LPARAM(&raw const focus_only as isize)), Some(Request { files: Vec::new() }));
        let foreign = COPYDATASTRUCT { dwData: 7, cbData: 0, lpData: std::ptr::null_mut() };
        assert_eq!(decode(LPARAM(&raw const foreign as isize)), None);
    }

    #[test]
    fn first_claim_wins_and_second_finds_no_window() {
        let key = instance_key(Some(Path::new("unit-test-profile-claim")));
        let first = claim(key, &[]);
        assert!(matches!(first, Role::Primary(Some(_))));
        drop(first);
        assert!(matches!(claim(key, &[]), Role::Primary(Some(_))), "released with the guard");
    }
}
