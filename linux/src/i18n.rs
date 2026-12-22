//! Interface text: the compile-time string tables of the ten languages (shared texts from
//! `shared/i18n`, Linux-only ones from `linux/i18n`, see `build.rs`) and the formatting of the
//! messages that carry values.

#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};

use lanterna_core::media::tracks::{
    TrackLabelParts, TrackLanguage, track_label_parts, track_language_key,
};

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

// Tests run in parallel threads: each keeps its own active language so that switching it in one
// test cannot affect the others.
#[cfg(not(test))]
static ACTIVE: AtomicU8 = AtomicU8::new(Lang::It as u8);

#[cfg(test)]
thread_local! {
    static ACTIVE: std::cell::Cell<u8> = const { std::cell::Cell::new(Lang::It as u8) };
}

#[cfg(not(test))]
pub fn set_language(lang: Lang) {
    ACTIVE.store(lang as u8, Ordering::Relaxed);
}

#[cfg(test)]
pub fn set_language(lang: Lang) {
    ACTIVE.with(|active| active.set(lang as u8));
}

#[cfg(not(test))]
pub fn language() -> Lang {
    Lang::ALL[usize::from(ACTIVE.load(Ordering::Relaxed))]
}

#[cfg(test)]
pub fn language() -> Lang {
    Lang::ALL[usize::from(ACTIVE.with(std::cell::Cell::get))]
}

/// Where the interface language came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LanguageSource {
    Setting,
    System,
    Default,
}

fn bundled_codes() -> Vec<&'static str> {
    Lang::ALL.iter().map(|lang| lang.code()).collect()
}

/// Maps a language tag (`de`, `pt_BR`, `zh-Hans-CN`, `en-GB`) to a bundled language, or `None`.
/// The rules (case, `_`, primary language, Traditional Chinese) are the core's `match_ui_language`.
pub fn match_language(tag: &str) -> Option<Lang> {
    lanterna_core::settings::ui_language::match_ui_language(tag, &bundled_codes())
        .and_then(Lang::from_code)
}

/// Language tags of a POSIX locale value (`it_IT.UTF-8`, `sr_RS@latin`, `de`): the encoding and the
/// modifier are dropped and `_` becomes `-`. `C`, `POSIX` and empty values give nothing.
fn locale_tag(value: &str) -> Option<String> {
    let name = value.split(['.', '@']).next().unwrap_or_default().trim();
    if name.is_empty() || name == "C" || name == "POSIX" {
        return None;
    }
    Some(name.replace('_', "-"))
}

/// The names glibc's gettext treats as "no translation": exactly `C` or `POSIX`.
fn is_c_locale(value: &str) -> bool {
    matches!(value.trim(), "C" | "POSIX")
}

/// The user's languages in order of preference, from the environment values the C library and
/// gettext use. The effective locale is the first of `LC_ALL`, `LC_MESSAGES` and `LANG` that is
/// set. When it is `C` or `POSIX` (or nothing is set) `LANGUAGE` is ignored, as glibc does, and
/// there is no preference. Otherwise the `LANGUAGE` list (colon-separated) comes first, up to the
/// first `C` or `POSIX` entry, then the effective locale itself.
pub fn system_languages_from(
    language: Option<&str>,
    lc_all: Option<&str>,
    lc_messages: Option<&str>,
    lang: Option<&str>,
) -> Vec<String> {
    let locale = [lc_all, lc_messages, lang]
        .into_iter()
        .flatten()
        .find(|value| !value.trim().is_empty());
    let Some(locale) = locale.filter(|value| !is_c_locale(value)) else {
        return Vec::new();
    };
    let mut tags: Vec<String> = language
        .unwrap_or_default()
        .split(':')
        .take_while(|entry| !is_c_locale(entry))
        .filter_map(locale_tag)
        .collect();
    tags.extend(locale_tag(locale));
    tags
}

/// [`system_languages_from`] with the values of the process environment.
pub fn system_languages() -> Vec<String> {
    let var = |name: &str| std::env::var(name).ok();
    system_languages_from(
        var("LANGUAGE").as_deref(),
        var("LC_ALL").as_deref(),
        var("LC_MESSAGES").as_deref(),
        var("LANG").as_deref(),
    )
}

