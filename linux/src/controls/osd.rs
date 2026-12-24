//! The on-screen messages and the play/pause glyph.

use crate::a11y;
use crate::app::state::Drag;
use crate::app::state::Inner;
use crate::app::state::alive;
use crate::controls::notice::Severity;
use crate::draw::anim::Target;
use crate::i18n::{self, Key};
use crate::theme;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;
use std::time::Duration;

impl Inner {
    // ------------------------------------------------------------------ OSD and glyph

    /// Shows a playback message. `render` builds the text in the active language and is kept, so a
    /// language switch while the message is visible renders it again (see `refresh_osd`).
    pub(crate) fn osd(self: &Rc<Self>, render: impl Fn() -> String + 'static, hold: Duration) {
        self.osd_as(Severity::Info, render, hold);
    }

    /// Shows a warning: something works, but degraded or only in part. It carries its icon and
    /// stays as long as problems do.
    pub(crate) fn osd_warning(self: &Rc<Self>, render: impl Fn() -> String + 'static) {
        self.osd_as(Severity::Warning, render, Severity::Warning.hold());
    }

    /// Shows an error: an action failed. It carries its icon and stays as long as problems do.
    pub(crate) fn osd_error(self: &Rc<Self>, render: impl Fn() -> String + 'static) {
        self.osd_as(Severity::Error, render, Severity::Error.hold());
    }

    /// Like [`Inner::osd`], with the severity that picks the icon beside the text.
    pub(crate) fn osd_as(
        self: &Rc<Self>,
        severity: Severity,
        render: impl Fn() -> String + 'static,
        hold: Duration,
    ) {
        self.s.borrow_mut().osd_preparing = false;
        let text = render();
        // The picture is not enough for a screen reader user: say the message too.
        let dragged = self.s.borrow().drag != Drag::None;
        if let Some((say, priority)) = a11y::announcement(&text, dragged) {
            self.layer.announce(&say, priority.gtk());
        }
        self.layer.with(|m| {
            m.osd_text = text;
            m.osd_severity = severity;
        });
        self.s.borrow_mut().osd_render = Some(Rc::new(render));
        self.animate(Target::Osd, 1.0, theme::OSD_FADE_IN);
        self.layer.queue_draw();
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(theme::OSD_FADE_IN + hold, move || {
            alive(&weak, |i| {
                i.s.borrow_mut().osd_timer = None;
                i.animate(Target::Osd, 0.0, theme::OSD_FADE_OUT);
            })
        });
        if let Some(old) = self.s.borrow_mut().osd_timer.replace(id) {
            old.remove();
        }
    }

    /// A Blender file is being made ready: the message stays however long Blender takes, and goes when the
    /// preparation ends unless another message took its place.
    pub(crate) fn osd_preparing(self: &Rc<Self>, preparing: bool) {
        if preparing {
            self.osd(
                || i18n::text(Key::ModelBlenderPreparing).to_owned(),
                lanterna_core::model3d::PREPARING_HOLD,
            );
            self.s.borrow_mut().osd_preparing = true;
        } else if std::mem::take(&mut self.s.borrow_mut().osd_preparing) {
            if let Some(timer) = self.s.borrow_mut().osd_timer.take() {
                timer.remove();
            }
            self.animate(Target::Osd, 0.0, theme::OSD_FADE_OUT);
        }
    }

    /// Renders the visible message again after the interface language changed.
    pub(crate) fn refresh_osd(self: &Rc<Self>) {
        let render = self.s.borrow().osd_render.clone();
        if let Some(render) = render {
            self.layer.with(|m| m.osd_text = render());
        }
        // The status line speaks the language too.
        self.sync_bar();
    }

    pub(crate) fn pop_glyph(self: &Rc<Self>, playing: bool) {
        // A file without a picture has nothing to flash it over.
        if !self.profile().picture {
            return;
        }
        self.layer.with(|m| {
            m.glyph_playing = playing;
            m.glyph_progress = 0.0;
        });
        self.s.borrow_mut().anim.cancel(Target::Glyph);
        self.animate(Target::Glyph, 1.0, theme::GLYPH_ANIM);
        self.layer.queue_draw();
    }
}
