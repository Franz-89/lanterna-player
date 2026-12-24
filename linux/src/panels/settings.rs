//! The settings panel on the right edge of the window, also used for the panels that list facts (statistics, picture
//! information) and for the phone remote. The core has its model; `draw.rs` paints it. The other files are the
//! options reached from the keys and the menus.

use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
pub use lanterna_core::panels::PanelKey;
pub use lanterna_core::panels::settings::*;

use crate::draw::paint::{self, Font};
use crate::i18n;
use crate::input::text_of;

pub(crate) mod draw;
pub(crate) mod options;
pub(crate) mod video_ui;

/// The texts of a panel that are measured on `widget`, the one it is drawn on.
pub fn panel_texts(widget: &impl IsA<gtk::Widget>) -> PanelTexts {
    // The panel belongs to the widget: a strong reference would keep both alive.
    let widget: glib::WeakRef<gtk::Widget> = widget.upcast_ref().downgrade();
    let screen = widget.clone();
    let setting = move || NoteSetting {
        language: i18n::language().code(),
        scale: screen.upgrade().map_or(1.0, |w| w.scale_factor() as f32),
    };
    let note_height = move |text: &str, width: f32| {
        widget.upgrade().map_or(0.0, |widget| {
            paint::wrapped_height(&widget, text, Font::NOTE, width)
        })
    };
    PanelTexts {
        text: text_of,
        note_height: Rc::new(note_height),
        setting: Rc::new(setting),
    }
}

/// A panel whose texts are measured on `widget`, the one it is drawn on.
pub fn rows_panel(
    kind: PanelKind,
    rows: Vec<Row>,
    height: f32,
    widget: &impl IsA<gtk::Widget>,
) -> SettingsPanel {
    SettingsPanel::new(kind, rows, height, panel_texts(widget))
}

/// A panel for the tests that have no screen: its texts take a fixed height for each line.
#[cfg(test)]
pub fn test_panel(kind: PanelKind, rows: Vec<Row>, height: f32) -> SettingsPanel {
    let texts = PanelTexts {
        text: text_of,
        note_height: Rc::new(|text, _| 16.0 * text.lines().count() as f32),
        setting: Rc::new(|| NoteSetting {
            language: i18n::language().code(),
            scale: 1.0,
        }),
    };
    SettingsPanel::new(kind, rows, height, texts)
}

/// The rows of the settings on a computer whose hardware is `models`.
#[cfg(test)]
pub fn test_rows(s: &lanterna_core::Settings, models: &ModelsView) -> Vec<Row> {
    let facts = SettingsFacts {
        speech_bytes: 0,
        models: &models.facts(&text_of),
        updates: None,
        saves_beside_videos: true,
    };
    settings_rows(s, &facts, &text_of)
}
