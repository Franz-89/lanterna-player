//! Interface text: the compile-time string tables of the ten languages (shared texts from
//! `windows-kit/i18n`, Linux-only ones from `linux/i18n`, see `build.rs`) and the formatting of the
//! messages that carry values.

#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};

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

/// Maps a language tag (`de`, `pt_BR`, `zh-Hans-CN`, `en-GB`) to a bundled language, or `None`.
/// Case-insensitive, `_` counts as `-`. An exact code wins; otherwise the primary language decides.
/// Traditional Chinese (`zh-TW`, `zh-HK`, `zh-MO`, `zh-Hant*`) is not Simplified and never matches.
pub fn match_language(tag: &str) -> Option<Lang> {
    let tag = tag.trim().replace('_', "-").to_ascii_lowercase();
    if let Some(&lang) = Lang::ALL
        .iter()
        .find(|lang| lang.code().to_ascii_lowercase() == tag)
    {
        return Some(lang);
    }
    let mut parts = tag.split('-');
    let primary = parts.next().unwrap_or_default();
    if primary == "zh" {
        let traditional = parts.any(|p| matches!(p, "tw" | "hk" | "mo" | "hant"));
        return if traditional {
            None
        } else {
            Lang::from_code("zh-Hans")
        };
    }
    match primary {
        "pt" => Lang::from_code("pt-BR"),
        _ => Lang::ALL
            .iter()
            .copied()
            .find(|lang| lang.code().to_ascii_lowercase() == primary),
    }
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
    if let Some(lang) = setting.and_then(match_language) {
        return (lang, LanguageSource::Setting);
    }
    if let Some(lang) = system.iter().find_map(|tag| match_language(tag)) {
        return (lang, LanguageSource::System);
    }
    (Lang::En, LanguageSource::Default)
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

fn format_text(key: Key, values: &[(&str, &str)]) -> String {
    let mut rest = text(key);
    let mut output = String::with_capacity(rest.len());
    while let Some((literal, placeholder)) = rest.split_once('{') {
        output.push_str(literal);
        let Some((name, tail)) = placeholder.split_once('}') else {
            debug_assert!(false, "unclosed placeholder in {key:?}");
            output.push('{');
            output.push_str(placeholder);
            return output;
        };
        if let Some((_, value)) = values.iter().find(|(arg, _)| *arg == name) {
            output.push_str(value);
        } else {
            debug_assert!(false, "missing value for {key:?} placeholder {name:?}");
            output.push('{');
            output.push_str(name);
            output.push('}');
        }
        rest = tail;
    }
    output.push_str(rest);
    output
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
    acc_seek => AccSeek,
    acc_subtitles => AccSubtitles,
    acc_cast => AccCast,
    acc_total => AccTotal,
    acc_unmute => AccUnmute,
    acc_volume => AccVolume,
    acc_windowed => AccWindowed,
    all_files => AllFiles,
    audio_files => AudioFiles,
    app_name => AppName,
    aspect_auto => AspectAuto,
    compass_east => CompassEast,
    compass_north => CompassNorth,
    compass_south => CompassSouth,
    compass_west => CompassWest,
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
    video_files => VideoFiles,
}

/// Spoken name of a shortcut line: the keys, then what they do.
pub fn shortcut_spoken(keys: &str, description: &str) -> String {
    format_text(
        Key::ShortcutsSpoken,
        &[("keys", keys), ("description", description)],
    )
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
    format_text(Key::Resume, &[("time", &crate::util::fmt_time(secs))])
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
    let key = match code.to_ascii_lowercase().as_str() {
        "it" | "ita" => Key::LangIt,
        "en" | "eng" => Key::LangEn,
        "fr" | "fre" | "fra" => Key::LangFr,
        "de" | "ger" | "deu" => Key::LangDe,
        "es" | "spa" => Key::LangEs,
        "pt" | "por" => Key::LangPt,
        "ja" | "jpn" => Key::LangJa,
        "zh" | "chi" | "zho" => Key::LangZh,
        "ru" | "rus" => Key::LangRu,
        "ko" | "kor" => Key::LangKo,
        "nl" | "dut" | "nld" => Key::LangNl,
        "pl" | "pol" => Key::LangPl,
        "sv" | "swe" => Key::LangSv,
        "tr" | "tur" => Key::LangTr,
        "ar" | "ara" => Key::LangAr,
        "hi" | "hin" => Key::LangHi,
        "el" | "gre" | "ell" => Key::LangEl,
        "cs" | "cze" | "ces" => Key::LangCs,
        "uk" | "ukr" => Key::LangUk,
        "ro" | "rum" | "ron" => Key::LangRo,
        _ => return None,
    };
    Some(text(key))
}

/// Label of a track for the OSD: its title, else the language name, else `Track N`.
pub fn track_label(title: Option<&str>, lang: Option<&str>, id: i64) -> String {
    if let Some(l) = lang {
        let name = language_name(l).map_or_else(|| l.to_uppercase(), str::to_string);
        return match title {
            Some(t) if !t.eq_ignore_ascii_case(&name) && !t.eq_ignore_ascii_case(l) => {
                format_text(Key::TrackLabelWithTitle, &[("name", &name), ("title", t)])
            }
            _ => name,
        };
    }
    match title {
        Some(t) => t.to_string(),
        None => format_text(Key::TrackLabel, &[("id", &id.to_string())]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn italian_is_the_default_and_every_text_is_filled() {
        assert_eq!(Lang::from_code("it"), Some(Lang::It));
        assert_eq!(language(), Lang::It);
        for &lang in Lang::ALL {
            for (index, value) in TEXT[lang as usize].iter().enumerate() {
                assert!(
                    !value.is_empty(),
                    "{lang:?} text at key index {index} is empty"
                );
            }
        }
    }

    #[test]
    fn every_accessor_resolves_in_every_language() {
        let original = language();
        for &lang in Lang::ALL {
            set_language(lang);
            let fns: [fn() -> &'static str; 5] = [
                app_name,
                menu_button,
                pip_keep_on_top_hint,
                setting_ui_language,
                setting_ui_language_auto,
            ];
            for f in fns {
                assert!(!f().is_empty(), "{lang:?}");
            }
        }
        set_language(original);
    }

    #[test]
    fn formatting_substitutes_placeholders() {
        assert_eq!(field_of_view(75), "Campo visivo 75\u{b0}");
        assert_eq!(heading(90), "Direzione 90\u{b0}");
        assert_eq!(
            compass_help(90, 75),
            "Direzione 90\u{b0}, campo visivo 75\u{b0}"
        );
        assert_eq!(seek_value("01:23", "10:00"), "01:23 di 10:00");
        assert_eq!(volume(79.6), "Volume 80 %");
        assert_eq!(seek_offset(5.0), "+5 s");
        assert_eq!(seek_offset(-10.0), "\u{2212}10 s");
        assert_eq!(speed(1.25), "Velocit\u{e0} 1,25\u{d7}");
        assert_eq!(speed(1.0), "Velocit\u{e0} 1\u{d7}");
        assert_eq!(speed(0.5), "Velocit\u{e0} 0,5\u{d7}");
        assert_eq!(chapter(2, ""), "Capitolo 3");
        assert_eq!(chapter(0, "Intro"), "Capitolo 1: Intro");
        assert_eq!(chapter(0, "{number}"), "Capitolo 1: {number}");
        assert_eq!(seek_step(5), "5 s");
        assert_eq!(volume_step(10), "10 %");
    }

    #[test]
    fn format_text_fills_named_placeholders() {
        assert_eq!(
            format_text(Key::TrackLabelWithTitle, &[("name", "A"), ("title", "B")]),
            "A (B)"
        );
        set_language(Lang::En);
        assert_eq!(
            format_text(Key::SeekValue, &[("position", "1"), ("duration", "2")]),
            "1 of 2"
        );
        set_language(Lang::It);
    }

    #[test]
    fn decimal_separator_follows_the_language() {
        set_language(Lang::En);
        assert!(speed(1.25).contains("1.25"), "{}", speed(1.25));
        set_language(Lang::De);
        assert!(speed(1.25).contains("1,25"), "{}", speed(1.25));
        set_language(Lang::It);
    }

    #[test]
    fn track_labels() {
        assert_eq!(track_label(None, Some("ita"), 1), "Italiano");
        assert_eq!(
            track_label(Some("Commento"), Some("eng"), 2),
            "Inglese (Commento)"
        );
        assert_eq!(track_label(Some("Italiano"), Some("ita"), 2), "Italiano");
        assert_eq!(track_label(None, Some("xyz"), 3), "XYZ");
        assert_eq!(track_label(None, None, 4), "Traccia 4");
    }

    fn code(tag: &str) -> Option<&'static str> {
        match_language(tag).map(Lang::code)
    }

    #[test]
    fn language_tags_match_case_insensitively_and_exactly() {
        assert_eq!(code("pt-BR"), Some("pt-BR"));
        assert_eq!(code("PT_br"), Some("pt-BR"));
        assert_eq!(code("zh-Hans"), Some("zh-Hans"));
        assert_eq!(code("DE"), Some("de"));
        assert_eq!(code(" it "), Some("it"));
    }

    #[test]
    fn language_tags_match_by_primary_language() {
        for (tag, expected) in [
            ("de-AT", "de"),
            ("en-GB", "en"),
            ("es-MX", "es"),
            ("fr-CA", "fr"),
            ("pt-PT", "pt-BR"),
            ("pt", "pt-BR"),
            ("ru-RU", "ru"),
            ("ja-JP", "ja"),
            ("ko-KR", "ko"),
            ("it-CH", "it"),
        ] {
            assert_eq!(code(tag), Some(expected), "{tag}");
        }
    }

    #[test]
    fn chinese_matches_only_simplified() {
        for tag in ["zh-CN", "zh-SG", "zh-Hans", "zh-Hans-CN", "zh", "zh_cn"] {
            assert_eq!(code(tag), Some("zh-Hans"), "{tag}");
        }
        for tag in ["zh-TW", "zh-HK", "zh-MO", "zh-Hant", "zh-Hant-TW", "zh_tw"] {
            assert_eq!(code(tag), None, "{tag}");
        }
        assert_eq!(code("xx"), None);
        assert_eq!(code(""), None);
    }

    fn list(tags: &[&str]) -> Vec<String> {
        tags.iter().map(|t| (*t).to_string()).collect()
    }

    #[test]
    fn language_precedence() {
        let os = list(&["fr-FR"]);
        assert_eq!(
            choose_language(Some("de"), &os),
            (Lang::De, LanguageSource::Setting)
        );
        assert_eq!(
            choose_language(None, &os),
            (Lang::Fr, LanguageSource::System)
        );
        assert_eq!(
            choose_language(Some("xx"), &os),
            (Lang::Fr, LanguageSource::System)
        );
        assert_eq!(
            choose_language(None, &[]),
            (Lang::En, LanguageSource::Default)
        );
        assert_eq!(choose_language(Some(""), &list(&[""])).0, Lang::En);
    }

    #[test]
    fn system_languages_are_tried_in_order_and_unsupported_ones_skipped() {
        let tags = list(&["zh-TW", "sv-SE", "es-ES", "de-DE"]);
        assert_eq!(choose_language(None, &tags).0, Lang::Es);
        assert_eq!(
            choose_language(None, &list(&["zh-TW", "sv-SE"])).0,
            Lang::En
        );
    }

    #[test]
    fn environment_locales_become_language_tags() {
        let from = system_languages_from;
        assert_eq!(from(None, None, None, Some("fr_FR.UTF-8")), ["fr-FR"]);
        assert_eq!(from(None, None, None, Some("sr_RS@latin")), ["sr-RS"]);
        assert_eq!(from(None, None, None, Some("pt_BR.utf8@euro")), ["pt-BR"]);
        // LANGUAGE is a colon-separated list that comes first.
        assert_eq!(
            from(Some("de:fr_FR.UTF-8"), None, None, Some("it_IT.UTF-8")),
            ["de", "fr-FR", "it-IT"]
        );
        // LC_ALL beats LC_MESSAGES, which beats LANG; empty values are skipped.
        assert_eq!(
            from(None, Some("ja_JP"), Some("ko_KR"), Some("de")),
            ["ja-JP"]
        );
        assert_eq!(from(None, Some(""), Some("ko_KR"), Some("de")), ["ko-KR"]);
        assert_eq!(from(None, None, None, Some("de")), ["de"]);
        // The C locale and an empty environment say nothing.
        assert!(from(None, None, None, Some("C")).is_empty());
        assert!(from(Some(""), None, None, Some("POSIX")).is_empty());
        assert!(from(None, None, None, None).is_empty());
        let chosen = |tags: Vec<String>| choose_language(None, &tags).0;
        assert_eq!(
            chosen(from(None, None, None, Some("zh_CN.UTF-8"))),
            Lang::ZhHans
        );
        assert_eq!(
            chosen(from(None, None, None, Some("zh_TW.UTF-8"))),
            Lang::En
        );
        assert_eq!(
            chosen(from(Some("sv:ru"), None, None, Some("it"))),
            Lang::Ru
        );
        assert_eq!(chosen(from(None, None, None, Some("C"))), Lang::En);
    }

    #[test]
    fn language_list_follows_glibc_rules() {
        let from = system_languages_from;
        // A C or POSIX effective locale ignores LANGUAGE, whichever variable sets it.
        assert!(from(Some("de"), None, None, Some("C")).is_empty());
        assert!(from(Some("de"), None, None, Some("POSIX")).is_empty());
        assert!(from(Some("de"), Some("C"), None, Some("it_IT.UTF-8")).is_empty());
        assert!(from(Some("de"), None, Some("C"), Some("it_IT.UTF-8")).is_empty());
        // Nothing set is the C locale too.
        assert!(from(Some("de"), None, None, None).is_empty());
        // A C.UTF-8 locale is a real one: LANGUAGE still applies.
        assert_eq!(from(Some("de"), None, None, Some("C.UTF-8")), ["de"]);
        // The first C or POSIX entry ends the list.
        assert_eq!(
            from(Some("de:C:fr"), None, None, Some("it_IT")),
            ["de", "it-IT"]
        );
        assert_eq!(from(Some("POSIX:fr"), None, None, Some("it_IT")), ["it-IT"]);
        // A later variable does not rescue an effective C locale.
        assert!(from(Some("fr"), Some("POSIX"), None, Some("de_DE")).is_empty());
        let chosen = |tags: Vec<String>| choose_language(None, &tags).0;
        assert_eq!(chosen(from(Some("fr"), None, None, Some("C"))), Lang::En);
    }

    #[test]
    fn language_list_and_codes() {
        let mut codes: Vec<&str> = Lang::ALL.iter().map(|lang| lang.code()).collect();
        codes.sort_unstable();
        let mut expected = [
            "it", "en", "es", "fr", "de", "pt-BR", "ru", "zh-Hans", "ja", "ko",
        ];
        expected.sort_unstable();
        assert_eq!(codes, expected);
        for &lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        assert_eq!(Lang::from_code("xx"), None);
        for (lang, _) in UI_LANGUAGES {
            assert!(Lang::ALL.contains(&lang));
        }
    }

    #[test]
    fn every_language_formats_every_function_without_leftover_braces() {
        let original = language();
        for &lang in Lang::ALL {
            set_language(lang);
            let outputs = [
                field_of_view(75),
                heading(90),
                compass_help(90, 75),
                seek_value("1:01", "2:02"),
                volume(79.6),
                seek_offset(5.0),
                seek_offset(-10.0),
                speed(1.25),
                chapter(0, ""),
                chapter(0, "Intro"),
                seek_step(5),
                volume_step(5),
                subtitle_track("Track"),
                aspect_ratio("16:9"),
                audio_track("Track"),
                audio_window_title("Title", Some("Artist")),
                audio_details(Some("Artist"), Some("Album")),
                track_label(Some("Title"), Some("eng"), 1),
                track_label(None, None, 4),
            ];
            for output in outputs {
                assert!(!output.is_empty(), "{lang:?}: empty output");
                assert!(
                    !output.contains('{') && !output.contains('}'),
                    "{lang:?}: leftover brace in {output:?}"
                );
            }
        }
        set_language(original);
    }
}
