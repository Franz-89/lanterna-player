//! Startup instrumentation (`--measure`): milliseconds since process creation, written as one
//! `LANTERNA_TIMING {...}` line to stdout and to `timings.log` in the data directory
//! (`~/.local/share/Lanterna`: unlike the executable's folder, it is writable once installed).
//! Values not reached yet are written as -1, as on Windows.

use std::io::Write;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Instant;

static ORIGIN: OnceLock<(Instant, i64)> = OnceLock::new();
static WINDOW_MS: AtomicI64 = AtomicI64::new(-1);
static LOADED_MS: AtomicI64 = AtomicI64::new(-1);
static FIRST_FRAME_MS: AtomicI64 = AtomicI64::new(-1);
static EMITTED: AtomicBool = AtomicBool::new(false);

/// Milliseconds the process has existed according to the kernel (start time from `/proc`,
/// 10 ms resolution), or 0 when it cannot be read.
fn elapsed_since_process_start_ms() -> i64 {
    let Ok(stat) = std::fs::read_to_string("/proc/self/stat") else {
        return 0;
    };
    // The command name (field 2) may contain spaces; fields resume after its closing parenthesis.
    // `starttime` is field 22, i.e. the 20th field after the parenthesis (state is the first).
    let Some(start_ticks) = stat
        .rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().nth(19))
        .and_then(|v| v.parse::<i64>().ok())
    else {
        return 0;
    };
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `now` is a valid out-parameter and the clock id is a constant.
    let ok = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) } == 0;
    // SAFETY: plain query with a constant argument.
    let ticks_per_second: i64 = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if !ok || ticks_per_second <= 0 {
        return 0;
    }
    let now_ms = now.tv_sec * 1000 + now.tv_nsec / 1_000_000;
    (now_ms - start_ticks * 1000 / ticks_per_second).max(0)
}

/// Records the process creation time as the origin of all measurements. Call first in `main`.
pub fn init() {
    let _ = ORIGIN.set((Instant::now(), elapsed_since_process_start_ms()));
}

/// Milliseconds since process creation.
pub fn now_ms() -> i64 {
    ORIGIN.get().map_or(0, |(at, offset)| {
        offset + i64::try_from(at.elapsed().as_millis()).unwrap_or(0)
    })
}

/// The window has been painted for the first time (first call only).
pub fn mark_window() {
    let _ = WINDOW_MS.compare_exchange(-1, now_ms(), Ordering::Relaxed, Ordering::Relaxed);
}

/// The file has been loaded by mpv (first call only).
pub fn mark_loaded() {
    let _ = LOADED_MS.compare_exchange(-1, now_ms(), Ordering::Relaxed, Ordering::Relaxed);
}

/// A video frame has been drawn after the file loaded. True on the first such call only: frames
/// drawn before the file is loaded (the black one) do not count.
pub fn mark_first_frame() -> bool {
    LOADED_MS.load(Ordering::Relaxed) >= 0
        && FIRST_FRAME_MS
            .compare_exchange(-1, now_ms(), Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
}

/// Writes the timing line to stdout and appends it to `timings.log` in the data directory.
/// Only the first call writes: the line may be requested by the first frame, a failure and the
/// watchdog.
pub fn emit() {
    if EMITTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let line = format!(
        "LANTERNA_TIMING {{\"impl\":\"linux\",\"window_ms\":{},\"loaded_ms\":{},\"first_frame_ms\":{}}}",
        WINDOW_MS.load(Ordering::Relaxed),
        LOADED_MS.load(Ordering::Relaxed),
        FIRST_FRAME_MS.load(Ordering::Relaxed)
    );
    let dir = lanterna_core::default_dirs().data_dir;
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("timings.log"))
    {
        let _ = writeln!(f, "{line}");
    }
    println!("{line}");
}