/// Picks the interface language: the user's setting, then the first system language that is
/// bundled, then English. Values that match nothing are skipped.
pub fn choose_language(setting: Option<&str>, system: &[String]) -> (Lang, LanguageSource) {
    use lanterna_core::settings::ui_language::{LanguageSource as Core, choose_ui_language};
    let (code, source) =
        choose_ui_language(setting, None, system, &bundled_codes(), Lang::En.code());
    let source = match source {
        Core::Setting | Core::Installer => LanguageSource::Setting,
        Core::System => LanguageSource::System,
        Core::Default => LanguageSource::Default,
    };
    (Lang::from_code(code).unwrap_or(Lang::En), source)
}

/// Chooses the interface language from the saved setting (`None` is Automatic) and the system
/// language, makes it the active one and reports where it came from.
pub fn apply_setting(setting: Option<&str>) -> (Lang, LanguageSource) {
    let (lang, source) = choose_language(setting, &system_languages());
    set_language(lang);
    (lang, source)
}

pub fn text(key: Key) -> &'static str {
    text_in(language(), key)
}

pub fn text_in(lang: Lang, key: Key) -> &'static str {
    TEXT[lang as usize][key as usize]
}

/// The text of the key called `name` in the catalogs (`video_files`), in the active language: for a
/// name that comes from the core, which does not know this app's `Key`.
pub fn text_named(name: &str) -> Option<&'static str> {
    let index = KEY_NAMES.iter().position(|key| *key == name)?;
    Some(TEXT[language() as usize][index])
}

fn format_text(key: Key, values: &[(&str, &str)]) -> String {
    lanterna_core::common::text::format_template(
        text(key),
        values,
        lanterna_core::common::text::TemplateMode::SinglePass,
    )
}

macro_rules! text_functions {
    ($($name:ident => $key:ident),* $(,)?) => {
        $(
            pub fn $name() -> &'static str {
                text(Key::$key)
            }
        )*
    };
}

