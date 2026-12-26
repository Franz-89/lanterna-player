//! The messages of the series features, in words.

use crate::common::text::{TemplateMode, format_template};
use crate::common::time_format::format_clock;
use crate::controls::notice::Severity;
use crate::input::Texts;
use crate::media::intro::IntroError;
use crate::media::intro::session::MarkRefusal;
use crate::media::sleep::{SleepAction, SleepSetting};
use crate::menu::sleep_state;
use crate::theme::OSD_HOLD_NOTICE;

/// Something the user is told, as a notice over the video.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Notice {
    NothingToSkip,
    NextCancelled,
    SleepSet(SleepSetting),
    SleepPaused,
    SleepCancelled,
    /// The sleep timer ended and the shutdown waits for the batch of conversions.
    SleepWaitsForConversion,
    /// The seconds left before the computer goes down.
    SleepIn {
        action: SleepAction,
        seconds: u32,
    },
    /// The system cannot suspend or shut down.
    PowerFailed,
    IntroUnavailable,
    /// The start was marked at this position, in seconds.
    IntroStartSet(f64),
    IntroNoStart,
    IntroBadRange,
    IntroNoFfmpeg,
    /// Marking could not start.
    IntroFailed,
    /// The audio could not be read or the mark could not be kept.
    IntroUnreadable,
    IntroTooQuiet,
    IntroLearning,
    IntroSearching,
    IntroMarked,
    IntroFoundIn {
        found: usize,
        total: usize,
    },
    IntroCleared,
}

impl Notice {
    pub fn severity(self) -> Severity {
        match self {
            Self::IntroUnavailable
            | Self::IntroBadRange
            | Self::IntroUnreadable
            | Self::IntroTooQuiet => Severity::Warning,
            Self::PowerFailed | Self::IntroNoFfmpeg | Self::IntroFailed => Severity::Error,
            _ => Severity::Info,
        }
    }

    /// How long the notice stays, when not as long as others of its severity.
    pub fn hold_ms(self) -> Option<u64> {
        match self {
            Self::SleepIn { .. } => Some(1_500),
            // Said once, with nobody necessarily looking: as long as a problem.
            Self::SleepWaitsForConversion => Some(OSD_HOLD_NOTICE.as_millis() as u64),
            _ => None,
        }
    }

    pub fn text(self, text: Texts) -> String {
        let id = match self {
            Self::SleepSet(setting) => return sleep_state(text, setting, None),
            Self::SleepIn { action, seconds } => {
                let id = if action == SleepAction::Shutdown {
                    "sleep_countdown_osd_shutdown"
                } else {
                    "sleep_countdown_osd_suspend"
                };
                return fill(text, id, &[("seconds", &seconds.to_string())]);
            }
            Self::IntroStartSet(start) => {
                return fill(text, "intro_start_set", &[("time", &format_clock(start))]);
            }
            Self::IntroFoundIn { found, total } => {
                let (found, total) = (found.to_string(), total.to_string());
                let values = [("found", found.as_str()), ("total", total.as_str())];
                return fill(text, "intro_found_in", &values);
            }
            Self::NothingToSkip => "skip_nothing",
            Self::NextCancelled => "next_episode_cancelled",
            Self::SleepPaused => "osd_sleep_paused",
            Self::SleepCancelled => "osd_sleep_cancelled",
            Self::SleepWaitsForConversion => "osd_sleep_waits_conversion",
            Self::PowerFailed => "error_power",
            Self::IntroUnavailable => "intro_unavailable",
            Self::IntroNoStart => "intro_no_start",
            Self::IntroBadRange => "intro_bad_range",
            Self::IntroNoFfmpeg => "speech_error_ffmpeg",
            Self::IntroFailed | Self::IntroUnreadable => "intro_failed",
            Self::IntroTooQuiet => "intro_too_quiet",
            Self::IntroLearning => "intro_learning",
            Self::IntroSearching => "intro_searching",
            Self::IntroMarked => "intro_marked",
            Self::IntroCleared => "intro_cleared",
        };
        text(id).to_string()
    }
}

impl From<MarkRefusal> for Notice {
    fn from(refusal: MarkRefusal) -> Self {
        match refusal {
            MarkRefusal::NoStart => Self::IntroNoStart,
            MarkRefusal::BadRange => Self::IntroBadRange,
            MarkRefusal::Unavailable => Self::IntroNoFfmpeg,
            MarkRefusal::CannotStart => Self::IntroFailed,
        }
    }
}

/// The question before the computer goes down.
pub fn power_question(text: Texts, action: SleepAction, seconds: u32) -> String {
    let id = if action == SleepAction::Shutdown {
        "sleep_countdown_shutdown"
    } else {
        "sleep_countdown_suspend"
    };
    fill(text, id, &[("seconds", &seconds.to_string())])
}

/// What a failed mark says.
pub(super) fn mark_failed(error: &IntroError) -> Notice {
    match error {
        IntroError::BadRange => Notice::IntroBadRange,
        IntroError::TooQuiet => Notice::IntroTooQuiet,
        _ => Notice::IntroUnreadable,
    }
}

fn fill(text: Texts, id: &'static str, values: &[(&str, &str)]) -> String {
    format_template(text(id), values, TemplateMode::SinglePass)
}
