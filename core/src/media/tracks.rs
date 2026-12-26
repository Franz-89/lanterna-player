//! Pure audio / subtitle track choice.

use serde::{Deserialize, Serialize};

use crate::library::resume::{FilePrefs, SubtitleTrackChoice};
pub use crate::settings::SubtitleMode;

/// Kind of a media track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
}

/// One track of a media file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: i64,
    pub kind: TrackKind,
    pub title: Option<String>,
    pub lang: Option<String>,
    pub codec: Option<String>,
    pub default: bool,
    pub forced: bool,
    pub external: bool,
    /// The video track is an attached cover image.
    #[serde(default)]
    pub albumart: bool,
    /// The video track is a still image stream.
    #[serde(default)]
    pub image: bool,
}

/// Preferences driving the choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackPrefs {
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub subtitle_mode: SubtitleMode,
}

/// Result of the choice: track ids (`None` = nothing / no subtitles).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackChoice {
    pub audio: Option<i64>,
    pub subtitle: Option<i64>,
}

/// (ISO 639-1, ISO 639-2 codes, English names).
const LANGUAGES: &[(&str, &[&str], &[&str])] = &[
    ("it", &["ita"], &["italian", "italiano"]),
    ("en", &["eng"], &["english"]),
    ("es", &["spa"], &["spanish", "espanol", "castilian"]),
    ("fr", &["fre", "fra"], &["french", "francais"]),
    ("de", &["ger", "deu"], &["german", "deutsch"]),
    ("pt", &["por"], &["portuguese", "portugues"]),
    ("ja", &["jpn"], &["japanese"]),
    ("zh", &["chi", "zho"], &["chinese"]),
    ("ru", &["rus"], &["russian"]),
    ("ko", &["kor"], &["korean"]),
    ("nl", &["dut", "nld"], &["dutch"]),
    ("sv", &["swe"], &["swedish"]),
    ("no", &["nor", "nob", "nno"], &["norwegian"]),
    ("da", &["dan"], &["danish"]),
    ("fi", &["fin"], &["finnish"]),
    ("pl", &["pol"], &["polish"]),
    ("cs", &["cze", "ces"], &["czech"]),
    ("tr", &["tur"], &["turkish"]),
    ("ar", &["ara"], &["arabic"]),
    ("hi", &["hin"], &["hindi"]),
    ("el", &["gre", "ell"], &["greek"]),
    ("he", &["heb"], &["hebrew"]),
    ("hu", &["hun"], &["hungarian"]),
    ("ro", &["rum", "ron"], &["romanian"]),
    ("uk", &["ukr"], &["ukrainian"]),
];

/// Canonical (ISO 639-1) form of a language tag, or the lowercase input when unknown.
fn canonical(tag: &str) -> String {
    let t = tag.trim().to_lowercase();
    // "pt-BR", "en_US": keep the language part.
    let base = t.split(['-', '_']).next().unwrap_or("");
    for (iso1, iso2, names) in LANGUAGES {
        if base == *iso1
            || iso2.contains(&base)
            || names.contains(&t.as_str())
            || names.contains(&base)
        {
            return (*iso1).to_string();
        }
    }
    t
}

/// ISO 639-1 form of a language tag (`ita`, `it-IT` → `it`), or the lowercase input when unknown.
pub fn canonical_language(tag: &str) -> String {
    canonical(tag)
}

/// True when both tags denote the same language (ISO 639-1/-2 and English names are equivalent).
pub fn lang_matches(a: &str, b: &str) -> bool {
    let (ca, cb) = (canonical(a), canonical(b));
    !ca.is_empty() && ca == cb
}

fn track_matches(track: &Track, lang: &str) -> bool {
    track.lang.as_deref().is_some_and(|l| lang_matches(l, lang))
}

fn best_by_language<'a>(tracks: &[&'a Track], langs: &[String]) -> Option<&'a Track> {
    for lang in langs {
        if let Some(t) = tracks.iter().find(|t| track_matches(t, lang)) {
            return Some(t);
        }
    }
    tracks
        .iter()
        .find(|t| t.default)
        .or_else(|| tracks.first())
        .copied()
}

/// Chooses the audio and subtitle track for a file.
pub fn choose_tracks(tracks: &[Track], prefs: &TrackPrefs) -> TrackChoice {
    choose_tracks_with_file_prefs(tracks, prefs, FilePrefs::default())
}