text_functions! {
    about_close => AboutClose,
    about_components => AboutComponents,
    about_no_licenses => AboutNoLicenses,
    about_open_licenses => AboutOpenLicenses,
    about_open_notices => AboutOpenNotices,
    about_tagline => AboutTagline,
    about_version => AboutVersion,
    acc_elapsed => AccElapsed,
    acc_fullscreen => AccFullscreen,
    acc_mute => AccMute,
    acc_next => AccNext,
    acc_pause => AccPause,
    acc_play => AccPlay,
    acc_previous => AccPrevious,
    acc_replay => AccReplay,
    acc_seek => AccSeek,
    acc_subtitles => AccSubtitles,
    acc_cast => AccCast,
    acc_total => AccTotal,
    acc_unmute => AccUnmute,
    acc_volume => AccVolume,
    acc_windowed => AccWindowed,
    all_files => AllFiles,
    app_name => AppName,
    aspect_auto => AspectAuto,
    compass_north => CompassNorth,
    empty_hint => EmptyHint,
    error_engine => ErrorEngine,
    error_open => ErrorOpen,
    first_file => FirstFile,
    frame_back => FrameBack,
    frame_forward => FrameForward,
    last_file => LastFile,
    load_subtitles => LoadSubtitles,
    load_subtitles_title => LoadSubtitlesTitle,
    media_files => MediaFiles,
    menu_360 => Menu360,
    menu_about => MenuAbout,
    menu_aspect => MenuAspect,
    menu_audio => MenuAudio,
    menu_button => MenuButton,
    menu_no_tracks => MenuNoTracks,
    menu_playback => MenuPlayback,
    menu_open_file => MenuOpenFile,
    menu_settings => MenuSettings,
    menu_speed => MenuSpeed,
    menu_subtitles => MenuSubtitles,
    menu_video => MenuVideo,
    clear_recent => ClearRecent,
    clearer_dialogue => ClearerDialogue,
    continue_watching => ContinueWatching,
    menu_open_recent => MenuOpenRecent,
    menu_output_device => MenuOutputDevice,
    menu_repeat => MenuRepeat,
    output_device_default => OutputDeviceDefault,
    output_device_missing => OutputDeviceMissing,
    remember_recent => RememberRecent,
    remember_recent_hint => RememberRecentHint,
    reset_delay => ResetDelay,
    subtitle_background => SubtitleBackground,
    subtitle_size => SubtitleSize,
    mode_always => ModeAlways,
    mode_auto => ModeAuto,
    mode_never => ModeNever,
    muted => Muted,
    no_audio_tracks => NoAudioTracks,
    no_language => NoLanguage,
    no_subtitles => NoSubtitles,
    open_dialog_title => OpenDialogTitle,
    open_file => OpenFile,
    osd_360_off => Osd360Off,
    osd_360_on => Osd360On,
    osd_360_unsupported => Osd360Unsupported,
    picture_in_picture => PictureInPicture,
    pip_close => PipClose,
    pip_keep_on_top_hint => PipKeepOnTopHint,
    pip_restore => PipRestore,
    projection_auto => ProjectionAuto,
    projection_off => ProjectionOff,
    projection_on => ProjectionOn,
    projection_on_180 => ProjectionOn180,
    reset_view => ResetView,
    screenshot_failed => ScreenshotFailed,
    screenshot_saved => ScreenshotSaved,
    setting_audio_language => SettingAudioLanguage,
    setting_hwdec => SettingHwdec,
    setting_hwdec_hint => SettingHwdecHint,
    setting_no => SettingNo,
    setting_remember => SettingRemember,
    setting_remember_hint => SettingRememberHint,
    setting_seek_step => SettingSeekStep,
    setting_subtitle_language => SettingSubtitleLanguage,
    setting_subtitle_mode => SettingSubtitleMode,
    setting_ui_language => SettingUiLanguage,
    setting_ui_language_auto => SettingUiLanguageAuto,
    setting_volume_step => SettingVolumeStep,
    setting_window_size => SettingWindowSize,
    setting_window_size_hint => SettingWindowSizeHint,
    setting_yes => SettingYes,
    settings_close => SettingsClose,
    settings_footnote => SettingsFootnote,
    settings_title => SettingsTitle,
    subtitles_unavailable => SubtitlesUnavailable,
    shortcuts_close => ShortcutsClose,
    shortcuts_spoken_or => ShortcutsSpokenOr,
    shortcuts_title => ShortcutsTitle,
    speed_normal => SpeedNormal,
    subtitle_files => SubtitleFiles,
    subtitles_failed => SubtitlesFailed,
    subtitles_loaded => SubtitlesLoaded,
    window_size_custom => WindowSizeCustom,
    window_size_double => WindowSizeDouble,
    window_size_half => WindowSizeHalf,
    window_size_original => WindowSizeOriginal,
    subtitles_none => SubtitlesNone,
    subtitles_off => SubtitlesOff,
    unmuted => Unmuted,
}

/// Spoken name of a shortcut line: the keys, then what they do.
pub fn shortcut_spoken(keys: &str, description: &str) -> String {
    format_text(
        Key::ShortcutsSpoken,
        &[("keys", keys), ("description", description)],
    )
}

/// OSD text for the zoom of a picture: the percentage, or "Fit" while it fills the window.
pub fn image_zoom(percent: Option<u32>) -> String {
    match percent {
        Some(percent) => format_text(Key::OsdZoom, &[("percent", &percent.to_string())]),
        None => text(Key::ZoomFit).to_owned(),
    }
}

/// OSD text for the field of view of a 360 video.
pub fn field_of_view(degrees: u32) -> String {
    format_text(Key::FieldOfView, &[("degrees", &degrees.to_string())])
}

/// Accessibility value of the orientation sphere: where the view points.
pub fn heading(degrees: u32) -> String {
    format_text(Key::Heading, &[("degrees", &degrees.to_string())])
}

/// Help text of the orientation sphere: heading and field of view.
pub fn compass_help(heading: u32, fov: u32) -> String {
    format_text(
        Key::CompassHelp,
        &[("heading", &heading.to_string()), ("fov", &fov.to_string())],
    )
}

