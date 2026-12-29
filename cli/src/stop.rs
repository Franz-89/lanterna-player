//! Ctrl+C, and what stops a command as it does: SIGTERM, a terminal that goes away, the console
//! closing on Windows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

/// The flag that says the command was asked to stop. The first Ctrl+C sets it, and the command
/// ends by itself, clearing what is half written; a second one ends the program at once.
pub fn on_ctrl_c() -> Arc<AtomicBool> {
    static STOP: OnceLock<Arc<AtomicBool>> = OnceLock::new();
    let stop = STOP.get_or_init(|| {
        let stop = Arc::new(AtomicBool::new(false));
        let asked = Arc::clone(&stop);
        // `nohup` asks that a closed terminal change nothing, and the handler takes that signal too.
        #[cfg(unix)]
        let hangup_ignored = hangup_is_ignored();
        let handled = ctrlc::set_handler(move || {
            if asked.swap(true, Ordering::SeqCst) {
                std::process::exit(crate::STOPPED);
            }
        });
        #[cfg(unix)]
        if hangup_ignored {
            ignore_hangup();
        }
        if let Err(e) = handled {
            // Ctrl+C then ends the program as the system does.
            crate::output::Output::new(false, false).message(&format!(
                "lanterna: Ctrl+C will not clean up behind itself: {e}"
            ));
        }
        stop
    });
    Arc::clone(stop)
}

/// Whether the program was started with SIGHUP ignored.
#[cfg(unix)]
#[allow(unsafe_code)]
fn hangup_is_ignored() -> bool {
    // SAFETY: with no new action, `sigaction` only writes what is set now into `now`, a struct of
    // plain numbers for which zero is a value.
    unsafe {
        let mut now: libc::sigaction = std::mem::zeroed();
        libc::sigaction(libc::SIGHUP, std::ptr::null(), &mut now) == 0
            && now.sa_sigaction == libc::SIG_IGN
    }
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn ignore_hangup() {
    // SAFETY: ignoring a signal runs no code of this program.
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
}

#[cfg(test)]
mod tests;
