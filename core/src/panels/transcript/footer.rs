//! The footer of the panel: which buttons and which message exist in each state, and where they sit. A button
//! that cannot be used is absent; only Translate and the language, when they would do nothing now (a TV
//! playing, a file being opened), and Save, while the text is being made, stay and are off.
//!
//! The buttons are read in one order: the spoken language, what starts or stops the transcription, what
//! translates, showing the translations, then Copy and Save. They take one row when they fit, with the message
//! before them; else two, Copy and Save always on the second. A failure that does not fit before the buttons
//! of its row has a row of its own above them. The language gives way to a failure that would otherwise need
//! that row.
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

/// What a translation that failed for no known reason says: the words of the subtitles for it name
/// subtitles.
const TRANSLATION_FAILED: &str = "transcript_translation_failed";

/// The words of a Stop with nothing beside it to be told from.
const STOP: &str = "transcript_stop";

const BUTTON_H: f32 = AUDIO_BUTTON_SIZE;
/// Between buttons, between the rows of the footer and around them.
const GAP: f32 = BOTTOM_GAP;
/// Start and Stop.
const ACTION_W: f32 = 112.0;
/// The language, showing the translations, and the stop of the translation beside the other one.
const WIDE_W: f32 = 152.0;
/// Translate, and Copy and Save, where they share a row with the rest.
const SHORT_W: f32 = 96.0;
const SHORT_TOOL_W: f32 = 90.0;
/// What a failure needs to be read beside the buttons of its row.
const FAILURE_W: f32 = 240.0;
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
}

/// What Copy and Save came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    Copied,
    CopyFailed,
    Saved,
    SaveFailed,
}

impl Message {
    /// It is what Copy or Save came to, shown for a while in the place of the state.
    pub fn is_notice(self) -> bool {
        let notices = [
            Notice::Copied,
            Notice::CopyFailed,
            Notice::Saved,
            Notice::SaveFailed,
        ];
        notices.iter().any(|n| self == Message::Text(n.id()))
    }
}

impl Notice {
    /// The id of its words.
    pub fn id(self) -> &'static str {
        match self {
            Notice::Copied => "transcript_copied",
            Notice::CopyFailed => "transcript_copy_failed",
            Notice::Saved => "transcript_saved",
            Notice::SaveFailed => "transcript_save_failed",
        }
    }

    /// How it looks where an app says it itself, over the player.
    pub fn severity(self) -> Severity {
        match self {
            Notice::Copied | Notice::Saved => Severity::Info,
            Notice::CopyFailed | Notice::SaveFailed => Severity::Error,
        }
    }

    /// As long as the pills over the video stay: an error is read, a success glanced at.
    pub(super) fn hold(self) -> Duration {
        self.severity().hold()
    }

    fn failed(self) -> bool {
        self.severity() == Severity::Error
    }
}

