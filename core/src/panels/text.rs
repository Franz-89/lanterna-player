//! The words of the panels.

use crate::common::messages::{self, Lookup, Word};
use crate::common::text::{TemplateMode, format_template};
use crate::input::Texts;

/// The text of the row that saves subtitles beside the video where the app may not write there. Only the Linux app
/// has it.
pub const SANDBOXED_ID: &str = "setting_save_subtitles_sandboxed";

pub(super) fn fill(text: Texts, id: &'static str, values: &[(&str, &str)]) -> String {
    format_template(text(id), values, TemplateMode::SinglePass)
}

/// Calls a function of the shared messages.
pub(super) fn say<R>(text: Texts, message: impl FnOnce(Lookup) -> R) -> R {
    message(&|word: Word| text(word.id()))
}

pub(super) fn yes_no(text: Texts, value: bool) -> &'static str {
    text(if value { "setting_yes" } else { "setting_no" })
}

pub(super) fn language_name(text: Texts, code: &str) -> String {
    say(text, |t| {
        messages::language_name(t, code).map_or_else(|| code.to_uppercase(), str::to_owned)
    })
}

/// The names of every text the panels ask for, apart from the shared messages, the ones of the menus and
/// [`SANDBOXED_ID`].
pub fn text_ids() -> &'static [&'static str] {
    &[
        "about_component_detail",
        "about_component_separator",
        "about_component_spoken",
        "about_no_licenses",
        "about_spoken_separator",
        "cast_quality_1080",
        "cast_quality_2160",
        "cast_quality_720",
        "cast_quality_auto",
        "clearer_dialogue",
        "graphics_card_none",
        "graphics_card_reading",
        "graphics_card_value",
        "image_info",
        "image_info_camera",
        "image_info_exposure",
        "image_info_file_size",
        "image_info_focal",
        "image_info_format",
        "image_info_frames",
        "image_info_lens",
        "image_info_location",
        "image_info_location_present",
        "image_info_name",
        "image_info_size",
        "image_info_taken",
        "menu_audio",
        "menu_playback",
        "menu_subtitles",
        "mode_always",
        "mode_auto",
        "mode_never",
        "no_language",
        "processor_check_never",
        "processor_check_ok",
        "processor_check_run",
        "processor_check_running",
        "processor_check_slow",
        "processor_check_value",
        "remember_recent",
        "remember_recent_hint",
        "remote_address",
        "remote_code",
        "remote_connected_phones",
        "remote_copy",
        "remote_no_phones",
        "remote_scan",
        "remote_stop",
        "remote_title",
        "setting_audio_language",
        "setting_auto_next",
        "setting_auto_next_hint",
        "setting_auto_update",
        "setting_auto_update_hint",
        "setting_cast_quality",
        "setting_cast_quality_hint",
        "setting_graphics_card",
        "setting_hwdec",
        "setting_hwdec_hint",
        "setting_no",
        "setting_passthrough",
        "setting_passthrough_hint",
        "setting_processor_check",
        "setting_remember",
        "setting_remember_hint",
        "setting_save_subtitles",
        "setting_save_subtitles_hint",
        "setting_seek_step",
        "setting_skip_intro",
        "setting_skip_intro_hint",
        "setting_slideshow_interval",
        "setting_speech_model",
        "setting_speech_model_hint",
        "setting_speech_space",
        "setting_subtitle_language",
        "setting_subtitle_mode",
        "setting_translate_auto",
        "setting_translate_auto_hint",
        "setting_translation_model",
        "setting_ui_language",
        "setting_ui_language_auto",
        "setting_update_check",
        "setting_volume_step",
        "setting_window_size",
        "setting_window_size_hint",
        "setting_yes",
        "settings_footnote",
        "settings_title",
        "shortcuts_window",
        "skip_mode_ask",
        "skip_mode_auto",
        "skip_mode_never",
        "speech_accurate_needs_gpu",
        "speech_model_accurate",
        "speech_model_auto",
        "speech_model_fast",
        "speech_space_delete",
        "speech_space_value",
        "statistics_audio_codec",
        "statistics_audio_output",
        "statistics_av_sync",
        "statistics_bitrate",
        "statistics_container",
        "statistics_copy",
        "statistics_decoder_dropped",
        "statistics_dolby_vision",
        "statistics_fps",
        "statistics_hdr",
        "statistics_hwdec",
        "statistics_output_dropped",
        "statistics_report",
        "statistics_resolution",
        "statistics_software",
        "statistics_source",
        "statistics_title",
        "statistics_video_codec",
        "subtitle_background",
        "subtitle_extra_large",
        "subtitle_large",
        "subtitle_normal",
        "subtitle_size",
        "subtitle_small",
        "translation_model_accurate",
        "translation_model_auto",
        "translation_model_hint_8gb",
        "translation_model_hint_cpu",
        "translation_model_hint_disabled",
        "translation_model_hint_gpu",
        "translation_model_hint_light_gpu",
        "translation_model_light",
        "update_check_failed",
        "update_check_idle",
        "update_check_latest",
        "update_check_now",
        "update_check_ready",
        "update_check_running",
        "window_size_custom",
        "window_size_double",
        "window_size_half",
        "window_size_original",
    ]
}
