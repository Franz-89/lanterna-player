//! The words and colours the phone's page is built with.

use crate::input::Texts;
use crate::theme::{self, Color};

/// Localized UI strings and theme values of the page.
pub struct RemotePage {
    pub(super) language: String,
    pub(super) strings: serde_json::Value,
    /// CSS custom properties.
    pub(super) theme: String,
}

/// Names the page's script reads, with the name of the text each one shows.
const WORDS: [(&str, &str); 26] = [
    ("title", "remote_title"),
    ("connected", "remote_connected"),
    ("disconnected", "remote_disconnected"),
    ("failed", "remote_command_failed"),
    ("idle", "remote_idle"),
    ("back", "remote_back"),
    ("forward", "remote_forward"),
    ("play", "acc_play"),
    ("pause", "acc_pause"),
    ("position", "acc_seek"),
    ("volume", "acc_volume"),
    ("mute", "acc_mute"),
    ("unmute", "acc_unmute"),
    ("previous", "acc_previous"),
    ("next", "acc_next"),
    ("audio", "menu_audio"),
    ("subtitles", "menu_subtitles"),
    ("off", "subtitles_off"),
    ("speed", "menu_speed"),
    ("fullscreen", "acc_fullscreen"),
    ("windowed", "acc_windowed"),
    ("intro", "skip_intro"),
    ("recap", "skip_recap"),
    ("credits", "skip_credits"),
    ("preview", "skip_preview"),
    ("undo", "skip_undo"),
];

/// The names of the texts the page asks for.
pub fn text_ids() -> impl Iterator<Item = &'static str> {
    WORDS.into_iter().map(|(_, id)| id)
}

/// The CSS custom property that holds `color`.
fn property(name: &str, color: Color) -> String {
    let Color { r, g, b, a } = color;
    let [r, g, b] = [r, g, b].map(|part| part * 255.0);
    format!("--{name}:rgba({r:.0},{g:.0},{b:.0},{a});")
}

impl RemotePage {
    /// The page in the language `code`, whose texts are `text`.
    pub fn new(code: &str, text: Texts) -> RemotePage {
        let strings = WORDS
            .into_iter()
            .map(|(name, id)| (name.to_owned(), text(id).into()))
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
        ];
        RemotePage {
            language: code.to_owned(),
            strings: serde_json::Value::Object(strings),
            theme: theme.map(|(name, color)| property(name, color)).concat(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_gets_every_word_and_every_colour() {
        let catalog = include_str!("../../../../../shared/i18n/en.toml");
        let page = RemotePage::new("en", &|id| id);
        let strings = page.strings.as_object().expect("an object of strings");
        assert_eq!(strings.len(), WORDS.len(), "each name once");
        for id in text_ids() {
            assert!(catalog.contains(&format!("\n{id} = ")), "{id}");
        }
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
        assert_eq!(page.language, "en");
    }

    #[test]
    fn a_colour_becomes_a_css_property() {
        assert_eq!(
            property("ink", Color::rgba(1.0, 0.0, 0.5, 0.25)),
            "--ink:rgba(255,0,128,0.25);"
        );
    }
}
