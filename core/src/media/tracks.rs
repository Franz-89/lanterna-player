//! Pure audio / subtitle track choice.

use serde::{Deserialize, Serialize};

use crate::resume::{FilePrefs, SubtitleTrackChoice};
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
        if base == *iso1 || iso2.contains(&base) || names.contains(&t.as_str()) || names.contains(&base) {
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
    tracks.iter().find(|t| t.default).or_else(|| tracks.first()).copied()
}

/// Chooses the audio and subtitle track for a file.
pub fn choose_tracks(tracks: &[Track], prefs: &TrackPrefs) -> TrackChoice {
    choose_tracks_with_file_prefs(tracks, prefs, FilePrefs::default())
}

/// Manual choices win when their tracks are available. Automatic subtitles follow the actual
/// audio choice, and a remembered subtitle choice of Off suppresses even forced subtitles.
pub(crate) fn choose_tracks_with_file_prefs(tracks: &[Track], prefs: &TrackPrefs, file: FilePrefs) -> TrackChoice {
    let audio_tracks: Vec<&Track> = tracks.iter().filter(|t| t.kind == TrackKind::Audio).collect();
    let sub_tracks: Vec<&Track> = tracks.iter().filter(|t| t.kind == TrackKind::Subtitle).collect();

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
        Some(SubtitleTrackChoice::Track(id)) => {
            sub_tracks.iter().copied().find(|t| t.id == id).or_else(automatic_subtitle)
        }
        None => automatic_subtitle(),
    };
    TrackChoice { audio: audio.map(|t| t.id), subtitle: subtitle.map(|t| t.id) }
}

fn choose_auto_subtitle<'a>(subs: &[&'a Track], audio: Option<&Track>, prefs: &TrackPrefs) -> Option<&'a Track> {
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
    let in_lang: Vec<&Track> = subs.iter().filter(|s| track_matches(s, preferred)).copied().collect();
    in_lang.iter().find(|s| !s.forced).or_else(|| in_lang.first()).copied()
}

#[cfg(test)]
mod tests;
