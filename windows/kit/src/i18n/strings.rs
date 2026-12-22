//! Compile-time UI string tables and formatting for the active interface language.

#[cfg(not(any(test, feature = "test-support")))]
use std::sync::atomic::{AtomicU8, Ordering};

use crate::util::{fmt_bar_time, fmt_time};
use lanterna_core::media::tracks::{
    TrackLabelParts, TrackLanguage, track_label_parts, track_language_key,
};

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

#[cfg(not(any(test, feature = "test-support")))]
static ACTIVE: AtomicU8 = AtomicU8::new(Lang::It as u8);

// Tests run in parallel threads: each keeps its own active language so that
// switching it in one test cannot affect the others.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static ACTIVE: std::cell::Cell<u8> = const { std::cell::Cell::new(Lang::It as u8) };
}

#[cfg(not(any(test, feature = "test-support")))]
pub fn set_language(lang: Lang) {
    ACTIVE.store(lang as u8, Ordering::Relaxed);
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_language(lang: Lang) {
    ACTIVE.with(|active| active.set(lang as u8));
}

#[cfg(not(any(test, feature = "test-support")))]
pub fn language() -> Lang {
    Lang::ALL[usize::from(ACTIVE.load(Ordering::Relaxed))]
}

#[cfg(any(test, feature = "test-support"))]
pub fn language() -> Lang {
    Lang::ALL[usize::from(ACTIVE.with(std::cell::Cell::get))]
}

/// Where the interface language came from, for the startup log.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LanguageSource {
    Setting,
    Installer,
    System,
    Default,
}

impl LanguageSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Setting => "setting",
            Self::Installer => "installer",
            Self::System => "Windows display language",
            Self::Default => "default",
        }
    }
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

/// Picks the interface language: the user's setting, then the installer's choice, then the first
/// Windows display language that is bundled, then English. Values that match nothing are skipped.
pub fn choose_language(
    setting: Option<&str>,
    installer: Option<&str>,
    system: &[String],
) -> (Lang, LanguageSource) {
    use lanterna_core::settings::ui_language::{LanguageSource as Core, choose_ui_language};
    let (code, source) = choose_ui_language(
        setting,
        installer,
        system,
        &bundled_codes(),
        Lang::En.code(),
    );
    let source = match source {
        Core::Setting => LanguageSource::Setting,
        Core::Installer => LanguageSource::Installer,
        Core::System => LanguageSource::System,
        Core::Default => LanguageSource::Default,
    };
    (Lang::from_code(code).unwrap_or(Lang::En), source)
}

#[cfg(test)]
pub fn resolve_language(setting: Option<&str>, installer: Option<&str>, system: &[String]) -> Lang {
    choose_language(setting, installer, system).0
}

pub fn text(key: Key) -> &'static str {
    text_in(language(), key)
}

pub fn text_in(lang: Lang, key: Key) -> &'static str {
    TEXT[lang as usize][key as usize]
}

/// The text of the catalog entry called `id` (the `snake_case` name in `shared/i18n`), for the labels core
/// names by id, such as the file types of the open dialog.
pub fn text_by_id(id: &str) -> Option<&'static str> {
    let index = KEY_IDS.iter().position(|known| *known == id)?;
    Some(TEXT[language() as usize][index])
}

/// The text of `key` with its `{name}` placeholders replaced by `values`.
pub fn text_with(key: Key, values: &[(&str, &str)]) -> String {
    format_text(key, values)
}

