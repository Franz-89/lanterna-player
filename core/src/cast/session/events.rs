//! What the worker threads of a cast tell the app.

use crate::cast::CastError;
use crate::cast::discovery::CastDevice;
use crate::cast::machine::Tv;
use crate::cast::plan::Reason;
use crate::settings::KnownTv;
use std::sync::Arc;

/// Why a start (or a re-cast) did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The step before the start ended it and the user knows why (a dialog said so, or they closed it).
    NotStarted,
    /// The user declined the system's prompt for the firewall rule (Windows).
    FirewallDeclined,
    /// The firewall rule could not be added, or does not let the TV in (Windows).
    FirewallError,
    /// The file needs a conversion and there is no encoder for it.
    NoEncoder,
    /// The file needs a conversion and there is no ffmpeg.
    NoFfmpeg,
    Other,
}

impl Failure {
    /// Without ffmpeg a missing encoder is only the consequence.
    pub fn of(error: &CastError, ffmpeg_missing: bool) -> Failure {
        match error {
            CastError::NoEncoder if ffmpeg_missing => Failure::NoFfmpeg,
            CastError::NoEncoder => Failure::NoEncoder,
            _ => Failure::Other,
        }
    }
}

/// What the workers of one session report.
#[derive(Debug, Clone, PartialEq)]
pub enum Report {
    /// The TV was told to load the file (also after a re-cast).
    Started {
        reasons: Vec<Reason>,
    },
    /// The TV's volume, read after the load went out.
    Volume(u8),
    Failed(Failure),
    Tv(Tv),
    /// The TV has answered the stop that ended the session; `position` is where it was.
    Stopped {
        position: Option<f64>,
    },
    /// The stop could not be sent (no thread for it): the TV may still play.
    NotStopped,
}

#[derive(Debug, Clone)]
pub enum CastEvent {
    /// A search finished: the TVs found and the updated list of remembered ones, to store in the settings.
    Devices(Vec<CastDevice>, Vec<KnownTv>),
    Session {
        id: u64,
        report: Report,
    },
}

impl CastEvent {
    /// True when this is a TV position that makes the queued position `last` of the same session out of date.
    pub fn replaces(&self, last: &CastEvent) -> bool {
        let position_of = |event: &CastEvent| match event {
            CastEvent::Session {
                id,
                report: Report::Tv(Tv::Position(..)),
            } => Some(*id),
            _ => None,
        };
        position_of(self).is_some_and(|id| position_of(last) == Some(id))
    }
}

/// Takes the events to the thread that owns the [`Cast`](super::Cast). Called from worker threads, never from
/// inside a call to `Cast`.
pub type Sink = Arc<dyn Fn(CastEvent) + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_position_of_the_same_session_is_replaced() {
        let of = |id, event| CastEvent::Session {
            id,
            report: Report::Tv(event),
        };
        let position = |id, at| of(id, Tv::Position(Some(at), None));
        assert!(position(1, 2.0).replaces(&position(1, 1.0)));
        assert!(!position(2, 2.0).replaces(&position(1, 1.0)));
        assert!(!position(1, 2.0).replaces(&of(1, Tv::Loaded)));
        assert!(!of(1, Tv::Loaded).replaces(&position(1, 1.0)));
    }

    #[test]
    fn without_ffmpeg_that_is_the_reason() {
        let of = Failure::of;
        assert_eq!(of(&CastError::NoEncoder, true), Failure::NoFfmpeg);
        assert_eq!(of(&CastError::NoEncoder, false), Failure::NoEncoder);
        assert_eq!(of(&CastError::Disconnected, true), Failure::Other);
    }
}
