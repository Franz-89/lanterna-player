//! What the core decides about a cast, as the types Swift sees.

use super::*;
use lc::cast::machine::{Notice, Phase};
use lc::cast::session::{Failure, Left, Message, Resume};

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
        let (resume, position, paused) = match left.resume {
            Resume::Play(position) => (CastResume::Play, position, false),
            Resume::Pause(position) => (CastResume::Pause, position, true),
            Resume::AsBefore { paused } => (CastResume::Restore, 0.0, paused),
            Resume::NewFile { paused } => (CastResume::NewFile, 0.0, paused),
        };
        CastLeft {
            resume,
            position,
            paused,
            notice: left.message.map(CastNotice::from),
            seq,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_a_cast_keeps_its_meaning_for_swift() {
        let of = |resume, message| {
            let left = CastLeft::new(Left { resume, message }, 7);
            assert_eq!(left.seq, 7);
            (left.resume, left.position, left.paused, left.notice)
        };
        assert_eq!(
            of(Resume::Play(12.0), None),
            (CastResume::Play, 12.0, false, None)
        );
        assert_eq!(
            of(Resume::Pause(12.0), Some(Message::Lost)),
            (CastResume::Pause, 12.0, true, Some(CastNotice::Lost))
        );
        assert_eq!(
            of(
                Resume::AsBefore { paused: true },
                Some(Message::Failed(Failure::NoFfmpeg))
            ),
            (CastResume::Restore, 0.0, true, Some(CastNotice::NoEncoder))
        );
        assert_eq!(
            of(Resume::NewFile { paused: false }, None),
            (CastResume::NewFile, 0.0, false, None)
        );
    }
}
