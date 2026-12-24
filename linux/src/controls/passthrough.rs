//! Audio passthrough: while the sound goes undecoded to a receiver, only the receiver sets the
//! volume, so every way of changing it here says so instead of doing nothing.

use std::rc::Rc;

use crate::app::state::Inner;
use crate::i18n::{self, Key};

impl Inner {
    pub(crate) fn passthrough_active(&self) -> bool {
        lanterna_core::volume_locked(
            self.controller.state().audio_passthrough,
            self.cast_active(),
        )
    }

    /// Tells the user that the receiver sets the volume. True when it does, and the change that
    /// asked for it must not go further.
    pub(crate) fn passthrough_volume_notice(self: &Rc<Self>) -> bool {
        if !self.passthrough_active() {
            return false;
        }
        self.osd(
            || i18n::text(Key::VolumePassthrough).to_owned(),
            crate::theme::OSD_HOLD,
        );
        true
    }
}