/// Formats a signed delay with the current language's millisecond unit.
pub fn delay_ms(ms: i64) -> String {
    let signed = match ms.cmp(&0) {
        std::cmp::Ordering::Less => format!("\u{2212}{}", ms.unsigned_abs()),
        std::cmp::Ordering::Equal => "0".into(),
        std::cmp::Ordering::Greater => format!("+{ms}"),
    };
    text_with(Key::DelayMs, &[("value", &signed)])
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
    app_name => AppName,
    empty_hint => EmptyHint,
    open_file => OpenFile,
    open_dialog_title => OpenDialogTitle,
    media_files => MediaFiles,
    all_files => AllFiles,
    menu_screenshot => MenuScreenshot,
    menu_audio => MenuAudio,
    menu_subtitles => MenuSubtitles,
    menu_speed => MenuSpeed,
    menu_aspect => MenuAspect,
    menu_360 => Menu360,
    menu_playback => MenuPlayback,
    menu_video => MenuVideo,
    projection_auto => ProjectionAuto,
    projection_on => ProjectionOn,
    projection_on_180 => ProjectionOn180,
    projection_off => ProjectionOff,
    reset_view => ResetView,
    menu_no_tracks => MenuNoTracks,
    subtitles_none => SubtitlesNone,
    load_subtitles => LoadSubtitles,
    speed_normal => SpeedNormal,
    aspect_auto => AspectAuto,
    always_on_top => AlwaysOnTop,
    picture_in_picture => PictureInPicture,
    menu_open_file => MenuOpenFile,
    menu_settings => MenuSettings,
    menu_about => MenuAbout,
    subtitle_files => SubtitleFiles,
    load_subtitles_title => LoadSubtitlesTitle,
    settings_title => SettingsTitle,
    settings_close => SettingsClose,
    setting_audio_language => SettingAudioLanguage,
    setting_subtitle_language => SettingSubtitleLanguage,
    setting_subtitle_mode => SettingSubtitleMode,
    setting_remember => SettingRemember,
    setting_remember_hint => SettingRememberHint,
    setting_hwdec => SettingHwdec,
    setting_hwdec_hint => SettingHwdecHint,
    setting_window_size => SettingWindowSize,
    setting_window_size_hint => SettingWindowSizeHint,
    window_size_half => WindowSizeHalf,
    window_size_original => WindowSizeOriginal,
    window_size_double => WindowSizeDouble,
    window_size_custom => WindowSizeCustom,
    setting_seek_step => SettingSeekStep,
    setting_volume_step => SettingVolumeStep,
    setting_auto_update => SettingAutoUpdate,
    setting_auto_update_hint => SettingAutoUpdateHint,
    settings_footnote => SettingsFootnote,
    no_language => NoLanguage,
    mode_auto => ModeAuto,
    mode_always => ModeAlways,
    mode_never => ModeNever,
    about_close => AboutClose,
    about_version => AboutVersion,
    about_tagline => AboutTagline,
    about_components => AboutComponents,
    about_no_licenses => AboutNoLicenses,
    about_open_licenses => AboutOpenLicenses,
    about_open_notices => AboutOpenNotices,
    pip_restore => PipRestore,
    pip_close => PipClose,
    acc_play => AccPlay,
    acc_pause => AccPause,
    acc_previous => AccPrevious,
    acc_next => AccNext,
    acc_elapsed => AccElapsed,
    acc_total => AccTotal,
    acc_seek => AccSeek,
    acc_mute => AccMute,
    acc_unmute => AccUnmute,
    acc_volume => AccVolume,
    acc_subtitles => AccSubtitles,
    acc_chapters => AccChapters,
    acc_replay => AccReplay,
    subtitles_unavailable => SubtitlesUnavailable,
    show_remaining_time => ShowRemainingTime,
    show_elapsed_time => ShowElapsedTime,
    acc_fullscreen => AccFullscreen,
    acc_windowed => AccWindowed,
    shortcuts_title => ShortcutsTitle,
    shortcuts_close => ShortcutsClose,
    shortcuts_spoken_or => ShortcutsSpokenOr,
}

/// The title and application name, or just the application name without a title.
pub fn window_title(title: Option<&str>) -> String {
    match title {
        Some(title) if !title.is_empty() => format_text(
            Key::WindowTitle,
            &[("title", title), ("app_name", app_name())],
        ),
        _ => app_name().to_string(),
    }
}

pub fn audio_window_title(title: &str, artist: Option<&str>) -> String {
    match artist.map(str::trim).filter(|a| !a.is_empty()) {
        Some(artist) => format_text(
            Key::AudioWindowTitle,
            &[("title", title), ("artist", artist)],
        ),
        None => window_title(Some(title)),
    }
}