/// Manual choices win when their tracks are available. Automatic subtitles follow the actual
/// audio choice, and a remembered subtitle choice of Off suppresses even forced subtitles.
pub(crate) fn choose_tracks_with_file_prefs(
    tracks: &[Track],
    prefs: &TrackPrefs,
    file: FilePrefs,
) -> TrackChoice {
    let audio_tracks: Vec<&Track> = tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio)
        .collect();
    let sub_tracks: Vec<&Track> = tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Subtitle)
        .collect();

    let audio = audio_tracks
        .iter()
        .copied()
        .find(|t| Some(t.id) == file.audio_track)
        .or_else(|| best_by_language(&audio_tracks, &prefs.audio_languages));
    let automatic_subtitle = || match prefs.subtitle_mode {
        SubtitleMode::Off => None,
        SubtitleMode::Always => best_by_language(&sub_tracks, &prefs.subtitle_languages),
        SubtitleMode::Auto => choose_auto_subtitle(&sub_tracks, audio, prefs),
    };
    let subtitle = match file.subtitle_track {
        Some(SubtitleTrackChoice::Off) => None,
        Some(SubtitleTrackChoice::Track(id)) => sub_tracks
            .iter()
            .copied()
            .find(|t| t.id == id)
            .or_else(automatic_subtitle),
        None => automatic_subtitle(),
    };
    TrackChoice {
        audio: audio.map(|t| t.id),
        subtitle: subtitle.map(|t| t.id),
    }
}

fn choose_auto_subtitle<'a>(
    subs: &[&'a Track],
    audio: Option<&Track>,
    prefs: &TrackPrefs,
) -> Option<&'a Track> {
    let audio_lang = audio.and_then(|a| a.lang.as_deref());
    if let Some(al) = audio_lang
        && let Some(forced) = subs.iter().find(|s| s.forced && track_matches(s, al))
    {
        return Some(forced);
    }
    let preferred = prefs.subtitle_languages.first()?;
    if audio_lang.is_some_and(|al| lang_matches(al, preferred)) {
        return None;
    }
    let in_lang: Vec<&Track> = subs
        .iter()
        .filter(|s| track_matches(s, preferred))
        .copied()
        .collect();
    in_lang
        .iter()
        .find(|s| !s.forced)
        .or_else(|| in_lang.first())
        .copied()
}

/// A language the apps have an interface name for (the ones shown in track labels and settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackLanguage {
    Italian,
    English,
    French,
    German,
    Spanish,
    Portuguese,
    Japanese,
    Chinese,
    Russian,
    Korean,
    Dutch,
    Polish,
    Swedish,
    Turkish,
    Arabic,
    Hindi,
    Greek,
    Czech,
    Ukrainian,
    Romanian,
}

/// The ISO 639-1 and ISO 639-2 codes (bibliographic and terminologic) of every [`TrackLanguage`].
const TRACK_LANGUAGE_CODES: &[(TrackLanguage, &[&str])] = &[
    (TrackLanguage::Italian, &["it", "ita"]),
    (TrackLanguage::English, &["en", "eng"]),
    (TrackLanguage::French, &["fr", "fre", "fra"]),
    (TrackLanguage::German, &["de", "ger", "deu"]),
    (TrackLanguage::Spanish, &["es", "spa"]),
    (TrackLanguage::Portuguese, &["pt", "por"]),
    (TrackLanguage::Japanese, &["ja", "jpn"]),
    (TrackLanguage::Chinese, &["zh", "chi", "zho"]),
    (TrackLanguage::Russian, &["ru", "rus"]),
    (TrackLanguage::Korean, &["ko", "kor"]),
    (TrackLanguage::Dutch, &["nl", "dut", "nld"]),
    (TrackLanguage::Polish, &["pl", "pol"]),
    (TrackLanguage::Swedish, &["sv", "swe"]),
    (TrackLanguage::Turkish, &["tr", "tur"]),
    (TrackLanguage::Arabic, &["ar", "ara"]),
    (TrackLanguage::Hindi, &["hi", "hin"]),
    (TrackLanguage::Greek, &["el", "gre", "ell"]),
    (TrackLanguage::Czech, &["cs", "cze", "ces"]),
    (TrackLanguage::Ukrainian, &["uk", "ukr"]),
    (TrackLanguage::Romanian, &["ro", "rum", "ron"]),
];

/// The language a two- or three-letter code names (ASCII case ignored), when the apps have a name for it.
/// Unlike [`canonical_language`] it takes only these exact codes: no region (`pt-BR`) and no English names.
pub fn track_language_key(code: &str) -> Option<TrackLanguage> {
    let code = code.to_ascii_lowercase();
    TRACK_LANGUAGE_CODES
        .iter()
        .find(|(_, codes)| codes.contains(&code.as_str()))
        .map(|(language, _)| *language)
}

/// What a track label is made of; the app puts the words in its interface language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackLabelParts {
    /// The language name, followed by the title that adds something to it.
    NameWithTitle { name: String, title: String },
    /// The language name alone.
    Name(String),
    /// The track has no language: its title.
    Title(String),
    /// The track has neither: "Track N".
    Numbered(i64),
}

/// Parts of the label of a track. `language_name` is the interface name of `language` when the app knows
/// it (see [`track_language_key`]); otherwise the code in capitals stands in. A title that only repeats the
/// name or the code (ASCII case ignored) is left out. An empty title or language counts as absent.
pub fn track_label_parts(
    title: Option<&str>,
    language: Option<&str>,
    id: i64,
    language_name: Option<&str>,
) -> TrackLabelParts {
    let title = title.filter(|t| !t.is_empty());
    let language = language.filter(|l| !l.is_empty());
    if let Some(code) = language {
        let name = language_name.map_or_else(|| code.to_uppercase(), str::to_string);
        return match title {
            Some(t) if !t.eq_ignore_ascii_case(&name) && !t.eq_ignore_ascii_case(code) => {
                TrackLabelParts::NameWithTitle {
                    name,
                    title: t.to_string(),
                }
            }
            _ => TrackLabelParts::Name(name),
        };
    }
    match title {
        Some(t) => TrackLabelParts::Title(t.to_string()),
        None => TrackLabelParts::Numbered(id),
    }
}

