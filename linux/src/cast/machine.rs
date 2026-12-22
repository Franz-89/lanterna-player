//! The texts for what the core says of a cast.

use lanterna_core::cast::machine::{Notice, Phase};
use lanterna_core::cast::session::{Failure, Message};

use crate::controls::notice::Severity;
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

/// The text for a message of the cast mode, and how serious it is.
pub(crate) fn message_text(message: Message) -> (Key, Severity) {
    match message {
        // Asking to accept is an instruction, the others say something does not work as it should.
        Message::Notice(Notice::AcceptHint) => (Key::CastHintAccept, Severity::Info),
        Message::Notice(Notice::NoConnection) => (Key::CastHintNoConnection, Severity::Warning),
        Message::Notice(Notice::SubtitleUnavailable) => {
            (Key::CastSubtitleUnavailable, Severity::Warning)
        }
        Message::Notice(Notice::ColorsDiffer) => (Key::CastColorsDiffer, Severity::Warning),
        Message::CommandFailed => (Key::CastCommandFailed, Severity::Error),
        Message::Ended => (Key::CastEnded, Severity::Info),
        Message::StoppedOnTv => (Key::CastStoppedOnTv, Severity::Info),
        Message::Lost => (Key::CastLost, Severity::Error),
        Message::MayStillPlay => (Key::CastMayStillPlay, Severity::Warning),
        Message::Failed(Failure::NoEncoder) => (Key::CastNoEncoder, Severity::Error),
        Message::Failed(Failure::NoFfmpeg) => (Key::CastNoFfmpeg, Severity::Error),
        // There is no firewall step on Linux.
        Message::Failed(
            Failure::Other
            | Failure::NotStarted
            | Failure::FirewallDeclined
            | Failure::FirewallError,
        ) => (Key::CastFailed, Severity::Error),
    }
}
