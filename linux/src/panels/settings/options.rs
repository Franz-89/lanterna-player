//! The everyday playback options of the keys and the menu: the subtitle and audio delays, repeat,
//! clearer dialogue, the look of the subtitles and the audio output device, with the messages the
//! Windows app shows (windows/src/panels/settings/preferences.rs and menu_ui.rs are the models).

use std::rc::Rc;

use adw::prelude::*;
use lanterna_core::{Repeat, Settings, SubtitleSize};

use crate::app::state::Inner;
use crate::i18n;
use crate::i18n::Key;
use crate::menus;
use crate::panels::panel::Panel;
use crate::theme;

impl Inner {
    /// G, H, Shift+G, Shift+H and the Reset entries: moves a delay by `step` milliseconds, or sets
    /// it to zero for `None`. The subtitle delay means nothing for a song.
    pub(crate) fn change_delay(self: &Rc<Self>, audio: bool, step: Option<i64>) {
        let st = self.controller.state();
        let wanted = self.s.borrow().wanted;
        if !wanted || (audio && st.audio_track.is_none()) || (!audio && self.is_audio()) {
            return;
        }
        self.controller.change_delay(audio, step);
    }

    /// The message that follows a delay change.
    pub(crate) fn delay_notice(self: &Rc<Self>, audio: bool, ms: i64) {
        let key = if audio {
            Key::OsdAudioDelay
        } else {
            Key::OsdSubtitleDelay
        };
        self.osd(
            move || i18n::text_with(key, &[("value", &i18n::delay_ms(ms))]),
            theme::OSD_HOLD,
        );
    }

    /// Ctrl+R: off, the file, the folder, off again.
    pub(crate) fn cycle_repeat(self: &Rc<Self>) {
        self.controller.set_repeat(match self.controller.repeat() {
            Repeat::Off => Repeat::File,
            Repeat::File => Repeat::Folder,
            Repeat::Folder => Repeat::Off,
        });
    }

    pub(crate) fn repeat_notice(self: &Rc<Self>, mode: Repeat) {
        self.osd(
            move || i18n::text_with(Key::OsdRepeat, &[("value", menus::repeat_label(mode))]),
            theme::OSD_HOLD,
        );
    }

    /// Applies a settings change from a key or the menu: the player and the file follow, and the
    /// settings panel, when it is open, shows the new value.
    fn change_settings(self: &Rc<Self>, change: impl FnOnce(&mut Settings)) {
        let mut current = self.controller.settings();
        change(&mut current);
        let speech_bytes = self.speech_space();
        let view = self.models_view_for(&current);
        self.layer.with(|m| {
            if let Some(Panel::Settings(s)) = &mut m.panel {
                s.refresh(&current, speech_bytes, &view);
            }
        });
        self.controller.update_settings(current);
        self.layer.queue_draw();
    }

    /// 360 menu: levelling of the horizon of Insta360 videos on or off. The picture is projected
    /// here, so it is drawn again at once, even when paused.
    pub(crate) fn toggle_level_horizon(self: &Rc<Self>) {
        // The picture is drawn again when the player has the setting (`Update::LevelApplied`).
        self.change_settings(|s| s.level_horizon = !s.level_horizon);
    }

    /// D: clearer dialogue on or off.
    pub(crate) fn toggle_clearer_dialogue(self: &Rc<Self>) {
        self.change_settings(|s| s.clearer_dialogue = !s.clearer_dialogue);
        self.clearer_dialogue_notice();
    }

    pub(crate) fn clearer_dialogue_notice(self: &Rc<Self>) {
        let on = self.controller.settings().clearer_dialogue;
        self.osd(
            move || {
                i18n::text(if on {
                    Key::ClearerDialogueOn
                } else {
                    Key::ClearerDialogueOff
                })
                .to_owned()
            },
            theme::OSD_HOLD,
        );
    }

    pub(crate) fn set_subtitle_size(self: &Rc<Self>, size: SubtitleSize) {
        self.change_settings(|s| s.subtitle_scale = size);
    }

    pub(crate) fn toggle_subtitle_background(self: &Rc<Self>) {
        self.change_settings(|s| s.subtitle_background = !s.subtitle_background);
    }

    /// The output device chosen in the menu; `None` follows the system default. The choice is
    /// remembered by name.
    pub(crate) fn set_audio_device(self: &Rc<Self>, name: Option<String>) {
        self.change_settings(|s| s.audio_device = name);
    }

    /// "Clear list": forgets the recent files.
    pub(crate) fn clear_recent(self: &Rc<Self>) {
        self.controller.clear_recent();
    }
}
