//! The words and colours the phone's page is built with, from the app's own catalogs and theme
//! (the same lists as windows/src/phone_remote/page.rs).

use crate::i18n::{self, Key};
use crate::theme::{self, Color};
use lanterna_core::cast::http::remote::RemotePage;

/// Names the page's script reads, with the text each one shows.
const WORDS: [(&str, Key); 26] = [
    ("title", Key::RemoteTitle),
    ("connected", Key::RemoteConnected),
    ("disconnected", Key::RemoteDisconnected),
    ("failed", Key::RemoteCommandFailed),
    ("idle", Key::RemoteIdle),
    ("back", Key::RemoteBack),
    ("forward", Key::RemoteForward),
    ("play", Key::AccPlay),
    ("pause", Key::AccPause),
    ("position", Key::AccSeek),
    ("volume", Key::AccVolume),
    ("mute", Key::AccMute),
    ("unmute", Key::AccUnmute),
    ("previous", Key::AccPrevious),
    ("next", Key::AccNext),
    ("audio", Key::MenuAudio),
    ("subtitles", Key::MenuSubtitles),
    ("off", Key::SubtitlesOff),
    ("speed", Key::MenuSpeed),
    ("fullscreen", Key::AccFullscreen),
    ("windowed", Key::AccWindowed),
    ("intro", Key::SkipIntro),
    ("recap", Key::SkipRecap),
    ("credits", Key::SkipCredits),
    ("preview", Key::SkipPreview),
    ("undo", Key::SkipUndo),
];

/// The CSS custom property that holds `color`.
fn property(name: &str, color: Color) -> String {
    let Color { r, g, b, a } = color;
    format!(
        "--{name}:rgba({:.0},{:.0},{:.0},{a});",
        r * 255.0,
        g * 255.0,
        b * 255.0
    )
}

pub(super) fn build() -> RemotePage {
    let lang = i18n::language();
    let strings = WORDS
        .into_iter()
        .map(|(name, key)| (name.to_owned(), i18n::text_in(lang, key).into()))
        .collect();
    let theme = [
        ("background", theme::GLASS.with_alpha(1.0)),
        ("glass", theme::FLOATING_GLASS),
        ("text", theme::TEXT),
        ("dim", theme::TEXT_DIM),
        ("accent", theme::WARM),
        ("ink", theme::INK),
        ("border", theme::BUTTON_BORDER),
        ("button", theme::BUTTON_BG),
        ("focus", theme::FOCUS_RING),
    ]
    .into_iter()
    .map(|(name, color)| property(name, color))
    .collect();
    RemotePage {
        language: lang.code().into(),
        strings: serde_json::Value::Object(strings),
        theme,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_gets_every_word_and_every_colour() {
        let page = build();
        let strings = page.strings.as_object().expect("an object of strings");
        assert_eq!(strings.len(), WORDS.len());
        assert!(
            strings
                .values()
                .all(|v| v.as_str().is_some_and(|s| !s.is_empty()))
        );
        for name in [
            "background",
            "glass",
            "text",
            "dim",
            "accent",
            "ink",
            "border",
            "button",
            "focus",
        ] {
            assert!(page.theme.contains(&format!("--{name}:rgba(")), "{name}");
        }
        assert!(!page.language.is_empty());
    }

    #[test]
    fn a_colour_becomes_a_css_property() {
        assert_eq!(
            property("ink", Color::rgba(1.0, 0.0, 0.5, 0.25)),
            "--ink:rgba(255,0,128,0.25);"
        );
    }
}
