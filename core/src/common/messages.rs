//! The interface texts that are assembled from values (times, speeds, counts, track and chapter labels,
//! sizes), written once for the three apps.
//!
//! The words stay in `shared/i18n`; the rule that turns values into a sentence lives here. An app passes a
//! [`Lookup`] that gives the text of a [`Word`] in the interface language, so the functions here carry no
//! language of their own: the decimal separator, the plural-free templates and the order of the parts all
//! come from the catalog of the language the lookup serves.

use super::text::{TemplateMode, format_template};
use super::time_format::{format_clock, format_clock_compact};
use crate::media::tracks::{TrackLabelParts, TrackLanguage, track_label_parts, track_language_key};

macro_rules! words {
    ($($variant:ident => $id:literal,)*) => {
        /// A text of the shared translation files that the functions of this module use.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Word { $($variant,)* }

        impl Word {
            /// Every word, in the order of the discriminants.
            pub const ALL: &'static [Word] = &[$(Word::$variant,)*];

            /// The key of the word in `shared/i18n`.
            pub const fn id(self) -> &'static str {
                match self { $(Word::$variant => $id,)* }
            }
        }
    };
}

words! {
    DecimalSeparator => "decimal_separator",
    Speed => "speed",
    SpeedLabel => "speed_label",
    SpeedNormal => "speed_normal",
    Volume => "volume",
    VolumeStep => "volume_step",
    SeekStep => "seek_step",
    SeekOffset => "seek_offset",
    SeekOffsetNegative => "seek_offset_negative",
    OsdSeekPercent => "osd_seek_percent",
    Chapter => "chapter",
    ChapterWithTitle => "chapter_with_title",
    AccTime => "acc_time",
    FieldOfView => "field_of_view",
    Heading => "heading",
    CompassHelp => "compass_help",
    ShortcutsSpoken => "shortcuts_spoken",
    SubtitleTrack => "subtitle_track",
    AudioTrack => "audio_track",
    AspectRatio => "aspect_ratio",
    TrackLabel => "track_label",
    TrackLabelWithTitle => "track_label_with_title",
    DelayMs => "delay_ms",
    Resume => "resume",
    RemainingTime => "remaining_time",
    AudioDetails => "audio_details",
    AudioWindowTitle => "audio_window_title",
    LangIt => "lang_it",
    LangEn => "lang_en",
    LangFr => "lang_fr",
    LangDe => "lang_de",
    LangEs => "lang_es",
    LangPt => "lang_pt",
    LangJa => "lang_ja",
    LangZh => "lang_zh",
    LangRu => "lang_ru",
    LangKo => "lang_ko",
    LangNl => "lang_nl",
    LangPl => "lang_pl",
    LangSv => "lang_sv",
    LangTr => "lang_tr",
    LangAr => "lang_ar",
    LangHi => "lang_hi",
    LangEl => "lang_el",
    LangCs => "lang_cs",
    LangUk => "lang_uk",
    LangRo => "lang_ro",
    TranslationCpuNoAvx2 => "translation_cpu_no_avx2",
    TranslationCpuFewProcessors => "translation_cpu_few_processors",
    TranslationCpuLittleRam => "translation_cpu_little_ram",
    TranslationCpuLowFreeRam => "translation_cpu_low_free_ram",
    TranslationTooSlowReason => "translation_too_slow_reason",
    TranslationNeedsGpu => "translation_needs_gpu",
    TranslationUnavailable => "translation_unavailable",
    TranslationCalibrationSlow => "translation_calibration_slow",
    TranslationComponentEngine => "translation_component_engine",
    TranslationComponentModelLight => "translation_component_model_light",
    TranslationComponentModelAccurate => "translation_component_model_accurate",
    TranslationConfirmDownload => "translation_confirm_download",
    TranslationConfirmDeleteOld => "translation_confirm_delete_old",
    SpeechDownloadItem => "speech_download_item",
    SpeechComponentEngine => "speech_component_engine",
    SpeechComponentModelAccurate => "speech_component_model_accurate",
    SpeechComponentModelFast => "speech_component_model_fast",
    SpeechConfirmDownload => "speech_confirm_download",
    TranscriptConfirmDownload => "transcript_confirm_download",
    TranscriptConfirmTranslation => "transcript_confirm_translation",
}

/// Gives the text of a [`Word`] in the interface language. An app builds it from its own tables.
pub type Lookup<'a> = &'a dyn Fn(Word) -> &'a str;

/// For each [`Word`] (by discriminant) its position in a catalog whose keys are `catalog_ids`: an app
/// computes it once, then reads its tables by position.
///
/// # Panics
/// When the catalog lacks a word: the apps' tests and build catch it before it ships.
pub fn word_positions(catalog_ids: &[&str]) -> Vec<usize> {
    Word::ALL
        .iter()
        .map(|word| {
            catalog_ids
                .iter()
                .position(|id| *id == word.id())
                .unwrap_or_else(|| panic!("the catalog has no text called {}", word.id()))
        })
        .collect()
}

