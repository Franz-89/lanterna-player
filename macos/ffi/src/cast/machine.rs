//! The cast mode as a state machine lives in the core (`lanterna_core::cast::machine`); here its
//! phases and notices become the types Swift sees.

use super::*;

pub use lc::cast::machine::{Effect, Leave, Machine, Notice, Phase, Tv, plan_notice};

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

impl From<Notice> for CastNotice {
    fn from(notice: Notice) -> Self {
        match notice {
            Notice::AcceptHint => CastNotice::AcceptHint,
            Notice::NoConnection => CastNotice::NoConnection,
            Notice::SubtitleUnavailable => CastNotice::SubtitleUnavailable,
            Notice::ColorsDiffer => CastNotice::ColorsDiffer,
        }
    }
}
