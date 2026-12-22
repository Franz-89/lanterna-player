//! The speech-to-text and translation rows.

use super::*;

/// The entry that generates (or stops generating) subtitles, and the language of the speech.
pub(crate) fn speech_items(s: &MenuState) -> [Entry; 2] {
    let (label, enabled) = match s.speech.run {
        SpeechRun::Idle => (
            i18n::text(Key::MenuSpeechGenerate).to_string(),
            s.can_generate,
        ),
        SpeechRun::Downloading(percent) => (
            i18n::text_with(
                Key::MenuSpeechCancelDownload,
                &[("percent", &percent.to_string())],
            ),
            true,
        ),
        SpeechRun::Generating(percent) => (
            i18n::text_with(Key::MenuSpeechStop, &[("percent", &percent.to_string())]),
            true,
        ),
    };
    let mut languages = vec![radio(
        Action::SpokenLanguage(None),
        i18n::text(Key::SpeechLanguageAuto),
        s.speech.language.is_none(),
    )];
    languages.extend(crate::panels::settings::LANGUAGES.iter().map(|code| {
        radio(
            Action::SpokenLanguage(Some((*code).to_string())),
            i18n::language_name(code).unwrap_or(code),
            s.speech.language.as_deref() == Some(*code),
        )
    }));
    [
        plain(Action::SpeechToggle, label, enabled, None),
        Entry::Submenu {
            label: i18n::text(Key::MenuSpeechLanguage).into(),
            enabled: true,
            items: languages,
        },
    ]
}

/// The entry that translates the selected subtitles into the target language, or stops that. When
/// the subtitles cannot be translated the entry stays, greyed, and says why.
pub(crate) fn translate_item(s: &MenuState) -> Entry {
    use crate::speech::logic::TranslateAvail;
    let t = &s.translate;
    let language = [("language", t.language.as_str())];
    let (label, enabled) = match t.run {
        TranslateRun::Downloading(percent) => (
            i18n::text_with(
                Key::MenuSpeechCancelDownload,
                &[("percent", &percent.to_string())],
            ),
            true,
        ),
        TranslateRun::Translating(percent) => (
            i18n::text_with(Key::MenuTranslateStop, &[("percent", &percent.to_string())]),
            true,
        ),
        TranslateRun::Idle => match t.avail {
            TranslateAvail::Ready => (
                i18n::text_with(Key::MenuTranslate, &language),
                s.profile.subtitles,
            ),
            TranslateAvail::SameLanguage => {
                (i18n::text_with(Key::MenuTranslateSame, &language), false)
            }
            TranslateAvail::Pictures => (
                i18n::text_with(Key::MenuTranslatePictures, &language),
                false,
            ),
            TranslateAvail::NoSubtitle => (i18n::text_with(Key::MenuTranslate, &language), false),
        },
    };
    plain(Action::TranslateToggle, label, enabled, None)
}