fn fill(text: Lookup, word: Word, values: &[(&str, &str)]) -> String {
    format_template(text(word), values, TemplateMode::SinglePass)
}

/// `value` with at most two decimals, trailing zeros dropped, in the decimal separator of the language
/// (`0.75` or `0,75`).
pub fn decimal(text: Lookup, value: f64) -> String {
    let value = format!("{value:.2}");
    let value = value.trim_end_matches('0').trim_end_matches('.');
    value.replace('.', text(Word::DecimalSeparator))
}

/// A size in GB: whole when within 0.05 of a whole number, else one decimal, with the language's separator.
pub fn format_gib(text: Lookup, gib: f32) -> String {
    let raw = if (gib - gib.round()).abs() < 0.05 {
        format!("{}", gib.round() as u32)
    } else {
        format!("{gib:.1}")
    };
    raw.replace('.', text(Word::DecimalSeparator))
}

/// A duration in seconds: whole when within 0.05 of a whole number, else one decimal, with the language's separator.
pub fn format_secs(text: Lookup, secs: f64) -> String {
    let rounded = (secs * 10.0).round() / 10.0;
    let raw = if (rounded - rounded.round()).abs() < 0.05 {
        format!("{}", rounded.round() as u64)
    } else {
        format!("{rounded:.1}")
    };
    raw.replace('.', text(Word::DecimalSeparator))
}

/// `value` with exactly one decimal ("2.0", "31.5"), written with the language's decimal separator.
pub fn format_one_decimal(text: Lookup, value: f64) -> String {
    format!("{value:.1}").replace('.', text(Word::DecimalSeparator))
}

/// OSD text of the playback speed ("Speed 0.75×").
pub fn speed(text: Lookup, factor: f64) -> String {
    fill(text, Word::Speed, &[("value", &decimal(text, factor))])
}

/// Label of a speed in a menu: the word for normal at 1, else "0.75×".
pub fn speed_label(text: Lookup, factor: f64) -> String {
    if (factor - 1.0).abs() < 1e-9 {
        return text(Word::SpeedNormal).to_string();
    }
    fill(text, Word::SpeedLabel, &[("value", &decimal(text, factor))])
}

/// OSD text of the volume, rounded to a whole percent.
pub fn volume(text: Lookup, percent: f64) -> String {
    let value = percent.round() as i64;
    fill(text, Word::Volume, &[("value", &value.to_string())])
}

/// A value of the volume step row ("5 %").
pub fn volume_step(text: Lookup, percent: u32) -> String {
    fill(text, Word::VolumeStep, &[("value", &percent.to_string())])
}

/// A value of the seek step row and the slideshow interval row ("10 s").
pub fn seek_step(text: Lookup, seconds: u32) -> String {
    fill(text, Word::SeekStep, &[("value", &seconds.to_string())])
}

/// OSD text of a relative seek: "+5 s" or "−10 s", rounded to whole seconds.
pub fn seek_offset(text: Lookup, secs: f64) -> String {
    let value = secs.round() as i64;
    if value >= 0 {
        fill(text, Word::SeekOffset, &[("value", &value.to_string())])
    } else {
        fill(
            text,
            Word::SeekOffsetNegative,
            &[("value", &(-value).to_string())],
        )
    }
}

/// OSD text of a jump to a share of the file, with its time.
pub fn seek_percent(text: Lookup, percent: u8, time: &str) -> String {
    fill(
        text,
        Word::OsdSeekPercent,
        &[("percent", &percent.to_string()), ("time", time)],
    )
}

/// "Chapter 3" or "Chapter 3: Name"; `title` empty for a chapter without a meaningful name.
pub fn chapter(text: Lookup, index: usize, title: &str) -> String {
    let number = (index + 1).to_string();
    if title.is_empty() {
        fill(text, Word::Chapter, &[("number", &number)])
    } else {
        fill(
            text,
            Word::ChapterWithTitle,
            &[("number", &number), ("title", title)],
        )
    }
}

/// Accessible name of a time label: "Elapsed time: 01:23".
pub fn accessibility_time(text: Lookup, label: &str, time: &str) -> String {
    fill(text, Word::AccTime, &[("label", label), ("time", time)])
}

/// OSD text for the field of view of a 360 video.
pub fn field_of_view(text: Lookup, degrees: u32) -> String {
    fill(
        text,
        Word::FieldOfView,
        &[("degrees", &degrees.to_string())],
    )
}

/// Accessible value of the compass of a 360 video: where the view points.
pub fn heading(text: Lookup, degrees: u32) -> String {
    fill(text, Word::Heading, &[("degrees", &degrees.to_string())])
}

/// Help text of the compass: heading and field of view.
pub fn compass_help(text: Lookup, heading: u32, fov: u32) -> String {
    fill(
        text,
        Word::CompassHelp,
        &[("heading", &heading.to_string()), ("fov", &fov.to_string())],
    )
}

