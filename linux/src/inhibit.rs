//! Keeps the screen from blanking and the PC from sleeping while a file plays.
//!
//! GTK's `Application::inhibit` talks to the session (GNOME's session manager, or the desktop
//! portal in a sandbox), so the same code works on Wayland and X11. Playing a video holds both the
//! idle (screen blanking, screensaver) and the suspend inhibitor; an audio-only file holds only the
//! suspend one, so the screen may still blank while music plays (what mpv does as well: its
//! `stop-screensaver` only applies while there is a video track). Pausing, the end of the file,
//! closing the window and the empty state release it.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{ApplicationInhibitFlags as Flags, glib};

use crate::controller::{Controller, Update};

/// What to hold for the current playback; `None` when nothing should be held.
pub fn wanted_flags(playing: bool, has_video: bool) -> Option<Flags> {
    match (playing, has_video) {
        (false, _) => None,
        (true, true) => Some(Flags::IDLE | Flags::SUSPEND),
        (true, false) => Some(Flags::SUSPEND),
    }
}

struct Inner {
    app: gtk::Application,
    window: gtk::Window,
    /// 0 when nothing is held.
    cookie: Cell<u32>,
    held: Cell<Option<Flags>>,
    /// Flags the session refused: not asked again until what is wanted changes.
    refused: Cell<Option<Flags>>,
    has_media: Cell<bool>,
    has_video: Cell<bool>,
    /// The window is closing: nothing is held again.
    released: Cell<bool>,
}

pub struct Inhibitor {
    inner: Rc<Inner>,
}

impl Inhibitor {
    pub fn start(
        app: &gtk::Application,
        window: &gtk::Window,
        controller: &Rc<Controller>,
    ) -> Inhibitor {
        let inner = Rc::new(Inner {
            app: app.clone(),
            window: window.clone(),
            cookie: Cell::new(0),
            held: Cell::new(None),
            refused: Cell::new(None),
            has_media: Cell::new(false),
            has_video: Cell::new(false),
            released: Cell::new(false),
        });
        if let Some(info) = controller.media() {
            inner.has_media.set(true);
            inner.has_video.set(info.video_width > 0);
        }
        let weak = Rc::downgrade(&inner);
        controller.subscribe(move |controller, update| {
            let Some(inner) = weak.upgrade() else { return };
            match update {
                Update::Opening => {
                    inner.has_media.set(false);
                    inner.has_video.set(false);
                }
                Update::Loaded(info) => {
                    inner.has_media.set(true);
                    inner.has_video.set(info.video_width > 0);
                }
                Update::State | Update::Ended(_) | Update::Failed(_) | Update::Error(_) => {}
                _ => return,
            }
            inner.update(controller);
        });
        window.connect_close_request({
            let weak = Rc::downgrade(&inner);
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    inner.release();
                }
                glib::Propagation::Proceed
            }
        });
        inner.update(controller);
        Inhibitor { inner }
    }

    pub fn shutdown(&self) {
        self.inner.release();
    }
}

impl Inner {
    fn update(&self, controller: &Controller) {
        if self.released.get() {
            return;
        }
        let st = controller.state();
        let playing = self.has_media.get() && !st.paused && !st.eof_reached;
        let want = wanted_flags(playing, self.has_video.get());
        if want == self.held.get() || (want.is_some() && want == self.refused.get()) {
            return;
        }
        self.refused.set(None);
        self.drop_hold();
        if let Some(flags) = want {
            let cookie = self
                .app
                .inhibit(Some(&self.window), flags, Some("Playing a file"));
            if cookie != 0 {
                self.cookie.set(cookie);
                self.held.set(Some(flags));
            } else {
                self.refused.set(Some(flags));
                eprintln!("lanterna: the session refused to inhibit sleep");
            }
        }
    }

    fn drop_hold(&self) {
        let cookie = self.cookie.replace(0);
        if cookie != 0 {
            self.app.uninhibit(cookie);
        }
        self.held.set(None);
    }

    fn release(&self) {
        self.released.set(true);
        self.drop_hold();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_holds_idle_and_suspend() {
        assert_eq!(wanted_flags(true, true), Some(Flags::IDLE | Flags::SUSPEND));
    }

    #[test]
    fn audio_only_holds_suspend_only() {
        assert_eq!(wanted_flags(true, false), Some(Flags::SUSPEND));
    }

    #[test]
    fn paused_or_empty_holds_nothing() {
        assert_eq!(wanted_flags(false, true), None);
        assert_eq!(wanted_flags(false, false), None);
    }
}
