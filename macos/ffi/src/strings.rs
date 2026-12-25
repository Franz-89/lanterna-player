//! The interface texts the Rust side puts into sentences: the questions of the worker threads (the
//! confirmation of a download, why translation is not available on this Mac, the reasons of a failed
//! translation) and the words of the core's message rules (`lanterna_core::common::messages`: speeds,
//! times, track labels). The texts live in the Swift string tables, generated from the shared translation
//! files; the app hands them to [`set_texts`] at start-up and whenever the interface language changes, so
//! the Rust side never carries translations of its own.

use std::collections::HashMap;
use std::sync::RwLock;

use lanterna_core::common::messages::Word;
use lanterna_core::input::{Platform, text_ids};
use lanterna_core::{cast::http::remote, controls, menu, panels};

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
    TranslationNeedsAppleChip => "mac_translation_needs_apple_chip",
    TranslationReasonNetwork => "translation_reason_network",
    TranslationReasonOther => "translation_reason_other",
    TranslationReasonServer => "translation_reason_server",
    TranslationReasonTimeout => "translation_reason_timeout",
    SpeechErrorUnavailable => "speech_error_unavailable",
    SettingsClose => "settings_close",
    PreviousValue => "mac_previous_value",
    NextValue => "mac_next_value",
}

static TEXTS: RwLock<Option<HashMap<&'static str, &'static str>>> = RwLock::new(None);

/// Replaces the texts: `texts` maps a key name of [`KEY_NAMES`], or the id of a core [`Word`], to its text
/// in the current language.
/// The strings are kept for the life of the process, so a text equal to the one already held is reused:
/// only a language change adds new ones.
pub fn set_texts(texts: HashMap<String, String>) {
    let mut held = TEXTS.write().unwrap_or_else(|e| e.into_inner());
    let table = KEY_NAMES
        .iter()
        .copied()
        .chain(Word::ALL.iter().map(|word| word.id()))
        .chain(text_ids(Platform::MacOs))
        .chain(menu::text_ids(Platform::MacOs))
        .chain(controls::text_ids().iter().copied())
        .chain(panels::text_ids().iter().copied())
        .chain(panels::transcript::text_ids().iter().copied())
        .chain(remote::text_ids())
        .filter_map(|name| {
            let text = texts.get(name)?;
            let same = held
                .as_ref()
                .and_then(|t| t.get(name).copied())
                .filter(|old| *old == text.as_str());
            let kept: &'static str = match same {
                Some(old) => old,
                None => Box::leak(text.clone().into_boxed_str()),
            };
            Some((name, kept))
        })
        .collect();
    *held = Some(table);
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

/// The text of a word of the core's message rules; its id itself when no text was given.
pub fn word(word: Word) -> &'static str {
    by_id(word.id())
}

/// The text the core names by its key in the translation files ([`text_ids`]); the id itself when no text
/// was given.
pub fn by_id(id: &'static str) -> &'static str {
    TEXTS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|t| t.get(id).copied())
        .unwrap_or(id)
}

/// The text of `key` with every `{name}` replaced by its value in `values`.
pub fn text_with(key: Key, values: &[(&str, &str)]) -> String {
    lanterna_core::common::text::format_template(
        text(key),
        values,
        lanterna_core::common::text::TemplateMode::Sequential,
    )
}

#[cfg(test)]
pub use tests_support::{Lang, set_language};

#[cfg(test)]
mod tests_support;
