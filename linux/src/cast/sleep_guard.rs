//! Keeps the computer awake while a TV plays the file.

use super::*;

// ---------------------------------------------------------------------------------------------
// No sleep while casting
// ---------------------------------------------------------------------------------------------

/// Keeps the computer from suspending (the screen may still blank: the local playback is paused
/// while the TV plays) for as long as it lives. A `SUSPEND` inhibitor of the application, like
/// the one `inhibit.rs` holds while a file plays here.
pub struct SleepGuard {
    app: Option<gtk::Application>,
    cookie: u32,
}

impl SleepGuard {
    pub fn new(app: Option<gtk::Application>, window: Option<&gtk::Window>) -> SleepGuard {
        let cookie = app.as_ref().map_or(0, |app| {
            app.inhibit(
                window,
                gtk::ApplicationInhibitFlags::SUSPEND,
                Some(crate::i18n::text(crate::i18n::Key::InhibitCasting)),
            )
        });
        if app.is_some() && cookie == 0 {
            log::warn!("cast: the session refused to inhibit suspend");
        }
        SleepGuard { app, cookie }
    }
}

impl Drop for SleepGuard {
    fn drop(&mut self) {
        if let (Some(app), true) = (&self.app, self.cookie != 0) {
            app.uninhibit(self.cookie);
        }
    }
}
