//! The footer of the panel: which buttons and which message exist in each state, and where they sit. A button
//! that cannot be used is absent; only Translate, when it would do nothing now (audio already in the language,
//! a TV playing, a file being opened), and Save, while the text is being made, stay and are off.
//!
//! The first row has the message, then the second button of the translation when there are two, then what starts
//! or stops the transcription. The second row has the button of the translation, Copy and Save. A failure that
//! would share the first row with two buttons has a row of its own above them.
//!
//! A [`Notice`] takes the place of the message of the state for a while.

use std::time::Duration;

use super::{Part, View};
use crate::controls::Rect;
use crate::controls::notice::Severity;
use crate::panels::BOTTOM_GAP;
use crate::speech::run::{Fail, Phase, TFail, TPhase};
use crate::theme::{AUDIO_BUTTON_SIZE, AUDIO_PAD};
use crate::transcript::controller::{Status, Translation, Unavailable};

const BUTTON_H: f32 = AUDIO_BUTTON_SIZE;
/// Between buttons, between the rows of the footer and around them.
const GAP: f32 = BOTTOM_GAP;
/// Start and Stop.
const ACTION_W: f32 = 112.0;
/// The language and the second button of the translation.
const WIDE_W: f32 = 152.0;
/// The narrowest the message gets beside the lines.
const MESSAGE_MIN_W: f32 = 112.0;
/// The widest the language button gets: its name and its value, "Spoken language: Automatic", in the longer
/// languages of the interface.
const LANGUAGE_W: f32 = 225.0;
/// The widest the button of the translation, and Copy and Save, get.
const TRANSLATE_W: f32 = 240.0;
const TOOL_W: f32 = 120.0;

/// What the panel says about its state. `Text` and `Percent` carry the id of the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    Text(&'static str),
    /// The words have a `{percent}`.
    Percent(&'static str, u8),
    /// "transcript_failed", with the reason the app words as for film subtitles.
    Failed(Fail),
    TranslationFailed(TFail),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Label {
    pub id: &'static str,
    /// What goes in the `{percent}` of the words, for the ids that have one.
    pub percent: Option<u8>,
}

/// What Copy and Save came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    Copied,
    CopyFailed,
    Saved,
    SaveFailed,
}

impl Notice {
    fn id(self) -> &'static str {
        match self {
            Notice::Copied => "transcript_copied",
            Notice::CopyFailed => "transcript_copy_failed",
            Notice::Saved => "transcript_saved",
            Notice::SaveFailed => "transcript_save_failed",
        }
    }

    /// As long as the pills over the video stay: an error is read, a success glanced at.
    pub(super) fn hold(self) -> Duration {
        match self {
            Notice::Copied | Notice::Saved => Severity::Info.hold(),
            Notice::CopyFailed | Notice::SaveFailed => Severity::Error.hold(),
        }
    }

    fn failed(self) -> bool {
        matches!(self, Notice::CopyFailed | Notice::SaveFailed)
    }
}

fn is_failure(message: Option<Message>) -> bool {
    matches!(
        message,
        Some(Message::Failed(_) | Message::TranslationFailed(_))
    )
}

#[derive(Clone, Copy)]
struct Button {
    part: Part,
    enabled: bool,
    label: Label,
    rect: Rect,
}

#[derive(Default)]
pub(super) struct Footer {
    /// In reading order; the first `first_row` are on the first row.
    buttons: Vec<Button>,
    first_row: usize,
    message: Option<Message>,
    notice: Option<Notice>,
    has_lines: bool,
    message_rect: Option<Rect>,
}

fn button(part: Part, enabled: bool, id: &'static str) -> Button {
    Button {
        part,
        enabled,
        label: Label { id, percent: None },
        rect: Rect::new(0.0, 0.0, 0.0, 0.0),
    }
}

