//! Saves what must survive when the session ends: the settings and the resume position.
//!
//! The session can end in three ways. The desktop logs out or shuts down: the session manager
//! (GNOME's, or the desktop portal in the Flatpak) tells GTK, which emits `query-end` and later
//! quits the application. The process gets SIGTERM, SIGHUP or SIGINT. Or the user closes the
//! window. Every way ends in the application's `shutdown` handler in `main.rs`, which releases the
//! renderer with the GL context current and then stops the player (the player writes the resume
//! position as it stops); the signals only get there through [`end`], which first saves the
//! settings and quits the main loop. A deadline ([`arm_deadline`]) covers the whole cleanup,
//! because the session manager kills a client that takes too long.
//!
//! `query-end` is only a question (the user can cancel), so it checkpoints the settings and the
//! resume position and leaves everything running. The core also saves the position every 15 s
//! while playing, which is what is left if the process is killed without any warning.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use adw::prelude::*;

use crate::controller::Controller;
use crate::window;

/// Longest the exit waits for the cleanup (player saving its position and stopping).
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

    pub fn is_ending(&self) -> bool {
        self.phase.get() == Phase::Ending
    }
}

const IDLE: u8 = 0;
const ARMED: u8 = 1;
const FINISHED: u8 = 2;
const EXPIRED: u8 = 3;

/// A deadline for the cleanup: armed once, then either finished in time or expired, never both.
pub struct Deadline {
    state: AtomicU8,
}

impl Deadline {
    pub const fn new() -> Self {
        Deadline {
            state: AtomicU8::new(IDLE),
        }
    }

    fn change(&self, from: u8, to: u8) -> bool {
        self.state
            .compare_exchange(from, to, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    /// True for the first call only.
    pub fn arm(&self) -> bool {
        self.change(IDLE, ARMED)
    }

    /// The cleanup is done. False if the deadline had already expired (or was never armed).
    pub fn finish(&self) -> bool {
        self.change(ARMED, FINISHED)
    }

    /// Armed and still running: neither finished nor expired.
    pub fn is_armed(&self) -> bool {
        self.state.load(Ordering::SeqCst) == ARMED
    }

    /// The time is up. True only if the cleanup had not finished: then the caller ends the process.
    pub fn expire(&self) -> bool {
        self.change(ARMED, EXPIRED)
    }
}

static DEADLINE: Deadline = Deadline::new();

/// Starts the deadline (once): if [`cleanup_done`] is not called within [`SAVE_LIMIT`] the process
/// ends at once. The thread is detached and costs nothing when the exit is quick.
pub fn arm_deadline() {
    if !DEADLINE.arm() {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(SAVE_LIMIT);
        if DEADLINE.expire() {
            // SAFETY: ends the process at once, skipping destructors and any lock on purpose; it
            // does nothing else first (printing could block or panic).
            unsafe { libc::_exit(0) };
        }
    });
}

/// The deadline is running (the session is ending and the cleanup has not finished).
pub fn deadline_armed() -> bool {
    DEADLINE.is_armed()
}

/// The cleanup finished: the deadline no longer applies.
pub fn cleanup_done() {
    DEADLINE.finish();
}

fn geometry_of(app: &adw::Application) -> Option<lanterna_core::WindowGeometry> {
    app.active_window()
        .and_then(|w| w.downcast::<adw::ApplicationWindow>().ok())
        .map(|w| window::capture_geometry(&w))
}

/// The process was asked to stop: hide the window, save the settings and quit the main loop; the
/// application's shutdown handler then stops the player (saving the resume position). Safe to
/// call again.
pub fn end(guard: &Guard, app: &adw::Application, controller: &Controller) {
    if !guard.begin() {
        return;
    }
    arm_deadline();
    let geometry = geometry_of(app);
    if let Some(window) = app.active_window() {
        window.set_visible(false);
    }
    controller.save_on_close(geometry);
    app.quit();
}

/// Connects the triggers: the session manager's `query-end` and the stop signals. GTK 4.22 and
/// later always register with the session manager (the `register-session` property is ignored),
/// and the Flatpak runtime ships 4.24, so nothing has to be switched on.
pub fn install(app: &adw::Application, controller: &Rc<Controller>) {
    let guard = Rc::new(Guard::new());
    app.connect_query_end({
        let (guard, controller) = (guard.clone(), controller.clone());
        move |app| {
            if !guard.is_ending() {
                controller.checkpoint(geometry_of(app));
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
        assert!(!guard.is_ending());
        assert!(guard.begin());
        assert!(guard.is_ending());
        assert!(!guard.begin());
        assert!(!guard.begin());
    }

    #[test]
    fn the_deadline_is_armed_once_and_finishes_or_expires_never_both() {
        let d = Deadline::new();
        assert!(!d.finish(), "not armed yet");
        assert!(!d.expire());
        assert!(d.arm());
        assert!(!d.arm());
        assert!(d.finish());
        assert!(!d.expire(), "finished in time: the process is not ended");

        let late = Deadline::new();
        assert!(late.arm());
        assert!(late.expire());
        assert!(!late.finish());
    }
}
