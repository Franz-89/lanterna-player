//! What Swift sees: the records, enums, the host trait and the menu state.

use super::*;

/// The loaded file, as the speech features need it.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SpeechMedia {
    pub path: String,
    pub duration: f64,
    /// Whether subtitles can be generated from the speech of this file.
    pub speech: bool,
    /// Whether this file is offered a transcript (an audio file).
    pub transcript: bool,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpeechFail {
    Network,
    Corrupt,
    Disk,
    Extract,
    Unavailable,
    Engine,
    MissingFfmpeg,
    Unknown,
}

impl From<Fail> for SpeechFail {
    fn from(f: Fail) -> Self {
        match f {
            Fail::Network => SpeechFail::Network,
            Fail::Corrupt => SpeechFail::Corrupt,
            Fail::Disk => SpeechFail::Disk,
            Fail::Extract => SpeechFail::Extract,
            Fail::Unavailable => SpeechFail::Unavailable,
            Fail::Engine => SpeechFail::Engine,
            Fail::MissingFfmpeg => SpeechFail::MissingFfmpeg,
            Fail::Unknown => SpeechFail::Unknown,
        }
    }
}

/// A message for the on-screen display. Swift owns the words (the shared translation files).
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SpeechMessage {
    Starting,
    Done,
    Stopped,
    DownloadCancelled,
    DownloadingEngine {
        percent: u32,
    },
    DownloadingModel {
        percent: u32,
    },
    Failed {
        fail: SpeechFail,
    },
    Deleted,
    DeleteFailed,
    DeleteBusy,
    TranslateStarting,
    TranslateStopped,
    TranslateDone,
    TranslateDownloading {
        percent: u32,
    },
    /// A failed translation; `reason` is already in words.
    TranslateFailed {
        reason: String,
    },
    TranslateDownloadFailed {
        fail: SpeechFail,
    },
    TranslateEngineFailed,
    TranslateSourceFailed,
    TranslateUnknown,
    MissingFfmpeg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpeechSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpeechAnswers {
    /// "Download" and "Cancel".
    Download,
    /// "OK" and "Cancel".
    Ok,
}

impl From<AskKind> for SpeechAnswers {
    fn from(k: AskKind) -> Self {
        match k {
            AskKind::Download => SpeechAnswers::Download,
            // The Mac never asks to delete a slow model: it has no processor check.
            AskKind::Ok | AskKind::DeleteKeep => SpeechAnswers::Ok,
        }
    }
}

/// What the app provides to the speech features. Implemented in Swift.
#[uniffi::export(with_foreign)]
pub trait SpeechHost: Send + Sync {
    /// The settings as they are now.
    fn settings(&self) -> Settings;
    fn update_settings(&self, settings: Settings);
    /// The language code of the interface (for the language subtitles are translated into).
    fn interface_language(&self) -> String;
    /// A TV is playing the file: nothing is generated or translated meanwhile.
    fn cast_active(&self) -> bool;
    fn message(&self, message: SpeechMessage, severity: SpeechSeverity);
    /// A question of a run: show it and call `SpeechController::answer(id, yes)`.
    fn ask(&self, id: u64, answers: SpeechAnswers, text: String, link: Option<String>);
    /// The run that asked the question `id` was stopped: close it. An answer counts for nothing.
    fn ask_withdraw(&self, id: u64);
    /// The user asked to delete the models (`megabytes` of them): ask, then call `answer_delete`.
    fn confirm_delete(&self, megabytes: u64);
    /// The rows of the settings (space used) changed.
    fn settings_changed(&self);
    /// The title of the subtitle track this controller adds: `Generated (Italian)` when `translated`
    /// is false (the language of the speech, if known), `Italian (translated)` when it is true.
    fn track_title(&self, translated: bool, language: Option<String>) -> String;
    /// The subtitles shown are in another language than the one wanted: ask whether to translate them
    /// (`source` and `target` are language codes) and call `SpeechController::answer_auto(id, ...)`.
    fn auto_ask(&self, id: u64, source: String, target: String);
    /// The question `id` no longer applies: close it. It is still answered, with "no".
    fn auto_withdraw(&self, id: u64);
    /// Whether the position being watched has no translation yet while an automatic translation runs:
    /// the indicator "Translating subtitles..." shows exactly then.
    fn working_changed(&self, visible: bool);
    /// The transcript has something new (`transcript_refresh`). `another_file`: it is about to show another
    /// file, and what is open to choose something for the one before must close.
    fn transcript_changed(&self, another_file: bool);
    /// A run of the transcript is done: say it to a screen reader.
    fn transcript_announce(&self, text: String);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SpeechRunMenu {
    Idle,
    Downloading { percent: u32 },
    Generating { percent: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TranslateRunMenu {
    Idle,
    Downloading { percent: u32 },
    Translating { percent: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TranslateAvailability {
    Ready,
    SameLanguage,
    Pictures,
    NoSubtitle,
}

impl From<TranslateAvail> for TranslateAvailability {
    fn from(a: TranslateAvail) -> Self {
        match a {
            TranslateAvail::Ready => TranslateAvailability::Ready,
            TranslateAvail::SameLanguage => TranslateAvailability::SameLanguage,
            TranslateAvail::Pictures => TranslateAvailability::Pictures,
            TranslateAvail::NoSubtitle => TranslateAvailability::NoSubtitle,
        }
    }
}

/// What the Subtitles menu needs.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SpeechMenuState {
    pub run: SpeechRunMenu,
    /// The spoken language fixed by the user (`None`: detect).
    pub language: Option<String>,
    /// "Generate subtitles…" can be chosen (or "Stop" while a run goes).
    pub can_generate: bool,
    pub translate_run: TranslateRunMenu,
    /// The code of the language subtitles are translated into.
    pub translate_target: String,
    pub translate: TranslateAvailability,
}