fn message(status: Status, translation: Translation, has_lines: bool) -> Option<Message> {
    let translating = match translation {
        Translation::Working { phase, percent } => Some(match phase {
            TPhase::Preparing | TPhase::Starting => Message::Text("transcript_preparing"),
            TPhase::Downloading => Message::Percent("transcript_downloading", percent),
            TPhase::Translating | TPhase::Waiting => {
                Message::Percent("transcript_translating", percent)
            }
        }),
        Translation::Failed(fail) => Some(Message::TranslationFailed(fail)),
        _ => None,
    };
    // A download the user has just agreed to, and a translation that failed, show also while the
    // transcription runs.
    let urgent = matches!(
        translation,
        Translation::Working {
            phase: TPhase::Downloading,
            ..
        } | Translation::Failed(_)
    );
    if urgent && matches!(status, Status::Working { .. }) {
        return translating;
    }
    match status {
        // Translation needs no recognition engine: what it does is said over the lack of one.
        Status::Unavailable(Unavailable::NoEngine) if translating.is_some() => translating,
        Status::Unavailable(why) => Some(Message::Text(match why {
            Unavailable::NotLocal => "transcript_not_local",
            Unavailable::Casting => "transcript_casting",
            Unavailable::NoAudio | Unavailable::UnknownLength | Unavailable::NoEngine => {
                "transcript_unavailable"
            }
        })),
        Status::Empty => Some(Message::Text("transcript_empty")),
        Status::Reading => Some(Message::Text("transcript_preparing")),
        Status::Working { phase, percent } => Some(match phase {
            Phase::Preparing => Message::Text("transcript_preparing"),
            Phase::Downloading(_) => Message::Percent("transcript_downloading", percent),
            Phase::Generating | Phase::Waiting => Message::Percent("transcript_working", percent),
        }),
        Status::Stopped { percent } => {
            translating.or(Some(Message::Percent("transcript_stopped", percent)))
        }
        // The controller gives lines with it; without them the panel must not be blank.
        Status::Ready => {
            translating.or((!has_lines).then_some(Message::Text("transcript_preparing")))
        }
        Status::NoSpeech => Some(Message::Text("transcript_no_speech")),
        Status::Failed(fail) => Some(Message::Failed(fail)),
    }
}

impl Footer {
    pub(super) fn new(view: &View<'_>) -> Footer {
        let has_lines = !view.lines.is_empty();
        let translated = view.lines.iter().any(|line| line.translation.is_some());
        let mut buttons = Vec::new();

        let translate = match view.translation {
            Translation::Working { percent, .. } => {
                let mut stop = button(Part::StopTranslation, true, "transcript_stop");
                // Beside the Stop of the transcription it has to say which one it is.
                if matches!(view.status, Status::Working { .. }) {
                    stop.label = Label {
                        id: "menu_translate_stop",
                        percent: Some(percent),
                    };
                }
                Some(stop)
            }
            Translation::Ready => None,
            _ if !has_lines => None,
            Translation::SameLanguage => {
                Some(button(Part::Translate, false, "transcript_same_language"))
            }
            Translation::None | Translation::Partial | Translation::Failed(_) => Some(button(
                Part::Translate,
                view.can_translate,
                "transcript_translate",
            )),
        };
        let show =
            translated.then(|| button(Part::ShowTranslations, true, "transcript_translation_show"));
        let (show_first, translate) = match translate {
            Some(translate) => (show, Some(translate)),
            None => (None, show),
        };
        buttons.extend(show_first);

        let start = |label| Some(button(Part::Start, true, label));
        let action = match view.status {
            Status::Empty => {
                buttons.push(button(Part::Language, true, "menu_speech_language"));
                start("transcript_start")
            }
            Status::Working { .. } => Some(button(Part::Stop, true, "transcript_stop")),
            Status::Stopped { .. } => start("transcript_continue"),
            Status::Failed(_) => start("transcript_retry"),
            Status::Unavailable(_) | Status::Reading | Status::Ready | Status::NoSpeech => None,
        };
        buttons.extend(action);
        let first_row = buttons.len();

        buttons.extend(translate);
        if has_lines {
            buttons.push(button(Part::Copy, true, "statistics_copy"));
            buttons.push(button(Part::Save, view.can_save, "transcript_save"));
        }
        Footer {
            buttons,
            first_row,
            message: message(view.status, view.translation, has_lines),
            notice: None,
            has_lines,
            message_rect: None,
        }
    }

    /// True when the state says a failure that `before` did not.
    pub(super) fn new_failure_since(&self, before: &Footer) -> bool {
        is_failure(self.message) && self.message != before.message
    }

    /// Takes effect at the next [`Self::lay_out`].
    pub(super) fn set_notice(&mut self, notice: Option<Notice>) {
        self.notice = notice;
    }

    /// True when the message has a row above the buttons: a failure beside two of them would be cut.
    fn message_above(&self) -> bool {
        let failed = match self.notice {
            Some(notice) => notice.failed(),
            None => is_failure(self.message),
        };
        failed && self.has_lines && self.first_row >= 2
    }

