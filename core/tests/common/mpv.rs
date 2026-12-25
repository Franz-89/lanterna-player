//! Locating libmpv and running a test body against it under a timeout.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use super::paths::repo_root;

static SERIAL: Mutex<()> = Mutex::new(());

/// libmpv candidates per platform, after `LANTERNA_MPV_DLL`: the repository's `vendor/libmpv`
/// first, then the usual system locations.
fn default_libmpv_candidates() -> Vec<PathBuf> {
    let vendor = repo_root().join("vendor").join("libmpv");
    if cfg!(windows) {
        vec![vendor.join("libmpv-2.dll")]
    } else if cfg!(target_os = "macos") {
        vec![
            vendor.join("libmpv.2.dylib"),
            vendor.join("libmpv.dylib"),
            PathBuf::from("/opt/homebrew/lib/libmpv.dylib"),
            PathBuf::from("/usr/local/lib/libmpv.dylib"),
        ]
    } else {
        vec![
            vendor.join("libmpv.so.2"),
            PathBuf::from("/usr/lib/x86_64-linux-gnu/libmpv.so.2"),
            PathBuf::from("/usr/lib/libmpv.so.2"),
        ]
    }
}

/// Prints why a test is skipped for lack of a tool. With `LANTERNA_REQUIRE_TOOLS` set, as in a CI
/// job that provides the tools, the test fails instead.
pub fn missing_tool(why: &str) {
    assert!(
        std::env::var_os("LANTERNA_REQUIRE_TOOLS").is_none(),
        "a required tool is missing: {why}"
    );
    eprintln!("SKIPPED: {why}");
}

/// The libmpv to test against, or `None` (after printing why) so the test skips itself.
pub fn dll() -> Option<PathBuf> {
    let candidates = match std::env::var_os("LANTERNA_MPV_DLL") {
        Some(p) => vec![PathBuf::from(p)],
        None => default_libmpv_candidates(),
    };
    let found = candidates.iter().find(|p| p.is_file()).cloned();
    if found.is_none() {
        missing_tool(&format!(
            "libmpv not found (tried {candidates:?}); set LANTERNA_MPV_DLL"
        ));
    }
    found
}

/// Runs `f` on a fresh thread and fails the test if it does not finish within `secs`. Tests are
/// serialised, so timing stays predictable.
pub fn run_mpv<F: FnOnce(PathBuf) + Send + 'static>(secs: u64, f: F) {
    let Some(dll) = dll() else { return };
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        f(dll);
        let _ = tx.send(());
    });
    match rx.recv_timeout(Duration::from_secs(secs)) {
        Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            handle.join().expect("test body panicked")
        }
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            panic!("test timed out after {secs}s (hang?)")
        }
    }
}
