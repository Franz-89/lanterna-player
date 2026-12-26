//! The words of the generated and translated subtitles.

use lanterna_core::subtitles::controller::{Notice, TrackTitle};

use crate::dialogs::confirm::Buttons;
use crate::i18n::{self, Key};
use crate::speech::logic::TranslateFail;
use crate::speech::{AskKind, Fail, Part, TFail};

/// The name of a language in the interface language, or its code when it has none.
pub(crate) fn language_name(code: &str) -> String {
    i18n::language_name(code).map_or_else(|| code.to_uppercase(), str::to_string)
}

/// The track title: `Generated (Italian)`, `Generated` when the language is not known, or `Italian
/// (translated)`.
pub(super) fn track_title(title: &TrackTitle) -> String {
    let named = |key, code: &str| i18n::text_with(key, &[("language", &language_name(code))]);
    match title {
        TrackTitle::Generated(Some(code)) if !code.is_empty() => named(Key::SpeechTrackTitle, code),
        TrackTitle::Generated(_) => i18n::text(Key::SpeechTrackTitleUnknown).to_string(),
        TrackTitle::Translated(target) => named(Key::TranslationTrackTitle, target),
    }
}

/// The offer to translate the subtitles shown, which may be tagged with a region (`pt-BR`).
pub(super) fn offer(source: &str, target: &str) -> String {
    let name = |code: &str| {
        let language = code.trim().split(['-', '_']).next().unwrap_or(code);
        i18n::language_name(language).map_or_else(|| code.to_uppercase(), str::to_string)
    };
    i18n::text_with(
        Key::TranslateAskText,
        &[("source", &name(source)), ("target", &name(target))],
    )
}

pub(super) fn buttons_for(kind: AskKind) -> Buttons {
    match kind {
        AskKind::Download => Buttons::Download,
        AskKind::Ok => Buttons::OkCancel,
        AskKind::DeleteKeep => Buttons::DeleteKeep,
    }
}

pub(super) fn notice(notice: Notice) -> String {
    let percent = |key, percent: u8| i18n::text_with(key, &[("percent", &percent.to_string())]);
    let key = match notice {
        Notice::GenerationStarting => Key::OsdSpeechStarting,
        Notice::GenerationDone => Key::OsdSpeechDone,
        Notice::GenerationStopped => Key::OsdSpeechStopped,
        Notice::GenerationFailed(fail) => failure_key(fail),
        Notice::DownloadCancelled => Key::OsdSpeechDownloadCancelled,
        Notice::Downloading(Part::Engine, done) => {
            return percent(Key::OsdSpeechDownloadingEngine, done);
        }
        Notice::Downloading(_, done) => return percent(Key::OsdSpeechDownloadingModel, done),
        Notice::TranslationStarting => Key::OsdTranslateStarting,
        Notice::TranslationDone => Key::OsdTranslateDone,
        Notice::TranslationStopped => Key::OsdTranslateStopped,
        Notice::TranslationFailed(fail) => return translation_failure(fail),
        Notice::TranslationDownloading(done) => {
            return percent(Key::OsdTranslateDownloading, done);
        }
        Notice::ModelsDeleted => Key::OsdSpeechDeleted,
        Notice::DeleteFailed => Key::OsdSpeechDeleteFailed,
        Notice::ModelsBusy => Key::SpeechDeleteBusy,
    };
    i18n::text(key).to_string()
}

/// Why a run failed; nothing for a failure with no known reason.
pub(crate) fn failure_reason(fail: Fail) -> Option<&'static str> {
    (fail != Fail::Unknown).then(|| i18n::text(failure_key(fail)))
}

fn failure_key(fail: Fail) -> Key {
    match fail {
        Fail::Network => Key::SpeechErrorNetwork,
        Fail::Corrupt => Key::SpeechErrorCorrupt,
        Fail::Disk => Key::SpeechErrorDisk,
        Fail::Extract => Key::SpeechErrorExtract,
        Fail::Unavailable => Key::SpeechErrorUnavailable,
        Fail::Engine => Key::SpeechErrorEngine,
        Fail::MissingFfmpeg => Key::SpeechErrorFfmpeg,
        Fail::Unknown => Key::SpeechErrorUnknown,
    }
}

pub(crate) fn translation_failure(fail: TFail) -> String {
    let key = match fail {
        TFail::Service(service) => {
            let reason = service_failure(service);
            return i18n::text_with(Key::TranslationFailed, &[("reason", &reason)]);
        }
        TFail::Download(fail) => failure_key(fail),
        TFail::Engine => Key::TranslationErrorEngine,
        TFail::Source => Key::TranslationErrorSource,
        TFail::MissingFfmpeg => Key::SpeechErrorFfmpeg,
        TFail::Unknown => Key::TranslationErrorUnknown,
    };
    i18n::text(key).to_string()
}

/// Why a request to the translation server failed.
fn service_failure(fail: TranslateFail) -> String {
    let key = match fail {
        TranslateFail::Network => Key::TranslationReasonNetwork,
        TranslateFail::Timeout => Key::TranslationReasonTimeout,
        TranslateFail::Server(code) => {
            return i18n::text_with(Key::TranslationReasonServer, &[("code", &code.to_string())]);
        }
        TranslateFail::Other => Key::TranslationReasonOther,
    };
    i18n::text(key).to_string()
}

#[cfg(test)]
mod tests;
