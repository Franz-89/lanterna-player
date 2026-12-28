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
        let handled = ctrlc::set_handler(move || {
            if asked.swap(true, Ordering::SeqCst) {
                std::process::exit(crate::STOPPED);
            }
        });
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

#[cfg(test)]
mod tests;
