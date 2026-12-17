//! Saves what must survive when the session ends: the settings and the resume position.
//!
//! The session can end three ways: the desktop logs out or shuts down (the session manager
//! tells GTK, which emits `query-end`, and then asks the process to stop), the process gets
//! SIGTERM, SIGHUP or SIGINT, or the user closes the window. The first two go through [`end`]; the
//! close button keeps its own path. `end` runs its work once, however many triggers arrive, and the
//! wait for the player (which writes the resume entry as it stops) is bounded, because the session
//! manager kills a client that takes too long.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use adw::prelude::*;

use crate::controller::Controller;
use crate::window;

/// Longest the exit waits for the player to save its position and stop.
pub const SAVE_LIMIT: Duration = Duration::from_secs(3);

/// Where the shutdown has got to. It only moves forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Running,
    Ending,
}

/// Lets the saving work run once, whichever trigger comes first.
pub struct Guard {
    phase: Cell<Phase>,
}

impl Guard {
    pub fn new() -> Self {
        Guard {
            phase: Cell::new(Phase::Running),
        }
    }

    /// True for the first call only: that caller does the work, later ones do nothing.
    pub fn begin(&self) -> bool {
        if self.phase.get() == Phase::Ending {
            return false;
        }
        self.phase.set(Phase::Ending);
        true
    }

    pub fn phase(&self) -> Phase {
        self.phase.get()
    }
}

/// Ends the process if `done` is not set within `limit`; a stuck player must not keep the session
/// waiting. The thread is detached and costs nothing when the exit is quick.
fn exit_if_stuck(done: Arc<AtomicBool>, limit: Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(limit);
        if !done.load(Ordering::SeqCst) {
            eprintln!("lanterna: saving took too long, exiting");
            // SAFETY: ends the process at once, skipping destructors on purpose.
            unsafe { libc::_exit(0) };
        }
    });
}

/// The session is ending (or the process was asked to stop): hide the window, save the settings
/// and the resume position, then quit. Safe to call again.
pub fn end(guard: &Guard, app: &adw::Application, controller: &Controller) {
    if !guard.begin() {
        return;
    }
    let done = Arc::new(AtomicBool::new(false));
    exit_if_stuck(done.clone(), SAVE_LIMIT);
    let window = app.active_window();
    if let Some(window) = &window {
        window.set_visible(false);
    }
    let geometry = window
        .and_then(|w| w.downcast::<adw::ApplicationWindow>().ok())
        .map(|w| window::capture_geometry(&w));
    controller.save_on_close(geometry);
    // The player saves the resume position first, then stops mpv; it is joined before returning.
    controller.shutdown();
    done.store(true, Ordering::SeqCst);
    app.quit();
}

/// Connects the triggers to [`end`]: the session manager's `query-end` and the stop signals.
pub fn install(app: &adw::Application, controller: &Rc<Controller>) {
    let guard = Rc::new(Guard::new());
    // Registers with the session manager (or the portal in a sandbox) so GTK hears about logout.
    app.set_register_session(true);
    app.connect_query_end({
        let (guard, controller) = (guard.clone(), controller.clone());
        // Only a question so far: the user may still cancel the logout. Settings are cheap to save.
        move |app| {
            if guard.phase() == Phase::Running {
                let geometry = app
                    .active_window()
                    .and_then(|w| w.downcast::<adw::ApplicationWindow>().ok())
                    .map(|w| window::capture_geometry(&w));
                controller.save_on_close(geometry);
            }
        }
    });
    for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        let (app, controller, guard) = (app.clone(), controller.clone(), guard.clone());
        crate::on_unix_signal(signal, move || end(&guard, &app, &controller));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_trigger_does_the_work() {
        let guard = Guard::new();
        assert_eq!(guard.phase(), Phase::Running);
        assert!(guard.begin());
        assert_eq!(guard.phase(), Phase::Ending);
        assert!(!guard.begin());
        assert!(!guard.begin());
        assert_eq!(guard.phase(), Phase::Ending);
    }
}
