//! Keeps the screen from blanking and the PC from sleeping while a file plays.
//!
//! GTK's `Application::inhibit` talks to the session (GNOME's session manager, or the desktop
//! portal in a sandbox), so the same code works on Wayland and X11. What to hold is the core's
//! decision (`keep_awake`): playing a video, a playing animation, a running slideshow or the clip
//! of a motion photo holds both the idle (screen blanking, screensaver) and the suspend
//! inhibitor; an audio-only file holds only the suspend one, so the screen may still blank while
//! music plays (what mpv does as well: its `stop-screensaver` only applies while there is a video
//! track); a still picture holds nothing.
//! Pausing, the end of the file, closing the window and the empty state release it.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{ApplicationInhibitFlags as Flags, glib};

use lanterna_core::media::profile::{KeepAwake, keep_awake};
use lanterna_core::{MediaInfo, MediaProfile};

use crate::app::controller::{Controller, Update};

/// What to hold for what the core wants kept awake; `None` when nothing should be held.
pub fn wanted_flags(keep: Option<KeepAwake>) -> Option<Flags> {
    match keep {
        None => None,
        Some(KeepAwake::Display) => Some(Flags::IDLE | Flags::SUSPEND),
        Some(KeepAwake::System) => Some(Flags::SUSPEND),
    }
}

/// Whether a picture moves in the window: a video, an animation, a slideshow.
pub fn plays_picture(controller: &Controller) -> bool {
    let st = controller.state();
    // The controller keeps the last file that opened, also once it has ended or the next has failed.
    st.path.is_some()
        && controller.media().is_some_and(|info| {
            let profile = MediaProfile::for_info(&info);
            let motion = st.picture_in_motion();
            keep_awake(true, profile, st.paused, st.eof_reached, motion) == Some(KeepAwake::Display)
        })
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
    /// What the kind of the open file allows.
    profile: Cell<MediaProfile>,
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
            profile: Cell::new(MediaProfile::default()),
            released: Cell::new(false),
        });
        if let Some(info) = controller.media() {
            inner.loaded(&info);
        }
        let weak = Rc::downgrade(&inner);
        controller.subscribe(move |controller, update| {
            let Some(inner) = weak.upgrade() else { return };
            match update {
                Update::Opening => inner.has_media.set(false),
                Update::Loaded(info) => inner.loaded(info),
                // A refusal leaves the file that plays in place: it holds the session as before.
                Update::OpenFailed { failure, .. } if failure.keeps_file() => {
                    inner.has_media.set(controller.media().is_some())
                }
                Update::State
                | Update::Ended(_)
                | Update::Failed(_)
                | Update::Error(_)
                | Update::PlayFailed { .. }
                | Update::OpenFailed { .. } => {}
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
    fn loaded(&self, info: &MediaInfo) {
        self.has_media.set(true);
        self.profile.set(MediaProfile::for_info(info));
    }

    fn update(&self, controller: &Controller) {
        if self.released.get() {
            return;
        }
        let st = controller.state();
        let want = wanted_flags(keep_awake(
            self.has_media.get(),
            self.profile.get(),
            st.paused,
            st.eof_reached,
            st.picture_in_motion(),
        ));
        if want == self.held.get() || (want.is_some() && want == self.refused.get()) {
            return;
        }
        self.refused.set(None);
        self.drop_hold();
        if let Some(flags) = want {
            let cookie = self.app.inhibit(
                Some(&self.window),
                flags,
                Some(crate::i18n::text(crate::i18n::Key::InhibitPlaying)),
            );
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
mod tests;