    /// True when the first row is there: for its buttons, or for a message beside the lines.
    fn has_first_row(&self) -> bool {
        self.first_row > 0 || (self.has_lines && self.message().is_some())
    }

    fn rows(&self) -> u8 {
        u8::from(self.message_above())
            + u8::from(self.has_first_row())
            + u8::from(self.buttons.len() > self.first_row)
    }

    /// Where the footer of a panel `height` tall starts: its bottom when there is none.
    pub(super) fn top(&self, height: f32) -> f32 {
        match self.rows() {
            0 => height,
            rows => (height - f32::from(rows) * (BUTTON_H + GAP) - GAP).max(0.0),
        }
    }

    pub(super) fn lay_out(&mut self, width: f32, height: f32) {
        let inner = (width - 2.0 * AUDIO_PAD).max(0.0);
        let message_y = self.top(height) + GAP;
        let above = self.message_above();
        let first_y = message_y + if above { BUTTON_H + GAP } else { 0.0 };
        let has_first_row = self.has_first_row();
        let has_message = self.message().is_some();
        let (first, second) = self.buttons.split_at_mut(self.first_row);

        // From the right: the action, then what comes before it.
        let wanted = |part| match part {
            Part::Start | Part::Stop => ACTION_W,
            _ => WIDE_W,
        };
        // They give up width together when the message would have too little.
        let sum: f32 = first.iter().map(|b| wanted(b.part)).sum();
        let kept = if has_message && self.has_lines && !above {
            MESSAGE_MIN_W + GAP
        } else {
            0.0
        };
        let room = inner - kept - GAP * first.len().saturating_sub(1) as f32;
        let scale = (room.max(0.0) / sum.max(1.0)).min(1.0);
        // What the row has left over goes to the language, which has the most to say.
        let spare = (room - sum).clamp(0.0, LANGUAGE_W - WIDE_W);
        let mut right = AUDIO_PAD + inner;
        for b in first.iter_mut().rev() {
            let extra = if b.part == Part::Language { spare } else { 0.0 };
            let w = wanted(b.part) * scale + extra;
            b.rect = Rect::new(right - w, first_y, w, BUTTON_H);
            right -= w + GAP;
        }
        self.message_rect = (has_first_row && has_message).then(|| {
            let end = if above { AUDIO_PAD + inner } else { right };
            Rect::new(AUDIO_PAD, message_y, (end - AUDIO_PAD).max(0.0), BUTTON_H)
        });

        // Shares of the second row: the translation twice that of Copy and Save.
        let share = |part| match part {
            Part::Copy | Part::Save => (1.0, TOOL_W),
            _ => (2.0, TRANSLATE_W),
        };
        let shares: f32 = second.iter().map(|b| share(b.part).0).sum();
        let gaps = GAP * second.len().saturating_sub(1) as f32;
        // Copy and Save alone keep the width they have beside the translation.
        let unit = (inner - gaps).max(0.0) / shares.max(4.0);
        let second_y = first_y + if has_first_row { BUTTON_H + GAP } else { 0.0 };
        let mut x = AUDIO_PAD;
        for b in second {
            let (shares, most) = share(b.part);
            let w = (shares * unit).min(most);
            b.rect = Rect::new(x, second_y, w, BUTTON_H);
            x += w + GAP;
        }
    }

    fn find(&self, part: Part) -> Option<&Button> {
        self.buttons.iter().find(|b| b.part == part)
    }

    pub(super) fn parts(&self) -> impl Iterator<Item = Part> + '_ {
        self.buttons.iter().map(|b| b.part)
    }

    pub(super) fn rect(&self, part: Part) -> Option<Rect> {
        self.find(part).map(|b| b.rect)
    }

    pub(super) fn enabled(&self, part: Part) -> bool {
        self.find(part).is_some_and(|b| b.enabled)
    }

    pub(super) fn label(&self, part: Part) -> Option<Label> {
        self.find(part).map(|b| b.label)
    }

    pub(super) fn message(&self) -> Option<Message> {
        self.notice
            .map(|notice| Message::Text(notice.id()))
            .or(self.message)
    }

    pub(super) fn message_rect(&self) -> Option<Rect> {
        self.message_rect
    }

    pub(super) fn hit(&self, x: f32, y: f32) -> Option<Part> {
        self.buttons
            .iter()
            .find(|b| b.rect.contains(x, y))
            .map(|b| b.part)
    }
}
