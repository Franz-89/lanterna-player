//! The interface texts the worker threads put into questions (the confirmation of a download, the
//! notice that text goes online, the reasons of a failed translation). The texts live in the Swift
//! string tables, generated from the shared translation files; the app hands the ones listed here to
//! [`set_texts`] at start-up and whenever the interface language changes, so the Rust side never
//! carries translations of its own.

use std::collections::HashMap;
use std::sync::RwLock;

macro_rules! keys {
    ($($variant:ident => $name:literal,)*) => {
        /// A text of the shared translation files.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Key { $($variant,)* }

        impl Key {
            /// The key in the translation files.
            pub fn name(self) -> &'static str {
                match self { $(Key::$variant => $name,)* }
            }
        }

        /// Every key the worker threads use, with its name in the translation files.
        pub const KEY_NAMES: &[&str] = &[$($name,)*];
    };
}

keys! {
    SpeechComponentEngine => "speech_component_engine",
    SpeechComponentModelAccurate => "speech_component_model_accurate",
    SpeechComponentModelFast => "speech_component_model_fast",
    SpeechConfirmDownload => "speech_confirm_download",
    SpeechDownloadItem => "speech_download_item",
    TranslationComponentEngine => "translation_component_engine",
    TranslationComponentModelLight => "translation_component_model_light",
    TranslationConfirmDownloadLink => "translation_confirm_download",
    TranslationNoGpu => "mac_translation_no_gpu",
    TranslationNoticeOnline => "mac_translation_notice_online",
    TranslationReasonAddress => "mac_translation_reason_address",
    TranslationReasonForbidden => "mac_translation_reason_forbidden",
    TranslationReasonKeyRefused => "mac_translation_reason_key",
    TranslationReasonLimit => "mac_translation_reason_limit",
    TranslationReasonModel => "mac_translation_reason_model",
    TranslationReasonNetwork => "translation_reason_network",
    TranslationReasonOther => "translation_reason_other",
    TranslationReasonServer => "translation_reason_server",
    TranslationReasonTimeout => "translation_reason_timeout",
    TranslationServiceLmstudio => "mac_translation_service_lmstudio",
    TranslationServiceNone => "mac_translation_service_none",
    TranslationServiceOllama => "mac_translation_service_ollama",
    TranslationServiceOther => "mac_translation_service_other",
    SpeechErrorUnavailable => "speech_error_unavailable",
}

static TEXTS: RwLock<Option<HashMap<&'static str, &'static str>>> = RwLock::new(None);

/// Replaces the texts: `texts` maps a key name of [`KEY_NAMES`] to its text in the current language.
/// The strings are kept for the life of the process (a language change leaks a few kilobytes).
pub fn set_texts(texts: HashMap<String, String>) {
    let table = KEY_NAMES
        .iter()
        .filter_map(|name| {
            let text = texts.get(*name)?;
            let leaked: &'static str = Box::leak(text.clone().into_boxed_str());
            Some((*name, leaked))
        })
        .collect();
    *TEXTS.write().unwrap_or_else(|e| e.into_inner()) = Some(table);
}

/// The text of `key`; the key name itself when no text was given (visible, never a crash).
pub fn text(key: Key) -> &'static str {
    TEXTS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|t| t.get(key.name()).copied())
        .unwrap_or_else(|| key.name())
}

/// The text of `key` with every `{name}` replaced by its value in `values`.
pub fn text_with(key: Key, values: &[(&str, &str)]) -> String {
    let mut out = text(key).to_string();
    for (name, value) in values {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

#[cfg(test)]
pub use tests_support::{Lang, set_language};

#[cfg(test)]
mod tests_support {
    use super::*;

    pub enum Lang {
        En,
    }

    /// Loads the English texts of the shared translation file (the tests assert on them).
    pub fn set_language(_: Lang) {
        // The Mac file comes last: its texts win, as in the generated tables.
        let shared = include_str!("../../../windows-kit/i18n/en.toml");
        let mac = include_str!("../../i18n/en.toml");
        let texts = shared
            .lines()
            .chain(mac.lines())
            .filter_map(|line| {
                let (key, value) = line.split_once(" = ")?;
                let value = value.trim().strip_prefix('"')?.strip_suffix('"')?;
                Some((key.trim().to_string(), value.replace("\\n", "\n").replace("\\\"", "\"")))
            })
            .collect();
        set_texts(texts);
    }

    #[test]
    fn placeholders_are_filled() {
        set_language(Lang::En);
        assert_eq!(text_with(Key::SpeechDownloadItem, &[("name", "Engine"), ("size", "20")]), "• Engine: 20 MB");
    }
}
