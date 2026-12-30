//! Generating and translating subtitles.

use super::text::{Ctx, fill};
use super::{Action, Entry, ItemKind, SpeechRun, TranslateRun};
use crate::common::messages::{self, Word};
use crate::input::Texts;
use crate::media::tracks::{PREFERRED_LANGUAGES, canonical_language};
use crate::speech::lang;
use crate::subtitles::source::TranslateAvail;

/// The entry that generates subtitles or stops that, the language of the speech, and the entry that translates the
/// selected subtitles. Their labels say what they do now, so they carry no check.
pub(super) fn entries(c: &Ctx) -> [Entry; 3] {
    [generate(c), spoken_languages(c), translate(c)]
}

fn can_generate(c: &Ctx) -> bool {
    c.s.speech.can_generate && c.s.facts.has_media && c.s.facts.profile.speech
}

/// The entry of the gear panel: it offers the generation while the file has no subtitles, and stops a run.
pub(super) fn gear_entry(c: &Ctx) -> Option<Entry> {
    let running = c.s.speech.run != SpeechRun::Idle;
    (running || (c.s.subtitles.is_empty() && can_generate(c))).then(|| generate(c))
}

fn generate(c: &Ctx) -> Entry {
    match c.s.speech.run {
        SpeechRun::Idle => Entry::plain(
            Action::SpeechToggle,
            c.text("menu_speech_generate"),
            can_generate(c),
        ),
        SpeechRun::Downloading(percent) => running(
            c,
            Action::SpeechToggle,
            "menu_speech_cancel_download",
            percent,
        ),
        SpeechRun::Generating(percent) => {
            running(c, Action::SpeechToggle, "menu_speech_stop", percent)
        }
    }
}

fn running(c: &Ctx, action: Action, id: &'static str, percent: u8) -> Entry {
    Entry::plain(action, c.fill(id, "percent", &percent.to_string()), true)
}

fn spoken_languages(c: &Ctx) -> Entry {
    let items = language_choices(c, c.s.speech.language.as_deref());
    Entry::submenu(c.text("menu_speech_language"), true, items)
}

/// Found out by listening, or one of the languages; `chosen` is checked.
pub(super) fn language_choices(c: &Ctx, chosen: Option<&str>) -> Vec<Entry> {
    let mut items = vec![Entry::radio(
        Action::SpokenLanguage(None),
        c.text("speech_language_auto"),
        chosen.is_none(),
    )];
    items.extend(PREFERRED_LANGUAGES.iter().map(|code| {
        let name = c.say(|t| messages::language_name(t, code).map(str::to_string));
        Entry::radio(
            Action::SpokenLanguage(Some((*code).to_string())),
            name.unwrap_or_else(|| (*code).to_string()),
            chosen == Some(*code),
        )
    }));
    items
}

/// The languages of the "Translate…" button of the transcript panel.
/// `target` is the controller's (`Controller::target`) and is checked; the language of the audio
/// (`Controller::audio_language`) is there and off, with a label that says why.
pub fn transcript_language_menu(text: Texts, target: &str, audio: Option<&str>) -> Vec<Entry> {
    let checked = lang::transcript_target(target);
    let entry = |code: &'static str| {
        let language = canonical_language(code);
        let name = messages::language_name(&|word: Word| text(word.id()), &language)
            .map_or_else(|| code.to_string(), str::to_string);
        let same = audio.is_some_and(|audio| lang::is_same_language(audio, code));
        Entry::Item {
            action: Action::TranscriptLanguage(code.to_string()),
            label: match same {
                true => fill(text, "transcript_same_language", "language", &name),
                false => name,
            },
            detail: None,
            keys: Vec::new(),
            kind: ItemKind::Radio,
            checked: checked == Some(code),
            enabled: !same,
        }
    };
    lang::TRANSCRIPT_TARGETS.into_iter().map(entry).collect()
}

/// When the subtitles cannot be translated the entry stays, greyed, and says why.
fn translate(c: &Ctx) -> Entry {
    let t = &c.s.translate;
    let id = match t.run {
        TranslateRun::Downloading(percent) => {
            return running(
                c,
                Action::TranslateToggle,
                "menu_speech_cancel_download",
                percent,
            );
        }
        TranslateRun::Translating(percent) => {
            return running(c, Action::TranslateToggle, "menu_translate_stop", percent);
        }
        TranslateRun::Idle => match t.avail {
            TranslateAvail::Ready | TranslateAvail::NoSubtitle => "menu_translate",
            TranslateAvail::SameLanguage => "menu_translate_same",
            TranslateAvail::Pictures => "menu_translate_pictures",
        },
    };
    Entry::plain(
        Action::TranslateToggle,
        c.fill(id, "language", &t.language),
        t.avail == TranslateAvail::Ready && c.can.subtitles,
    )
}
