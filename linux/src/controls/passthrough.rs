//! Audio passthrough: while the sound goes undecoded to a receiver, only the receiver sets the
//! volume, so every way of changing it here says so instead of doing nothing.

use std::rc::Rc;

use crate::app::state::Inner;
use crate::i18n::{self, Key};

/// Whether the volume is out of reach: the player sends the sound as it is to a receiver (the
/// negotiated output, not just the setting) and no TV is being cast to.
pub(crate) fn volume_locked(bitstream_output: bool, casting: bool) -> bool {
    bitstream_output && !casting
}

impl Inner {
    pub(crate) fn passthrough_active(&self) -> bool {
        volume_locked(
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

#[cfg(test)]
mod tests {
    use super::volume_locked;

    #[test]
    fn the_volume_is_locked_only_for_a_negotiated_bitstream_output_without_a_cast() {
        assert!(volume_locked(true, false));
        assert!(!volume_locked(false, false));
        assert!(!volume_locked(true, true));
        assert!(!volume_locked(false, true));
    }
}