/// Spoken name of a shortcut line: the keys, then what they do.
pub fn shortcut_spoken(text: Lookup, keys: &str, description: &str) -> String {
    fill(
        text,
        Word::ShortcutsSpoken,
        &[("keys", keys), ("description", description)],
    )
}

/// OSD text of a subtitle track choice.
pub fn subtitle_track(text: Lookup, label: &str) -> String {
    fill(text, Word::SubtitleTrack, &[("label", label)])
}

/// OSD text of an audio track choice.
pub fn audio_track(text: Lookup, label: &str) -> String {
    fill(text, Word::AudioTrack, &[("label", label)])
}

/// OSD text of an aspect ratio choice.
pub fn aspect_ratio(text: Lookup, label: &str) -> String {
    fill(text, Word::AspectRatio, &[("label", label)])
}

/// A signed delay with the language's millisecond unit: "+100 ms", "−50 ms" (a real minus sign), "0 ms".
pub fn delay_ms(text: Lookup, ms: i64) -> String {
    let signed = match ms.cmp(&0) {
        std::cmp::Ordering::Less => format!("\u{2212}{}", ms.unsigned_abs()),
        std::cmp::Ordering::Equal => "0".to_string(),
        std::cmp::Ordering::Greater => format!("+{ms}"),
    };
    fill(text, Word::DelayMs, &[("value", &signed)])
}

/// "Resumed from 01:23": where playback picks up again.
pub fn resume(text: Lookup, secs: f64) -> String {
    fill(text, Word::Resume, &[("time", &format_clock(secs))])
}

/// The remaining time as the bar shows it: a minus sign, then `m:ss`.
pub fn remaining_time(text: Lookup, secs: f64) -> String {
    fill(
        text,
        Word::RemainingTime,
        &[("time", &format_clock_compact(secs))],
    )
}

/// The title of an audio file with its artist ("Title – Artist"); `None` without an artist, so the app
/// falls back to its own plain title.
pub fn audio_window_title(text: Lookup, title: &str, artist: Option<&str>) -> Option<String> {
    let artist = artist.map(str::trim).filter(|a| !a.is_empty())?;
    Some(fill(
        text,
        Word::AudioWindowTitle,
        &[("title", title), ("artist", artist)],
    ))
}

/// The line under the title of an audio file: "Artist · Album", or whichever of the two exists.
pub fn audio_details(text: Lookup, artist: Option<&str>, album: Option<&str>) -> String {
    let artist = artist.unwrap_or_default().trim();
    let album = album.unwrap_or_default().trim();
    match (artist, album) {
        ("", part) | (part, "") => part.to_string(),
        _ => fill(
            text,
            Word::AudioDetails,
            &[("artist", artist), ("album", album)],
        ),
    }
}

/// Name, in the interface language, of an ISO 639-1/639-2 language code, when known.
pub fn language_name<'a>(text: Lookup<'a>, code: &str) -> Option<&'a str> {
    let word = match track_language_key(code)? {
        TrackLanguage::Italian => Word::LangIt,
        TrackLanguage::English => Word::LangEn,
        TrackLanguage::French => Word::LangFr,
        TrackLanguage::German => Word::LangDe,
        TrackLanguage::Spanish => Word::LangEs,
        TrackLanguage::Portuguese => Word::LangPt,
        TrackLanguage::Japanese => Word::LangJa,
        TrackLanguage::Chinese => Word::LangZh,
        TrackLanguage::Russian => Word::LangRu,
        TrackLanguage::Korean => Word::LangKo,
        TrackLanguage::Dutch => Word::LangNl,
        TrackLanguage::Polish => Word::LangPl,
        TrackLanguage::Swedish => Word::LangSv,
        TrackLanguage::Turkish => Word::LangTr,
        TrackLanguage::Arabic => Word::LangAr,
        TrackLanguage::Hindi => Word::LangHi,
        TrackLanguage::Greek => Word::LangEl,
        TrackLanguage::Czech => Word::LangCs,
        TrackLanguage::Ukrainian => Word::LangUk,
        TrackLanguage::Romanian => Word::LangRo,
    };
    Some(text(word))
}

/// Label of a track for the OSD and the menus: its language name (with the title when it adds something),
/// else the title, else "Track N".
pub fn track_label(text: Lookup, title: Option<&str>, lang: Option<&str>, id: i64) -> String {
    match track_label_parts(
        title,
        lang,
        id,
        lang.and_then(|code| language_name(text, code)),
    ) {
        TrackLabelParts::NameWithTitle { name, title } => fill(
            text,
            Word::TrackLabelWithTitle,
            &[("name", &name), ("title", &title)],
        ),
        TrackLabelParts::Name(name) => name,
        TrackLabelParts::Title(title) => title,
        TrackLabelParts::Numbered(id) => fill(text, Word::TrackLabel, &[("id", &id.to_string())]),
    }
}

#[cfg(test)]
pub(crate) mod tests;
