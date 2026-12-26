//! The words of the menus and the keys beside them.

use super::{Aspect, Availability, MenuState, PROJECTIONS, REPEAT_MODES, SUBTITLE_SIZES};
use crate::AbLoop;
use crate::common::messages::{self, Word};
use crate::common::text::{TemplateMode, format_template};
use crate::common::time_format::{format_clock, format_clock_compact};
use crate::input::{Chord, Command, Platform, Texts, chord_of, menu_bar_chord};
use crate::media::profile::KeyScope;
use crate::media::sleep::{SleepAction, SleepSetting};

/// What the builders of the entries share.
pub(super) struct Ctx<'a> {
    pub s: &'a MenuState,
    pub can: Availability,
    pub platform: Platform,
    pub scope: KeyScope,
    text: Texts<'a>,
}

impl<'a> Ctx<'a> {
    pub fn new(s: &'a MenuState, platform: Platform, text: Texts<'a>) -> Self {
        Ctx {
            s,
            can: s.facts.availability(platform),
            platform,
            scope: KeyScope::for_state(s.facts.has_media, s.facts.profile),
            text,
        }
    }

    pub fn text(&self, id: &'static str) -> String {
        (self.text)(id).to_string()
    }

    pub fn fill(&self, id: &'static str, name: &str, value: &str) -> String {
        fill(self.text, id, name, value)
    }

    /// Calls a function of the shared messages.
    pub fn say<R>(&self, message: impl FnOnce(messages::Lookup) -> R) -> R {
        message(&|word: Word| (self.text)(word.id()))
    }

    /// The text of the first platform that has its own, by name: `mac` on macOS, `linux` on Linux.
    pub fn text_on(
        &self,
        shared: &'static str,
        mac: Option<&'static str>,
        linux: Option<&'static str>,
    ) -> String {
        let own = match self.platform {
            Platform::MacOs => mac,
            Platform::Linux => linux,
            Platform::Windows => None,
        };
        self.text(own.unwrap_or(shared))
    }

    /// The keys that do what `commands` do while this kind of file is open. On macOS a menu shows only the keys
    /// the menu bar has: a letter it does not have would work in one menu and not in the other.
    pub fn keys(&self, commands: &[Command]) -> Vec<Chord> {
        commands
            .iter()
            .filter_map(|command| {
                let first = chord_of(self.platform, *command, self.scope)?;
                if self.platform == Platform::MacOs && *command != Command::MarkIntro {
                    menu_bar_chord(*command)
                } else {
                    Some(first)
                }
            })
            .collect()
    }

    pub fn sleep_choice(&self, setting: SleepSetting) -> String {
        sleep_choice(self.text, setting)
    }

    pub fn sleep_menu_title(&self) -> String {
        let sleep = self.s.sleep;
        sleep_menu_title(self.text, sleep.setting, sleep.minutes_left)
    }

    /// A time as the app writes it elsewhere: the Mac leaves the leading zero out.
    pub fn clock(&self, seconds: f64) -> String {
        match self.platform {
            Platform::MacOs => format_clock_compact(seconds),
            Platform::Windows | Platform::Linux => format_clock(seconds),
        }
    }

    pub fn chapter_label(&self, index: usize) -> String {
        let title = self.s.chapters.get(index).map_or("", |c| c.title.as_str());
        let shown = crate::media::chapters::shown_title(title).unwrap_or("");
        self.say(|t| messages::chapter(t, index, shown))
    }
}

pub(super) fn fill(text: Texts, id: &'static str, name: &str, value: &str) -> String {
    format_template(text(id), &[(name, value)], TemplateMode::SinglePass)
}

/// A setting of the sleep timer as a choice.
pub fn sleep_choice(text: Texts, setting: SleepSetting) -> String {
    match setting {
        SleepSetting::Off => text("sleep_off").to_string(),
        SleepSetting::Minutes(m) => fill(text, "sleep_minutes", "minutes", &m.to_string()),
        SleepSetting::EndOfFile => text("sleep_end_file").to_string(),
        SleepSetting::EndOfPlaylist => text("sleep_end_playlist").to_string(),
    }
}

/// What the sleep timer is set to, for its message and the title of its menu: for minutes, what is left.
pub fn sleep_state(text: Texts, setting: SleepSetting, minutes_left: Option<u32>) -> String {
    match setting {
        SleepSetting::Off => text("osd_sleep_off").to_string(),
        SleepSetting::Minutes(_) => {
            let left = setting.label_minutes(minutes_left).unwrap_or(0);
            fill(text, "osd_sleep_minutes", "minutes", &left.to_string())
        }
        SleepSetting::EndOfFile => text("osd_sleep_end_file").to_string(),
        SleepSetting::EndOfPlaylist => text("osd_sleep_end_playlist").to_string(),
    }
}

/// The title of the sleep menu: its name, and what the timer is set to once it is on.
pub fn sleep_menu_title(text: Texts, setting: SleepSetting, minutes_left: Option<u32>) -> String {
    match setting {
        SleepSetting::Off => text("menu_sleep_timer").to_string(),
        setting => {
            let state = sleep_state(text, setting, minutes_left);
            fill(text, "menu_sleep_timer_on", "value", &state)
        }
    }
}