pub fn audio_details(artist: Option<&str>, album: Option<&str>) -> String {
    let artist = artist.unwrap_or_default().trim();
    let album = album.unwrap_or_default().trim();
    match (artist, album) {
        ("", part) | (part, "") => part.to_string(),
        _ => format_text(Key::AudioDetails, &[("artist", artist), ("album", album)]),
    }
}

/// OSD text for the field of view of a 360 video.
pub fn field_of_view(degrees: u32) -> String {
    format_text(Key::FieldOfView, &[("degrees", &degrees.to_string())])
}

/// Accessibility value of the compass: where the view points.
pub fn heading(degrees: u32) -> String {
    format_text(Key::Heading, &[("degrees", &degrees.to_string())])
}

/// Help text of the compass: heading and field of view.
pub fn compass_help(heading: u32, fov: u32) -> String {
    format_text(
        Key::CompassHelp,
        &[("heading", &heading.to_string()), ("fov", &fov.to_string())],
    )
}

pub fn volume(percent: f64) -> String {
    let value = percent.round() as i64;
    format_text(Key::Volume, &[("value", &value.to_string())])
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

pub fn speed_label(factor: f64) -> String {
    if (factor - 1.0).abs() < 1e-9 {
        return speed_normal().to_string();
    }
    format_text(Key::SpeedLabel, &[("value", &speed_value(factor))])
}

pub fn menu_shortcut(label: &str, shortcut: &str) -> String {
    format_text(
        Key::MenuShortcut,
        &[("label", label), ("shortcut", shortcut)],
    )
}

pub fn bar_tooltip_with_key(label: &str, key: &str) -> String {
    format_text(Key::BarTooltipWithKey, &[("label", label), ("key", key)])
}

pub fn seek_percent(percent: u8, time: &str) -> String {
    format_text(
        Key::OsdSeekPercent,
        &[("percent", &percent.to_string()), ("time", time)],
    )
}

pub fn zoom_percent(percent: u32) -> String {
    format_text(Key::OsdZoom, &[("percent", &percent.to_string())])
}

pub fn resume(secs: f64) -> String {
    format_text(Key::Resume, &[("time", &fmt_time(secs))])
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

pub fn remaining_time(secs: f64) -> String {
    format_text(Key::RemainingTime, &[("time", &fmt_bar_time(secs))])
}

pub fn accessibility_time(label: &str, time: &str) -> String {
    format_text(Key::AccTime, &[("label", label), ("time", time)])
}

pub fn seek_step(seconds: u32) -> String {
    format_text(Key::SeekStep, &[("value", &seconds.to_string())])
}

pub fn volume_step(percent: u32) -> String {
    format_text(Key::VolumeStep, &[("value", &percent.to_string())])
}

pub fn about_version_label(version: &str) -> String {
    format_text(
        Key::AboutVersionLabel,
        &[("label", about_version()), ("version", version)],
    )
}

pub fn about_component_detail(version: &str, licence: &str) -> String {
    format_text(
        Key::AboutComponentDetail,
        &[
            ("version", version),
            ("separator", text(Key::AboutComponentSeparator)),
            ("licence", licence),
        ],
    )
}

pub fn about_component_spoken(name: &str, version: &str, licence: &str) -> String {
    let parts: Vec<&str> = [version, licence]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        name.to_string()
    } else {
        format_text(
            Key::AboutComponentSpoken,
            &[
                ("name", name),
                ("detail", &parts.join(text(Key::AboutSpokenSeparator))),
            ],
        )
    }
}

/// Spoken name of a shortcut line: the keys, then what they do.
pub fn shortcut_spoken(keys: &str, description: &str) -> String {
    format_text(
        Key::ShortcutsSpoken,
        &[("keys", keys), ("description", description)],
    )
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

/// OSD notice shown on the first launch after an update.
pub fn updated_to(version: &str) -> String {
    format_text(Key::UpdatedTo, &[("version", version)])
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

/// Label of a track for the OSD, with a fallback based on its ID.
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
