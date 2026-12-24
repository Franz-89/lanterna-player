//! The notices of the controller as the messages Swift words.

use lanterna_core::subtitles::controller::{Notice, Severity};

use super::{SpeechMessage, SpeechSeverity};
use crate::speech::translate::failure_text;
use crate::speech::{Part, TFail};

impl From<Severity> for SpeechSeverity {
    fn from(severity: Severity) -> Self {
        match severity {
            Severity::Info => SpeechSeverity::Info,
            Severity::Warning => SpeechSeverity::Warning,
            Severity::Error => SpeechSeverity::Error,
        }
    }
}

pub(super) fn message(notice: Notice) -> SpeechMessage {
    match notice {
        Notice::GenerationStarting => SpeechMessage::Starting,
        Notice::GenerationDone => SpeechMessage::Done,
        Notice::GenerationStopped => SpeechMessage::Stopped,
        Notice::GenerationFailed(fail) => SpeechMessage::Failed { fail: fail.into() },
        Notice::DownloadCancelled => SpeechMessage::DownloadCancelled,
        Notice::Downloading(Part::Engine, percent) => SpeechMessage::DownloadingEngine {
            percent: percent.into(),
        },
        Notice::Downloading(_, percent) => SpeechMessage::DownloadingModel {
            percent: percent.into(),
        },
        Notice::TranslationStarting => SpeechMessage::TranslateStarting,
        Notice::TranslationDone => SpeechMessage::TranslateDone,
        Notice::TranslationStopped => SpeechMessage::TranslateStopped,
        Notice::TranslationFailed(fail) => match fail {
            TFail::Service(service) => SpeechMessage::TranslateFailed {
                reason: failure_text(service),
            },
            TFail::Download(fail) => SpeechMessage::TranslateDownloadFailed { fail: fail.into() },
            TFail::Engine => SpeechMessage::TranslateEngineFailed,
            TFail::Source => SpeechMessage::TranslateSourceFailed,
            TFail::MissingFfmpeg => SpeechMessage::MissingFfmpeg,
            TFail::Unknown => SpeechMessage::TranslateUnknown,
        },
        Notice::TranslationDownloading(percent) => SpeechMessage::TranslateDownloading {
            percent: percent.into(),
        },
        Notice::ModelsDeleted => SpeechMessage::Deleted,
        Notice::DeleteFailed => SpeechMessage::DeleteFailed,
        Notice::ModelsBusy => SpeechMessage::DeleteBusy,
    }
}