fn is_failure(message: Option<Message>) -> bool {
    matches!(
        message,
        Some(
            Message::Failed(_) | Message::TranslationFailed(_) | Message::Text(TRANSLATION_FAILED)
        )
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
    /// In reading order; the first `first_row` are on the first row, as laid out.
    buttons: Vec<Button>,
    first_row: usize,
    /// The message has a row of its own above the buttons.
    above: bool,
    /// The Language button, while a failure has its place.
    gave_way: Option<Button>,
    message: Option<Message>,
    notice: Option<Notice>,
    has_lines: bool,
    message_rect: Option<Rect>,
}

fn button(part: Part, enabled: bool, id: &'static str) -> Button {
    Button {
        part,
        enabled,
        label: Label { id },
        rect: Rect::new(0.0, 0.0, 0.0, 0.0),
    }
}

fn message(status: Status, translation: Translation, has_lines: bool) -> Option<Message> {
    let translating = match translation {
        Translation::Working {
            phase: TPhase::Translating | TPhase::Waiting,
            percent: 0,
        } => Some(Message::Text("transcript_preparing")),
        Translation::Working { phase, percent } => Some(match phase {
            TPhase::Preparing | TPhase::Starting => Message::Text("transcript_preparing"),
            TPhase::Downloading => Message::Percent("transcript_downloading", percent),
            TPhase::Translating | TPhase::Waiting => {
                Message::Percent("transcript_translating", percent)
            }
        }),
        Translation::Failed(TFail::Unknown) => Some(Message::Text(TRANSLATION_FAILED)),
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
            Unavailable::NoAudio | Unavailable::UnknownLength => "transcript_unavailable",
            // Nothing is wrong with the file.
            Unavailable::NoEngine => "speech_error_unavailable",
        })),
        Status::Empty => Some(Message::Text("transcript_empty")),
        Status::Reading => Some(Message::Text("transcript_preparing")),
        // Until something is done there is no percent to say.
        Status::Working {
            phase: Phase::Generating | Phase::Waiting,
            percent: 0,
        } => Some(Message::Text("transcript_preparing")),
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

        // Another spoken language is another text: offered whenever no run is at work.
        let translating = matches!(view.translation, Translation::Working { .. });
        if !translating
            && matches!(
                view.status,
                Status::Empty
                    | Status::Ready
                    | Status::NoSpeech
                    | Status::Stopped { .. }
                    | Status::Failed(_)
            )
        {
            let can = view.can_recognise;
            buttons.push(button(Part::Language, can, "menu_speech_language"));
        }
        let start = |label| Some(button(Part::Start, true, label));
        buttons.extend(match view.status {
            Status::Empty => start("transcript_start"),
            Status::Working { .. } => Some(button(Part::Stop, true, STOP)),
            Status::Stopped { .. } => start("transcript_continue"),
            Status::Failed(_) => start("transcript_retry"),
            Status::Unavailable(_) | Status::Reading | Status::Ready | Status::NoSpeech => None,
        });
        match view.translation {
            Translation::Working { .. } => {
                let mut stop = button(Part::StopTranslation, true, STOP);
                // Beside the Stop of the transcription it has to say which one it is.
                if matches!(view.status, Status::Working { .. }) {
                    stop.label.id = "transcript_stop_translation";
                }
                buttons.push(stop);
            }
            _ if !has_lines => {}
            // Also over a complete translation: another language can be chosen.
            _ => buttons.push(button(
                Part::Translate,
                view.can_translate,
                "transcript_translate",
            )),
        }
        if translated {
            buttons.push(button(
                Part::ShowTranslations,
                true,
                "transcript_translation_show",
            ));
        }
        if has_lines {
            buttons.push(button(Part::Copy, true, "statistics_copy"));
            buttons.push(button(Part::Save, view.can_save, "transcript_save"));
        }
        Footer {
            buttons,
            first_row: 0,
            above: false,
            gave_way: None,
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

    fn failure(&self) -> bool {
        match self.notice {
            Some(notice) => notice.failed(),
            None => is_failure(self.message),
        }
    }

    /// True when the first row is there: for its buttons, or for a message beside the lines.
    fn has_first_row(&self) -> bool {
        self.first_row > 0 || (self.has_lines && self.message().is_some())
    }

    fn rows(&self) -> u8 {
        u8::from(self.above)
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

    /// What a button asks for in a row it shares.
    fn wanted(button: &Button) -> f32 {
        match button.part {
            Part::Start | Part::Stop => ACTION_W,
            Part::Translate => SHORT_W,
            // Beside the Stop of the transcription its words are longer.
            Part::StopTranslation if button.label.id == STOP => ACTION_W,
            Part::Copy | Part::Save => SHORT_TOOL_W,
            _ => WIDE_W,
        }
    }

    fn width_of(buttons: &[Button]) -> f32 {
        let gaps = GAP * buttons.len().saturating_sub(1) as f32;
        buttons.iter().map(Self::wanted).sum::<f32>() + gaps
    }

    /// How many buttons go on the first row when `kept` of its width is taken: all when they fit,
    /// else as many as fit, at least those of the transcription and never Copy or Save.
    fn split(&self, inner: f32, kept: f32) -> usize {
        let all = &self.buttons;
        if Self::width_of(all) + kept <= inner {
            return all.len();
        }
        let transcription =
            |b: &&Button| matches!(b.part, Part::Language | Part::Start | Part::Stop);
        let least = all.iter().take_while(transcription).count();
        let work = |b: &&Button| !matches!(b.part, Part::Copy | Part::Save);
        let most = all.iter().take_while(work).count();
        (least..=most)
            .rev()
            .find(|n| Self::width_of(&all[..*n]) + kept <= inner)
            .unwrap_or(least)
    }

    /// Whether the failure needs a row of its own, and how many buttons go on the first row.
    fn failure_split(&self, inner: f32) -> (bool, usize) {
        let kept = FAILURE_W + GAP;
        let first = self.split(inner, kept);
        let fits = Self::width_of(&self.buttons[..first]) + kept <= inner;
        let without = self.split(inner, 0.0);
        match fits || without == 0 {
            true => (false, first),
            false => (true, without),
        }
    }

    pub(super) fn lay_out(&mut self, width: f32, height: f32) {
        if let Some(language) = self.gave_way.take() {
            self.buttons.insert(0, language);
        }
        let inner = (width - 2.0 * AUDIO_PAD).max(0.0);
        let has_message = self.message().is_some();
        let beside = has_message && self.has_lines;
        let kept = |w: f32| if beside { w + GAP } else { 0.0 };
        (self.above, self.first_row) = if beside && self.failure() {
            self.failure_split(inner)
        } else {
            (false, self.split(inner, kept(MESSAGE_MIN_W)))
        };
        // The language gives way when that spares the failure a row.
        let language = self.buttons.first().map(|b| b.part) == Some(Part::Language);
        if self.above && language {
            let language = self.buttons.remove(0);
            match self.failure_split(inner) {
                (false, first) => {
                    (self.above, self.first_row) = (false, first);
                    self.gave_way = Some(language);
                }
                (true, _) => self.buttons.insert(0, language),
            }
        }
        let message_y = self.top(height) + GAP;
        let above = self.above;
        let first_y = message_y + if above { BUTTON_H + GAP } else { 0.0 };
        let has_first_row = self.has_first_row();
        let (first, second) = self.buttons.split_at_mut(self.first_row);

        // From the right. They give up width together when the message would have too little.
        let sum: f32 = first.iter().map(Self::wanted).sum();
        let message_w = if above { 0.0 } else { kept(MESSAGE_MIN_W) };
        let room = inner - message_w - GAP * first.len().saturating_sub(1) as f32;
        let scale = (room.max(0.0) / sum.max(1.0)).min(1.0);
        // What the row has left over goes to the language, which has the most to say.
        let spare = (room - sum).clamp(0.0, LANGUAGE_W - WIDE_W);
        let mut right = AUDIO_PAD + inner;
        for b in first.iter_mut().rev() {
            let extra = if b.part == Part::Language { spare } else { 0.0 };
            let w = Self::wanted(b) * scale + extra;
            b.rect = Rect::new(right - w, first_y, w, BUTTON_H);
            right -= w + GAP;
        }
        self.message_rect = (has_first_row && has_message).then(|| {
            let end = if above { AUDIO_PAD + inner } else { right };
            Rect::new(AUDIO_PAD, message_y, (end - AUDIO_PAD).max(0.0), BUTTON_H)
        });

        // Shares of the second row: the others twice that of Copy and Save.
        let share = |part| match part {
            Part::Copy | Part::Save => (1.0, TOOL_W),
            _ => (2.0, TRANSLATE_W),
        };
        let shares: f32 = second.iter().map(|b| share(b.part).0).sum();
        let gaps = GAP * second.len().saturating_sub(1) as f32;
        // Copy and Save alone keep the width they have beside the translation.
        let unit = (inner - gaps).max(0.0) / shares.max(4.0);
        // With too many for Copy and Save to keep a width that can be hit, all are as wide.
        let even = (unit < SHORT_TOOL_W && second.len() > 1)
            .then(|| (inner - gaps).max(0.0) / second.len() as f32);
        let second_y = first_y + if has_first_row { BUTTON_H + GAP } else { 0.0 };
        let mut x = AUDIO_PAD;
        for b in second {
            let (shares, most) = share(b.part);
            let w = even.unwrap_or(shares * unit).min(most);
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
