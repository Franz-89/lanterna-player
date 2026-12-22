//! The texts for what the core says of a cast.

use crate::controls::osd::Osd;
use crate::strings::Key;
use lanterna_core::cast::machine::{Notice, Phase};
use lanterna_core::cast::session::{Failure, Message};

/// The word shown after "Casting to <TV>".
pub fn phase_key(phase: Phase) -> Key {
    match phase {
        Phase::Connecting => Key::CastStateConnecting,
        Phase::Waiting => Key::CastStateWaiting,
        Phase::Playing => Key::CastStatePlaying,
        Phase::Paused => Key::CastStatePaused,
        Phase::Error => Key::CastStateError,
    }
}

/// The text for a message of the cast mode, and how serious it is.
pub(crate) fn message_osd(message: Message) -> Osd {
    match message {
        // Asking to accept is an instruction, the others say something does not work as it should.
        Message::Notice(Notice::AcceptHint) => Key::CastHintAccept.into(),
        Message::Notice(Notice::NoConnection) => Osd::warning(Key::CastHintNoConnection),
        Message::Notice(Notice::SubtitleUnavailable) => Osd::warning(Key::CastSubtitleUnavailable),
        Message::Notice(Notice::ColorsDiffer) => Osd::warning(Key::CastColorsDiffer),
        Message::CommandFailed => Osd::error(Key::CastCommandFailed),
        Message::Ended => Key::CastEnded.into(),
        Message::StoppedOnTv => Key::CastStoppedOnTv.into(),
        Message::Lost => Osd::error(Key::CastLost),
        Message::MayStillPlay => Osd::warning(Key::CastMayStillPlay),
        Message::Failed(Failure::FirewallDeclined) => Osd::error(Key::CastFirewallDeclined),
        Message::Failed(Failure::FirewallError) => Osd::error(Key::CastFirewallFailed),
        // ffmpeg comes with the program: without it there is no encoder.
        Message::Failed(Failure::NoEncoder | Failure::NoFfmpeg) => Osd::error(Key::CastNoEncoder),
        Message::Failed(Failure::Other | Failure::NotStarted) => Osd::error(Key::CastFailed),
    }
}