/// Languages offered for the preferred audio and subtitle languages, with their ISO 639-1 codes.
pub const PREFERRED_LANGUAGES: [&str; 10] =
    ["it", "en", "fr", "de", "es", "pt", "ja", "ko", "zh", "ru"];

/// How many languages a preference keeps: the chosen one and up to two fall-backs.
const PREFERRED_LANGUAGES_KEPT: usize = 3;

/// The choices of a preferred-language row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageOptions {
    /// The language codes in display order: a current language that is not offered comes first (in
    /// lowercase), then [`PREFERRED_LANGUAGES`]. The app adds its "no preference" option after them.
    pub codes: Vec<String>,
    /// The option that matches the current language: its index in `codes`, or `codes.len()` (the "no
    /// preference" option) when there is no current language.
    pub selected: usize,
}

/// Choices of a preferred-language row and the one matching `current` (the first preferred language).
pub fn preferred_language_options(current: Option<&str>) -> LanguageOptions {
    let mut codes: Vec<String> = PREFERRED_LANGUAGES
        .iter()
        .map(|c| (*c).to_string())
        .collect();
    let Some(code) = current
        .map(str::to_ascii_lowercase)
        .filter(|c| !c.is_empty())
    else {
        return LanguageOptions {
            selected: codes.len(),
            codes,
        };
    };
    if let Some(i) = PREFERRED_LANGUAGES.iter().position(|c| *c == code) {
        return LanguageOptions { codes, selected: i };
    }
    codes.insert(0, code);
    LanguageOptions { codes, selected: 0 }
}

/// Preferred-language list after choosing option `index` of a row built by [`preferred_language_options`]
/// for `list`: the choice goes first, the other entries stay as fall-backs (at most three in all). The
/// "no preference" option keeps nothing of the choice but the fall-backs.
pub fn apply_preferred_language(list: &[String], index: usize) -> Vec<String> {
    let first = list.first().map(String::as_str);
    let unknown_first = first.is_some_and(|c| !PREFERRED_LANGUAGES.contains(&c));
    let offset = usize::from(unknown_first);
    let mut out: Vec<String> = Vec::new();
    if index >= offset && index - offset < PREFERRED_LANGUAGES.len() {
        out.push(PREFERRED_LANGUAGES[index - offset].to_string());
    } else if index < offset {
        out.extend(first.map(str::to_string));
    }
    for l in list {
        if !out.contains(l)
            && out.len() < PREFERRED_LANGUAGES_KEPT
            && index != offset + PREFERRED_LANGUAGES.len()
        {
            out.push(l.clone());
        }
    }
    out
}

/// The track to select after `current` when cycling through `ids` (in track order). A `current` that is
/// not selected, or no longer in the list, starts at the first track. After the last track the cycle goes
/// to `None` (no track, subtitles off) when `allow_off`, else back to the first. `None` for an empty list.
pub fn next_track_id(ids: &[i64], current: Option<i64>, allow_off: bool) -> Option<i64> {
    let first = *ids.first()?;
    let Some(index) = current.and_then(|id| ids.iter().position(|t| *t == id)) else {
        return Some(first);
    };
    match ids.get(index + 1) {
        Some(next) => Some(*next),
        None if allow_off => None,
        None => Some(first),
    }
}

/// The `(primary, secondary)` subtitle track ids to show when the subtitles are toggled: both off when
/// either is showing (or `ids` is empty). Otherwise the primary shown last when `ids` still has it, else
/// the first track that is not the second one; the second comes back when it is still there and is not
/// the primary.
pub fn pick_toggle_subtitles(
    ids: &[i64],
    current_primary: Option<i64>,
    current_secondary: Option<i64>,
    last_primary: Option<i64>,
    last_secondary: Option<i64>,
) -> (Option<i64>, Option<i64>) {
    if current_primary.is_some() || current_secondary.is_some() || ids.is_empty() {
        return (None, None);
    }
    let remembered_primary = last_primary.filter(|id| ids.contains(id));
    let secondary = last_secondary.filter(|id| ids.contains(id) && Some(*id) != remembered_primary);
    let primary = remembered_primary.or_else(|| {
        ids.iter()
            .copied()
            .find(|id| Some(*id) != secondary)
            .or_else(|| ids.first().copied())
    });
    let secondary = secondary.filter(|id| Some(*id) != primary);
    (primary, secondary)
}

pub(crate) mod pcm;
#[cfg(feature = "subtitle-sync")]
pub mod sync;
#[cfg(test)]
mod tests;