/// Accessibility value of the seek bar: "01:23 of 10:00".
pub fn seek_value(position: &str, duration: &str) -> String {
    format_text(
        Key::SeekValue,
        &[("position", position), ("duration", duration)],
    )
}

/// Text of `key` with the `{name}` placeholders replaced by `values`.
pub fn text_with(key: Key, values: &[(&str, &str)]) -> String {
    format_text(key, values)
}

/// Notice when opening an unsupported camera RAW file.
pub fn error_unsupported_raw(maker: &str) -> String {
    format_text(Key::ErrorUnsupportedRaw, &[("maker", maker)])
}

/// "50% · 05:00": the OSD of the digit keys.
pub fn seek_percent(percent: u8, time: &str) -> String {
    format_text(
        Key::OsdSeekPercent,
        &[("percent", &percent.to_string()), ("time", time)],
    )
}

/// The remaining time as the bar shows it: a minus sign, then `m:ss`.
pub fn remaining_time(secs: f64) -> String {
    remaining_time_text(&crate::platform::util::fmt_bar_time(secs))
}

/// The remaining-time text of an already formatted `time`.
pub fn remaining_time_text(time: &str) -> String {
    format_text(Key::RemainingTime, &[("time", time)])
}

/// A signed delay with the language's millisecond unit: "+100 ms", "\u{2212}50 ms", "0 ms".
pub fn delay_ms(ms: i64) -> String {
    let signed = match ms.cmp(&0) {
        std::cmp::Ordering::Less => format!("\u{2212}{}", ms.unsigned_abs()),
        std::cmp::Ordering::Equal => "0".to_owned(),
        std::cmp::Ordering::Greater => format!("+{ms}"),
    };
    format_text(Key::DelayMs, &[("value", &signed)])
}

/// A menu label followed by the keys that do the same, GTK style: the keys are only a hint in the
/// label (the key handler of the window does the work).
pub fn menu_keys(label: &str, keys: &str) -> String {
    format!("{label}  ({keys})")
}

/// "Resumed from 12:34".
pub fn resume(secs: f64) -> String {
    format_text(
        Key::Resume,
        &[("time", &crate::platform::util::fmt_time(secs))],
    )
}

pub fn volume(percent: f64) -> String {
    let value = percent.round() as i64;
    format_text(Key::Volume, &[("value", &value.to_string())])
}

/// The permanent line over the video while casting: "Casting to <TV> · state".
pub fn cast_status(name: &str, state: &str) -> String {
    format_text(Key::CastStatus, &[("name", name), ("state", state)])
}

pub fn seek_offset(secs: f64) -> String {
    let value = secs.round() as i64;
    if value >= 0 {
        format_text(Key::SeekOffset, &[("value", &value.to_string())])
    } else {
        format_text(Key::SeekOffsetNegative, &[("value", &(-value).to_string())])
    }
}

fn speed_value(factor: f64) -> String {
    let value = format!("{factor:.2}");
    let value = value.trim_end_matches('0').trim_end_matches('.');
    value.replace('.', text(Key::DecimalSeparator))
}

pub fn speed(factor: f64) -> String {
    format_text(Key::Speed, &[("value", &speed_value(factor))])
}

/// Label of a speed in the menu: "Normal" at 1, otherwise "0,75×" with the language's separator.
pub fn speed_label(factor: f64) -> String {
    if (factor - 1.0).abs() < 1e-9 {
        return speed_normal().to_string();
    }
    format_text(Key::SpeedLabel, &[("value", &speed_value(factor))])
}

/// Accessible name of a time label: "Elapsed time: 01:23".
pub fn accessibility_time(label: &str, time: &str) -> String {
    format_text(Key::AccTime, &[("label", label), ("time", time)])
}

pub fn chapter(index: usize, title: &str) -> String {
    let number = (index + 1).to_string();
    if title.is_empty() {
        format_text(Key::Chapter, &[("number", &number)])
    } else {
        format_text(
            Key::ChapterWithTitle,
            &[("number", &number), ("title", title)],
        )
    }
}

