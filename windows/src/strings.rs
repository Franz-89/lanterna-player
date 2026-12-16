//! All interface text, in Italian. An i18n step will replace this module with a table lookup.

use crate::util::fmt_time;

pub const APP_NAME: &str = "Lanterna";
pub const EMPTY_HINT: &str = "Trascina qui un video o premi Ctrl+O";
pub const OPEN_FILE: &str = "Apri file";
pub const OPEN_DIALOG_TITLE: &str = "Apri video";
pub const VIDEO_FILES: &str = "File video";
pub const ALL_FILES: &str = "Tutti i file";
pub const ERROR_OPEN: &str = "Impossibile aprire il file";
pub const ERROR_ENGINE: &str = "Impossibile avviare il motore video";
pub const MUTED: &str = "Audio disattivato";
pub const UNMUTED: &str = "Audio attivato";
pub const SCREENSHOT_SAVED: &str = "Schermata salvata";
pub const SCREENSHOT_FAILED: &str = "Impossibile salvare la schermata";
pub const NO_SUBTITLES: &str = "Nessun sottotitolo";
pub const NO_AUDIO_TRACKS: &str = "Nessuna traccia audio";
pub const SUBTITLES_OFF: &str = "Sottotitoli: disattivati";
pub const FRAME_FORWARD: &str = "Fotogramma successivo";
pub const FRAME_BACK: &str = "Fotogramma precedente";
pub const LAST_FILE: &str = "Ultimo file della cartella";
pub const FIRST_FILE: &str = "Primo file della cartella";

/// "Titolo — Lanterna", or just "Lanterna" without a title.
pub fn window_title(title: Option<&str>) -> String {
    match title {
        Some(t) if !t.is_empty() => format!("{t} \u{2014} {APP_NAME}"),
        _ => APP_NAME.to_string(),
    }
}

pub fn volume(percent: f64) -> String {
    format!("Volume {} %", percent.round() as i64)
}

pub fn seek_offset(secs: f64) -> String {
    let s = secs.round() as i64;
    if s >= 0 { format!("+{s} s") } else { format!("\u{2212}{} s", -s) }
}

pub fn speed(factor: f64) -> String {
    let mut text = format!("{factor:.2}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    format!("Velocit\u{e0} {}\u{d7}", text.replace('.', ","))
}

pub fn resume(secs: f64) -> String {
    format!("Ripresa da {}", fmt_time(secs))
}

pub fn chapter(index: usize, title: &str) -> String {
    if title.is_empty() { format!("Capitolo {}", index + 1) } else { format!("Capitolo {}: {title}", index + 1) }
}

pub fn subtitle_track(label: &str) -> String {
    format!("Sottotitoli: {label}")
}

pub fn audio_track(label: &str) -> String {
    format!("Audio: {label}")
}

/// Italian name of an ISO 639-1/639-2 language code, when known.
pub fn language_name(code: &str) -> Option<&'static str> {
    Some(match code.to_ascii_lowercase().as_str() {
        "it" | "ita" => "Italiano",
        "en" | "eng" => "Inglese",
        "fr" | "fre" | "fra" => "Francese",
        "de" | "ger" | "deu" => "Tedesco",
        "es" | "spa" => "Spagnolo",
        "pt" | "por" => "Portoghese",
        "ja" | "jpn" => "Giapponese",
        "zh" | "chi" | "zho" => "Cinese",
        "ru" | "rus" => "Russo",
        "ko" | "kor" => "Coreano",
        "nl" | "dut" | "nld" => "Olandese",
        "pl" | "pol" => "Polacco",
        "sv" | "swe" => "Svedese",
        "tr" | "tur" => "Turco",
        "ar" | "ara" => "Arabo",
        "hi" | "hin" => "Hindi",
        "el" | "gre" | "ell" => "Greco",
        "cs" | "cze" | "ces" => "Ceco",
        "uk" | "ukr" => "Ucraino",
        "ro" | "rum" | "ron" => "Rumeno",
        _ => return None,
    })
}

/// Label of a track for the OSD: its title, else the language name, else `Traccia N`.
pub fn track_label(title: Option<&str>, lang: Option<&str>, id: i64) -> String {
    if let Some(l) = lang {
        let name = language_name(l).map_or_else(|| l.to_uppercase(), str::to_string);
        return match title {
            Some(t) if !t.eq_ignore_ascii_case(&name) && !t.eq_ignore_ascii_case(l) => format!("{name} ({t})"),
            _ => name,
        };
    }
    match title {
        Some(t) => t.to_string(),
        None => format!("Traccia {id}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_and_numbers() {
        assert_eq!(window_title(None), "Lanterna");
        assert_eq!(window_title(Some("Film")), "Film \u{2014} Lanterna");
        assert_eq!(volume(79.6), "Volume 80 %");
        assert_eq!(seek_offset(5.0), "+5 s");
        assert_eq!(seek_offset(-10.0), "\u{2212}10 s");
        assert_eq!(speed(1.25), "Velocit\u{e0} 1,25\u{d7}");
        assert_eq!(speed(1.0), "Velocit\u{e0} 1\u{d7}");
        assert_eq!(speed(0.5), "Velocit\u{e0} 0,5\u{d7}");
        assert_eq!(resume(754.0), "Ripresa da 12:34");
        assert_eq!(chapter(2, ""), "Capitolo 3");
        assert_eq!(chapter(0, "Intro"), "Capitolo 1: Intro");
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
