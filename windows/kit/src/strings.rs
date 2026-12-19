//! Compile-time UI string tables and formatting for the active interface language.

#[cfg(not(any(test, feature = "test-support")))]
use std::sync::atomic::{AtomicU8, Ordering};

use crate::util::fmt_time;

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

/// Maps a language tag (`de`, `pt_BR`, `zh-Hans-CN`, `en-GB`) to a bundled language, or `None`.
/// Case-insensitive, `_` counts as `-`. An exact code wins; otherwise the primary language decides.
/// Traditional Chinese (`zh-TW`, `zh-HK`, `zh-MO`, `zh-Hant*`) is not Simplified and never matches.
pub fn match_language(tag: &str) -> Option<Lang> {
    let tag = tag.trim().replace('_', "-").to_ascii_lowercase();
    if let Some(&lang) = Lang::ALL.iter().find(|lang| lang.code().to_ascii_lowercase() == tag) {
        return Some(lang);
    }
    let mut parts = tag.split('-');
    let primary = parts.next().unwrap_or_default();
    if primary == "zh" {
        let traditional = parts.any(|p| matches!(p, "tw" | "hk" | "mo" | "hant"));
        return if traditional { None } else { Lang::from_code("zh-Hans") };
    }
    match primary {
        "pt" => Lang::from_code("pt-BR"),
        _ => Lang::ALL.iter().copied().find(|lang| lang.code().to_ascii_lowercase() == primary),
    }
}

/// Picks the interface language: the user's setting, then the installer's choice, then the first
/// Windows display language that is bundled, then English. Values that match nothing are skipped.
pub fn choose_language(setting: Option<&str>, installer: Option<&str>, system: &[String]) -> (Lang, LanguageSource) {
    if let Some(lang) = setting.and_then(match_language) {
        return (lang, LanguageSource::Setting);
    }
    if let Some(lang) = installer.and_then(match_language) {
        return (lang, LanguageSource::Installer);
    }
    if let Some(lang) = system.iter().find_map(|tag| match_language(tag)) {
        return (lang, LanguageSource::System);
    }
    (Lang::En, LanguageSource::Default)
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
    app_name => AppName,
    empty_hint => EmptyHint,
    open_file => OpenFile,
    open_dialog_title => OpenDialogTitle,
    media_files => MediaFiles,
    video_files => VideoFiles,
    audio_files => AudioFiles,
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
    acc_fullscreen => AccFullscreen,
    acc_windowed => AccWindowed,
    shortcuts_title => ShortcutsTitle,
    shortcuts_close => ShortcutsClose,
    shortcuts_spoken_or => ShortcutsSpokenOr,
}

/// The title and application name, or just the application name without a title.
pub fn window_title(title: Option<&str>) -> String {
    match title {
        Some(title) if !title.is_empty() => format_text(Key::WindowTitle, &[("title", title), ("app_name", app_name())]),
        _ => app_name().to_string(),
    }
}

