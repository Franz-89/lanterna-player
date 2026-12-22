//! What the core decides about a cast, as the types Swift sees.

use super::*;
use lc::cast::machine::{Notice, Phase};
use lc::cast::session::{Failure, Left, Message};

impl From<Phase> for CastPhase {
    fn from(phase: Phase) -> Self {
        match phase {
            Phase::Connecting => CastPhase::Connecting,
            Phase::Waiting => CastPhase::Waiting,
            Phase::Playing => CastPhase::Playing,
            Phase::Paused => CastPhase::Paused,
            Phase::Error => CastPhase::Error,
        }
    }
}

impl From<Message> for CastNotice {
    fn from(message: Message) -> Self {
        match message {
            Message::Notice(Notice::AcceptHint) => CastNotice::AcceptHint,
            Message::Notice(Notice::NoConnection) => CastNotice::NoConnection,
            Message::Notice(Notice::SubtitleUnavailable) => CastNotice::SubtitleUnavailable,
            Message::Notice(Notice::ColorsDiffer) => CastNotice::ColorsDiffer,
            Message::CommandFailed => CastNotice::CommandFailed,
            Message::Ended => CastNotice::Ended,
            Message::StoppedOnTv => CastNotice::StoppedOnTv,
            Message::Lost => CastNotice::Lost,
            Message::MayStillPlay => CastNotice::MayStillPlay,
            // The app ships its own ffmpeg: without one there is no encoder.
            Message::Failed(Failure::NoEncoder | Failure::NoFfmpeg) => CastNotice::NoEncoder,
            // There is no firewall step on a Mac.
            Message::Failed(
                Failure::Other
                | Failure::NotStarted
                | Failure::FirewallDeclined
                | Failure::FirewallError,
            ) => CastNotice::Failed,
        }
    }
}

impl CastLeft {
    pub(super) fn new(left: Left, seq: u64) -> CastLeft {
        CastLeft {
            paused: left.resume.paused(),
            notice: left.message.map(CastNotice::from),
            seq,
        }
    }
}