/// Value of a seek-step choice of the settings panel.
pub fn seek_step(seconds: u32) -> String {
    format_text(Key::SeekStep, &[("value", &seconds.to_string())])
}

/// Value of a volume-step choice of the settings panel.
pub fn volume_step(percent: u32) -> String {
    format_text(Key::VolumeStep, &[("value", &percent.to_string())])
}

pub fn subtitle_track(label: &str) -> String {
    format_text(Key::SubtitleTrack, &[("label", label)])
}

pub fn aspect_ratio(label: &str) -> String {
    format_text(Key::AspectRatio, &[("label", label)])
}

pub fn audio_track(label: &str) -> String {
    format_text(Key::AudioTrack, &[("label", label)])
}

/// Window title of an audio file: "Title – Artist", or the title alone without an artist.
pub fn audio_window_title(title: &str, artist: Option<&str>) -> String {
    match artist.map(str::trim).filter(|a| !a.is_empty()) {
        Some(artist) => format_text(
            Key::AudioWindowTitle,
            &[("title", title), ("artist", artist)],
        ),
        None => title.to_owned(),
    }
}

/// The line under the title of an audio file: "Artist · Album", or whichever of the two exists.
pub fn audio_details(artist: Option<&str>, album: Option<&str>) -> String {
    let artist = artist.unwrap_or_default().trim();
    let album = album.unwrap_or_default().trim();
    match (artist, album) {
        ("", part) | (part, "") => part.to_owned(),
        _ => format_text(Key::AudioDetails, &[("artist", artist), ("album", album)]),
    }
}

/// The interface languages in selector order, written in their own languages.
pub const UI_LANGUAGES: [(Lang, &str); 10] = [
    (Lang::It, "Italiano"),
    (Lang::En, "English"),
    (Lang::Es, "Español"),
    (Lang::Fr, "Français"),
    (Lang::De, "Deutsch"),
    (Lang::PtBr, "Português (Brasil)"),
    (Lang::Ru, "Русский"),
    (Lang::ZhHans, "简体中文"),
    (Lang::Ja, "日本語"),
    (Lang::Ko, "한국어"),
];

/// Localised name of an ISO 639-1/639-2 language code, when known.
pub fn language_name(code: &str) -> Option<&'static str> {
    let key = match track_language_key(code)? {
        TrackLanguage::Italian => Key::LangIt,
        TrackLanguage::English => Key::LangEn,
        TrackLanguage::French => Key::LangFr,
        TrackLanguage::German => Key::LangDe,
        TrackLanguage::Spanish => Key::LangEs,
        TrackLanguage::Portuguese => Key::LangPt,
        TrackLanguage::Japanese => Key::LangJa,
        TrackLanguage::Chinese => Key::LangZh,
        TrackLanguage::Russian => Key::LangRu,
        TrackLanguage::Korean => Key::LangKo,
        TrackLanguage::Dutch => Key::LangNl,
        TrackLanguage::Polish => Key::LangPl,
        TrackLanguage::Swedish => Key::LangSv,
        TrackLanguage::Turkish => Key::LangTr,
        TrackLanguage::Arabic => Key::LangAr,
        TrackLanguage::Hindi => Key::LangHi,
        TrackLanguage::Greek => Key::LangEl,
        TrackLanguage::Czech => Key::LangCs,
        TrackLanguage::Ukrainian => Key::LangUk,
        TrackLanguage::Romanian => Key::LangRo,
    };
    Some(text(key))
}

/// Label of a track for the OSD: its title, else the language name, else `Track N`.
pub fn track_label(title: Option<&str>, lang: Option<&str>, id: i64) -> String {
    match track_label_parts(title, lang, id, lang.and_then(language_name)) {
        TrackLabelParts::NameWithTitle { name, title } => format_text(
            Key::TrackLabelWithTitle,
            &[("name", &name), ("title", &title)],
        ),
        TrackLabelParts::Name(name) => name,
        TrackLabelParts::Title(title) => title,
        TrackLabelParts::Numbered(id) => format_text(Key::TrackLabel, &[("id", &id.to_string())]),
    }
}

#[cfg(test)]
mod tests;
