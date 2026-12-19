//! Startup instrumentation (`--measure`): milliseconds since process creation, written as one
//! `LANTERNA_TIMING {...}` line to stdout and to `timings.log` next to the executable.

use std::io::Write;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE, FILE_SHARE_WRITE, OPEN_EXISTING,
    WriteFile,
};
use windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::core::w;

static T0: AtomicU64 = AtomicU64::new(0);
static WINDOW_MS: AtomicI64 = AtomicI64::new(-1);
static LOADED_MS: AtomicI64 = AtomicI64::new(-1);
static FIRST_FRAME_MS: AtomicI64 = AtomicI64::new(-1);

fn filetime_u64(f: FILETIME) -> u64 {
    (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)
}

/// Records the process creation time as the origin of all measurements. Call first in `main`.
pub fn init() {
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: plain out-parameters on live stack variables.
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    if ok.is_ok() {
        T0.store(filetime_u64(created), Ordering::Relaxed);
    }
}

/// Milliseconds since process creation.
pub fn now_ms() -> i64 {
    // SAFETY: no arguments, returns a value.
    let now = filetime_u64(unsafe { GetSystemTimePreciseAsFileTime() });
    (now as i64 - T0.load(Ordering::Relaxed) as i64) / 10_000
}

pub fn mark_window() {
    WINDOW_MS.store(now_ms(), Ordering::Relaxed);
}

/// The file is loaded, given the instant the core received mpv's FILE_LOADED (first call only).
pub fn mark_loaded_at(at: std::time::Instant) {
    let ago = i64::try_from(at.elapsed().as_millis()).unwrap_or(0);
    let _ = LOADED_MS.compare_exchange(-1, now_ms() - ago, Ordering::Relaxed, Ordering::Relaxed);
}

/// The first frame after loading is on screen (first call only, and only after `mark_loaded`).
pub fn mark_first_frame() {
    if LOADED_MS.load(Ordering::Relaxed) >= 0 {
        let _ = FIRST_FRAME_MS.compare_exchange(-1, now_ms(), Ordering::Relaxed, Ordering::Relaxed);
    }
}

pub fn first_frame_done() -> bool {
    FIRST_FRAME_MS.load(Ordering::Relaxed) >= 0
}

/// Writes the timing line to `timings.log` and to the parent console / redirected stdout.
pub fn emit() {
    let line = format!(
        "LANTERNA_TIMING {{\"impl\":\"windows\",\"window_ms\":{},\"loaded_ms\":{},\"first_frame_ms\":{}}}",
        WINDOW_MS.load(Ordering::Relaxed),
        LOADED_MS.load(Ordering::Relaxed),
        FIRST_FRAME_MS.load(Ordering::Relaxed)
    );
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("timings.log"))
    {
        let _ = writeln!(f, "{line}");
    }
    // SAFETY: Win32 console calls with valid arguments; the handle is only used for one write.
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        let mut h = GetStdHandle(STD_OUTPUT_HANDLE).unwrap_or_default();
        if h.is_invalid() || h.0.is_null() {
            h = CreateFileW(
                w!("CONOUT$"),
                FILE_GENERIC_WRITE.0,
                FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                Some(HANDLE::default()),
            )
            .unwrap_or_default();
        }
        if !h.is_invalid() && !h.0.is_null() {
            let bytes = format!("{line}\r\n");
            let mut written = 0u32;
            let _ = WriteFile(h, Some(bytes.as_bytes()), Some(&mut written), None);
        }
    }
}