pub fn audio_window_title(title: &str, artist: Option<&str>) -> String {
    match artist.map(str::trim).filter(|a| !a.is_empty()) {
        Some(artist) => format_text(Key::AudioWindowTitle, &[("title", title), ("artist", artist)]),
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
    format_text(Key::CompassHelp, &[("heading", &heading.to_string()), ("fov", &fov.to_string())])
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
    format_text(Key::MenuShortcut, &[("label", label), ("shortcut", shortcut)])
}

pub fn resume(secs: f64) -> String {
    format_text(Key::Resume, &[("time", &fmt_time(secs))])
}

pub fn chapter(index: usize, title: &str) -> String {
    let number = (index + 1).to_string();
    if title.is_empty() {
        format_text(Key::Chapter, &[("number", &number)])
    } else {
        format_text(Key::ChapterWithTitle, &[("number", &number), ("title", title)])
    }
}

pub fn chapter_tooltip(time: &str, chapter: &str) -> String {
    format_text(Key::ChapterTooltip, &[("time", time), ("chapter", chapter)])
}

pub fn remaining_time(secs: f64) -> String {
    format_text(Key::RemainingTime, &[("time", &fmt_time(secs))])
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
    format_text(Key::AboutVersionLabel, &[("label", about_version()), ("version", version)])
}

pub fn about_component_detail(version: &str, licence: &str) -> String {
    format_text(Key::AboutComponentDetail, &[
        ("version", version),
        ("separator", text(Key::AboutComponentSeparator)),
        ("licence", licence),
    ])
}

pub fn about_component_spoken(name: &str, version: &str, licence: &str) -> String {
    let parts: Vec<&str> = [version, licence].into_iter().filter(|part| !part.is_empty()).collect();
    if parts.is_empty() {
        name.to_string()
    } else {
        format_text(Key::AboutComponentSpoken, &[("name", name), ("detail", &parts.join(text(Key::AboutSpokenSeparator)))])
    }
}

/// Spoken name of a shortcut line: the keys, then what they do.
pub fn shortcut_spoken(keys: &str, description: &str) -> String {
    format_text(Key::ShortcutsSpoken, &[("keys", keys), ("description", description)])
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

/// Label of a track for the OSD, with a fallback based on its ID.
pub fn track_label(title: Option<&str>, lang: Option<&str>, id: i64) -> String {
    if let Some(l) = lang {
        let name = language_name(l).map_or_else(|| l.to_uppercase(), str::to_string);
        return match title {
            Some(t) if !t.eq_ignore_ascii_case(&name) && !t.eq_ignore_ascii_case(l) =>
                format_text(Key::TrackLabelWithTitle, &[("name", &name), ("title", t)]),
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
    fn italian_catalogue_and_default_language() {
        assert_eq!(Lang::from_code("it"), Some(Lang::It));
        assert_eq!(Lang::It.code(), "it");
        assert_eq!(language(), Lang::It);
        for (index, value) in TEXT[Lang::It as usize].iter().enumerate() {
            assert!(!value.is_empty(), "Italian text at key index {index} is empty");
        }
    }

    #[test]
    fn formatting_substitutes_placeholders() {
        for output in [
            window_title(Some("Film")),
            audio_window_title("Title", Some("Artist")),
            compass_help(90, 75),
            chapter(0, "Intro"),
            seek_offset(-10.0),
            speed(1.25),
            volume(79.6),
        ] {
            assert!(!output.contains('{'), "unsubstituted placeholder in {output:?}");
        }
        assert_eq!(chapter(0, "{number}"), "Capitolo 1: {number}");
        assert_eq!(chapter_tooltip("12:34", "Capitolo 1"), "12:34  \u{b7}  Capitolo 1");
        assert_eq!(menu_shortcut(menu_open_file(), "Ctrl+O"), "Apri file\u{2026}\tCtrl+O");
    }

    #[test]
    fn titles_and_numbers() {
        assert_eq!(window_title(None), "Lanterna");
        assert_eq!(window_title(Some("Film")), "Film \u{2014} Lanterna");
        assert_eq!(field_of_view(75), "Campo visivo 75\u{b0}");
        assert_eq!(heading(90), "Direzione 90\u{b0}");
        assert_eq!(compass_help(90, 75), "Direzione 90\u{b0}, campo visivo 75\u{b0}");
        assert_eq!(volume(79.6), "Volume 80 %");
        assert_eq!(seek_offset(5.0), "+5 s");
        assert_eq!(seek_offset(-10.0), "\u{2212}10 s");
        assert_eq!(speed(1.25), "Velocit\u{e0} 1,25\u{d7}");
        assert_eq!(speed(1.0), "Velocit\u{e0} 1\u{d7}");
        assert_eq!(speed(0.5), "Velocit\u{e0} 0,5\u{d7}");
        assert_eq!(resume(754.0), "Ripresa da 12:34");
        assert_eq!(chapter(2, ""), "Capitolo 3");
        assert_eq!(chapter(0, "Intro"), "Capitolo 1: Intro");
        assert_eq!(updated_to("0.2.0"), "Aggiornato alla 0.2.0");
    }

    #[test]
    fn about_spoken_label() {
        let libass = about_component_spoken("libass", "0.17.5", "ISC");
        assert_eq!(libass, "libass, 0.17.5, ISC");
        assert_eq!(about_component_spoken("zlib", "1.3", ""), "zlib, 1.3");
        assert_eq!(about_component_spoken("x", "", "MIT"), "x, MIT");
        assert_eq!(about_component_spoken("x", "", ""), "x");
        // A separator-like sequence inside the data is left untouched.
        assert_eq!(about_component_spoken("x", "1", "A \u{b7} B"), "x, 1, A \u{b7} B");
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
        assert_eq!(resolve_language(Some("de"), Some("ja"), &os), Lang::De);
        assert_eq!(resolve_language(None, Some("ja"), &os), Lang::Ja);
        assert_eq!(resolve_language(None, None, &os), Lang::Fr);
        assert_eq!(resolve_language(Some("xx"), Some("ko-KR"), &os), Lang::Ko);
        assert_eq!(resolve_language(Some("xx"), Some("yy"), &os), Lang::Fr);
        assert_eq!(choose_language(Some("de"), None, &[]).1, LanguageSource::Setting);
        assert_eq!(choose_language(None, Some("de"), &[]).1, LanguageSource::Installer);
        assert_eq!(choose_language(None, None, &os).1, LanguageSource::System);
        assert_eq!(choose_language(None, None, &[]).1, LanguageSource::Default);
    }

    #[test]
    fn system_languages_are_tried_in_order_and_unsupported_ones_skipped() {
        assert_eq!(resolve_language(None, None, &list(&["zh-TW", "sv-SE", "es-ES", "de-DE"])), Lang::Es);
        assert_eq!(resolve_language(None, None, &list(&["zh-TW", "sv-SE"])), Lang::En);
    }

    #[test]
    fn empty_inputs_give_english() {
        assert_eq!(resolve_language(None, None, &[]), Lang::En);
        assert_eq!(resolve_language(Some(""), Some(""), &list(&[""])), Lang::En);
    }

    #[test]
    fn language_list_and_codes() {
        let mut codes: Vec<&str> = Lang::ALL.iter().map(|lang| lang.code()).collect();
        codes.sort_unstable();
        let mut expected = ["it", "en", "es", "fr", "de", "pt-BR", "ru", "zh-Hans", "ja", "ko"];
        expected.sort_unstable();
        assert_eq!(codes, expected);
        for &lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        assert_eq!(Lang::from_code("xx"), None);
    }

    #[test]
    fn every_language_formats_every_function_without_leftover_braces() {
        let original = language();
        for &lang in Lang::ALL {
            set_language(lang);
            let outputs = [
                window_title(Some("Film")),
                audio_window_title("Title", Some("Artist")),
                audio_details(Some("Artist"), Some("Album")),
                field_of_view(75),
                heading(90),
                compass_help(90, 75),
                volume(79.6),
                seek_offset(5.0),
                seek_offset(-10.0),
                speed(1.25),
                speed_label(1.25),
                menu_shortcut("Label", "Ctrl+O"),
                resume(754.0),
                chapter(0, ""),
                chapter(0, "Intro"),
                chapter_tooltip("12:34", "Chapter"),
                remaining_time(61.0),
                accessibility_time("Elapsed", "1:01"),
                seek_step(5),
                volume_step(5),
                about_version_label("0.2.0"),
                about_component_detail("1.0", "MIT"),
                about_component_spoken("name", "1.0", "MIT"),
                shortcut_spoken("Ctrl+O", "Open file"),
                subtitle_track("Track"),
                aspect_ratio("16:9"),
                audio_track("Track"),
                updated_to("0.2.0"),
                track_label(Some("Title"), Some("eng"), 1),
                track_label(None, None, 4),
            ];
            for output in outputs {
                assert!(!output.is_empty(), "{lang:?}: empty output");
                assert!(!output.contains('{') && !output.contains('}'), "{lang:?}: leftover brace in {output:?}");
            }
        }
        set_language(original);
    }

    #[test]
    fn track_labels() {
        assert_eq!(track_label(None, Some("ita"), 1), "Italiano");
        assert_eq!(track_label(Some("Commento"), Some("eng"), 2), "Inglese (Commento)");
        assert_eq!(track_label(Some("Italiano"), Some("ita"), 2), "Italiano");
        assert_eq!(track_label(None, Some("xyz"), 3), "XYZ");
        assert_eq!(track_label(None, None, 4), "Traccia 4");
    }
}