/// The name of the label of the A-B entry: what the next press does.
pub const fn ab_menu_id(state: AbLoop) -> &'static str {
    match state {
        AbLoop::Off => "menu_repeat_ab",
        AbLoop::Point(_) => "menu_set_point_b",
        AbLoop::Range(_, _) => "menu_clear_ab",
    }
}

/// The name of the text of what happens when the timer ends.
pub const fn sleep_action_id(action: SleepAction) -> &'static str {
    match action {
        SleepAction::Pause => "sleep_then_pause",
        SleepAction::Close => "sleep_then_close",
        SleepAction::Suspend => "sleep_then_suspend",
        SleepAction::Shutdown => "sleep_then_shutdown",
    }
}

/// The names of every text the menus and the gear panel ask for on `platform`, apart from the shared messages.
pub fn text_ids(platform: Platform) -> Vec<&'static str> {
    const SHARED: &[&str] = &[
        "acc_chapters",
        "acc_next",
        "acc_previous",
        "always_on_top",
        "clearer_dialogue",
        "convert",
        "edit_picture",
        "image_info",
        "model_auto_rotate",
        "model_files",
        "model_layer_color",
        "model_layer_glow",
        "model_layer_metal",
        "model_layer_relief",
        "model_layer_shadows",
        "model_layers",
        "model_wireframe",
        "level_horizon",
        "load_subtitles",
        "log_colors_off",
        "menu_360",
        "menu_about",
        "menu_address",
        "menu_aspect",
        "menu_audio",
        "menu_cast",
        "menu_cast_find",
        "menu_cast_none",
        "menu_cast_search",
        "menu_cast_searching",
        "menu_cast_stop",
        "menu_clear_ab",
        "menu_delay",
        "menu_fill_screen",
        "menu_intro",
        "menu_keep_sub_style",
        "menu_keep_sub_style_no_encoder",
        "menu_log_colors",
        "menu_log_colors_lut",
        "menu_no_tracks",
        "menu_open",
        "menu_open_file",
        "menu_output_device",
        "menu_repeat",
        "menu_repeat_ab",
        "menu_rotate",
        "menu_set_point_b",
        "menu_settings",
        "menu_shuffle",
        "menu_sleep_timer",
        "menu_sleep_timer_on",
        "menu_speech_cancel_download",
        "menu_speech_generate",
        "menu_speech_language",
        "menu_speech_stop",
        "menu_speed",
        "menu_subtitles",
        "menu_translate",
        "menu_translate_pictures",
        "menu_translate_same",
        "menu_translate_stop",
        "menu_zoom",
        "motion_play",
        "motion_stop",
        "picture_in_picture",
        "playlist_title",
        "remote_menu",
        "reset_delay",
        "reset_view",
        "second_subtitle",
        "secondary_subtitle_position",
        "setting_slideshow_interval",
        "shortcut_zoom_in",
        "shortcut_zoom_out",
        "slideshow",
        "speech_language_auto",
        "statistics_title",
        "subtitle_appearance",
        "subtitle_background",
        "subtitle_earlier",
        "subtitle_higher",
        "subtitle_later",
        "subtitle_lower",
        "subtitle_reset_position",
        "subtitle_show_original",
        "subtitle_size",
        "subtitle_sync_audio",
        "subtitle_sync_cancel",
        "subtitle_sync_undo",
        "subtitles_none",
        "transcript",
        "transcript_same_language",
        "volume_passthrough",
        "intro_forget",
        "intro_mark_end",
        "intro_mark_end_from",
        "intro_mark_start",
        "zoom_actual",
        "zoom_fit",
        "sleep_off",
        "sleep_minutes",
        "sleep_end_file",
        "sleep_end_playlist",
        "osd_sleep_off",
        "osd_sleep_minutes",
        "osd_sleep_end_file",
        "osd_sleep_end_playlist",
    ];
    const PC: &[&str] = &[
        "clear_recent",
        "menu_open_recent",
        "menu_playback",
        "menu_screenshot",
        "menu_video",
    ];
    const MAC: &[&str] = &[
        "mac_clear_recents",
        "mac_open_recent",
        "mac_playback_menu",
        "mac_screenshot",
        "mac_video_menu",
        "windows_default",
    ];
    let own: &[&[&str]] = match platform {
        Platform::Windows => &[PC, &["windows_default"]],
        Platform::Linux => &[PC, &["output_device_default"]],
        Platform::MacOs => &[MAC],
    };
    SHARED
        .iter()
        .chain(own.iter().copied().flatten())
        .copied()
        .chain(SleepAction::ALL.map(sleep_action_id))
        .chain(Aspect::ALL.map(Aspect::label_id))
        .chain(SUBTITLE_SIZES.map(|(_, id)| id))
        .chain(REPEAT_MODES.map(|(_, id)| id))
        .chain(PROJECTIONS.map(|(_, id)| id))
        .collect()
}
