//! The cast mode as a state machine lives in the core (`lanterna_core::cast::machine`); here its
//! phases and notices get their texts.

pub(crate) use lanterna_core::cast::machine::{
    Effect, Leave, Machine, Notice, Phase, Tv, plan_notice,
};

use crate::i18n::Key;

/// The word shown after "Casting to <TV>".
pub(crate) fn phase_key(phase: Phase) -> Key {
    match phase {
        Phase::Connecting => Key::CastStateConnecting,
        Phase::Waiting => Key::CastStateWaiting,
        Phase::Playing => Key::CastStatePlaying,
        Phase::Paused => Key::CastStatePaused,
        Phase::Error => Key::CastStateError,
    }
}

/// The message for a notice of the machine or of the plan.
pub(crate) fn notice_key(notice: Notice) -> Key {
    match notice {
        Notice::AcceptHint => Key::CastHintAccept,
        Notice::NoConnection => Key::CastHintNoConnection,
        Notice::SubtitleUnavailable => Key::CastSubtitleUnavailable,
        Notice::ColorsDiffer => Key::CastColorsDiffer,
    }
}
