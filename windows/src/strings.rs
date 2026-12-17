//! All interface text, in Italian. An i18n step will replace this module with a table lookup.

use crate::util::fmt_time;

pub const APP_NAME: &str = "Lanterna";
pub const EMPTY_HINT: &str = "Trascina qui un video o premi Ctrl+O";
pub const OPEN_FILE: &str = "Apri file";
pub const OPEN_DIALOG_TITLE: &str = "Apri file";
pub const MEDIA_FILES: &str = "Tutti i file multimediali";
pub const VIDEO_FILES: &str = "Video";
pub const AUDIO_FILES: &str = "Audio";
pub const ALL_FILES: &str = "Tutti i file";
pub const ERROR_OPEN: &str = "Impossibile aprire il file";
pub const ERROR_ENGINE: &str = "Impossibile avviare il motore video";
pub const MUTED: &str = "Audio disattivato";
pub const UNMUTED: &str = "Audio attivato";
pub const SCREENSHOT_SAVED: &str = "Schermata salvata";
pub const SCREENSHOT_FAILED: &str = "Impossibile salvare la schermata";
pub const MENU_SCREENSHOT: &str = "Salva schermata";
pub const NO_SUBTITLES: &str = "Nessun sottotitolo";
pub const NO_AUDIO_TRACKS: &str = "Nessuna traccia audio";
pub const SUBTITLES_OFF: &str = "Sottotitoli: disattivati";
pub const FRAME_FORWARD: &str = "Fotogramma successivo";
pub const FRAME_BACK: &str = "Fotogramma precedente";
pub const LAST_FILE: &str = "Ultimo file della cartella";
pub const FIRST_FILE: &str = "Primo file della cartella";

// Context menu
pub const MENU_AUDIO: &str = "Traccia audio";
pub const MENU_SUBTITLES: &str = "Sottotitoli";
pub const MENU_SPEED: &str = "Velocit\u{e0}";
pub const MENU_ASPECT: &str = "Rapporto d\u{2019}aspetto";
pub const MENU_360: &str = "Video a 360\u{b0}";
pub const PROJECTION_AUTO: &str = "Automatico";
pub const PROJECTION_ON: &str = "Attivo";
pub const PROJECTION_ON_180: &str = "Attivo (180\u{b0})";
pub const PROJECTION_OFF: &str = "Disattivato";
pub const RESET_VIEW: &str = "Ripristina vista";
pub const OSD_360_ON: &str = "Video a 360\u{b0}";
pub const OSD_360_OFF: &str = "Video normale";
pub const OSD_360_UNSUPPORTED: &str = "Proiezione a 360\u{b0} non supportata";
pub const MENU_NO_TRACKS: &str = "Nessuna traccia";
pub const SUBTITLES_NONE: &str = "Disattivati";
pub const LOAD_SUBTITLES: &str = "Carica sottotitoli\u{2026}";
pub const SPEED_NORMAL: &str = "Normale";
pub const ASPECT_AUTO: &str = "Automatico";
pub const ALWAYS_ON_TOP: &str = "Sempre in primo piano";
pub const PICTURE_IN_PICTURE: &str = "Picture-in-Picture";
pub const MENU_OPEN_FILE: &str = "Apri file\u{2026}";
pub const MENU_SETTINGS: &str = "Impostazioni\u{2026}";
pub const MENU_ABOUT: &str = "Informazioni su Lanterna";
pub const SUBTITLE_FILES: &str = "File di sottotitoli";
pub const LOAD_SUBTITLES_TITLE: &str = "Carica sottotitoli";
pub const SUBTITLES_LOADED: &str = "Sottotitoli caricati";
pub const SUBTITLES_FAILED: &str = "Impossibile caricare i sottotitoli";

// Settings panel
pub const SETTINGS_TITLE: &str = "Impostazioni";
pub const SETTINGS_CLOSE: &str = "Chiudi impostazioni";
pub const SETTING_AUDIO_LANGUAGE: &str = "Lingua audio preferita";
pub const SETTING_SUBTITLE_LANGUAGE: &str = "Lingua sottotitoli preferita";
pub const SETTING_SUBTITLE_MODE: &str = "Sottotitoli";
pub const SETTING_REMEMBER: &str = "Ricorda la posizione";
pub const SETTING_REMEMBER_HINT: &str = "Riprende da dove eri rimasto";
pub const SETTING_HWDEC: &str = "Decodifica hardware";
pub const SETTING_HWDEC_HINT: &str = "Usa la GPU quando disponibile";
pub const SETTING_WINDOW_SIZE: &str = "Dimensione finestra";
pub const SETTING_WINDOW_SIZE_HINT: &str = "Dimensione della finestra quando apri un video";
pub const WINDOW_SIZE_HALF: &str = "Met\u{e0}";
pub const WINDOW_SIZE_ORIGINAL: &str = "Originale";
pub const WINDOW_SIZE_DOUBLE: &str = "Doppia";
pub const WINDOW_SIZE_CUSTOM: &str = "Personalizzata";
pub const SETTING_SEEK_STEP: &str = "Salto con le frecce";
pub const SETTING_VOLUME_STEP: &str = "Passo del volume";
pub const SETTING_AUTO_UPDATE: &str = "Aggiornamenti automatici";
pub const SETTING_AUTO_UPDATE_HINT: &str = "Scarica e installa alla chiusura";
pub const SETTINGS_FOOTNOTE: &str = "Solo la lingua audio cambia dal prossimo video.";
pub const NO_LANGUAGE: &str = "Nessuna";
pub const MODE_AUTO: &str = "Automatico";
pub const MODE_ALWAYS: &str = "Sempre";
pub const MODE_NEVER: &str = "Mai";

// About panel
pub const ABOUT_CLOSE: &str = "Chiudi informazioni";
pub const ABOUT_VERSION: &str = "Versione";
pub const ABOUT_TAGLINE: &str = "Lettore video basato su mpv e FFmpeg.";
pub const ABOUT_COMPONENTS: &str = "Componenti di terze parti";
pub const ABOUT_NO_LICENSES: &str = "Licenze non disponibili";
pub const ABOUT_OPEN_LICENSES: &str = "Apri le licenze";
pub const ABOUT_OPEN_NOTICES: &str = "Note sulle terze parti";

// Picture-in-Picture and accessibility names
pub const PIP_RESTORE: &str = "Torna alla finestra";
pub const PIP_CLOSE: &str = "Chiudi";
pub const ACC_PLAY: &str = "Riproduci";
pub const ACC_PAUSE: &str = "Pausa";
pub const ACC_PREVIOUS: &str = "File precedente";
pub const ACC_NEXT: &str = "File successivo";
pub const ACC_ELAPSED: &str = "Tempo trascorso";
pub const ACC_TOTAL: &str = "Durata";
pub const ACC_SEEK: &str = "Posizione";
pub const ACC_MUTE: &str = "Disattiva audio";
pub const ACC_UNMUTE: &str = "Riattiva audio";
pub const ACC_VOLUME: &str = "Volume";
pub const ACC_SUBTITLES: &str = "Sottotitoli";
pub const ACC_FULLSCREEN: &str = "Schermo intero";
pub const ACC_WINDOWED: &str = "Esci dallo schermo intero";

/// "Titolo — Lanterna", or just "Lanterna" without a title.
pub fn window_title(title: Option<&str>) -> String {
    match title {
        Some(t) if !t.is_empty() => format!("{t} \u{2014} {APP_NAME}"),
        _ => APP_NAME.to_string(),
    }
}

pub fn audio_window_title(title: &str, artist: Option<&str>) -> String {
    match artist.map(str::trim).filter(|a| !a.is_empty()) {
        Some(artist) => format!("{title} \u{2013} {artist}"),
        None => window_title(Some(title)),
    }
}

pub fn audio_details(artist: Option<&str>, album: Option<&str>) -> String {
    let artist = artist.unwrap_or_default().trim();
    let album = album.unwrap_or_default().trim();
    match (artist, album) {
        ("", part) | (part, "") => part.to_string(),
        _ => format!("{artist} \u{b7} {album}"),
    }
}

/// OSD text for the field of view of a 360 video.
pub fn field_of_view(degrees: u32) -> String {
    format!("Campo visivo {degrees}\u{b0}")
}

/// Accessibility value of the compass: where the view points.
pub fn heading(degrees: u32) -> String {
    format!("Direzione {degrees}\u{b0}")
}

/// Help text of the compass: heading and field of view.
pub fn compass_help(heading: u32, fov: u32) -> String {
    format!("Direzione {heading}\u{b0}, campo visivo {fov}\u{b0}")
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

pub fn aspect_ratio(label: &str) -> String {
    format!("Rapporto d\u{2019}aspetto: {label}")
}

pub fn audio_track(label: &str) -> String {
    format!("Audio: {label}")
}

/// OSD notice shown on the first launch after an update.
pub fn updated_to(version: &str) -> String {
    format!("Aggiornato alla {version}")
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
    fn track_labels() {
        assert_eq!(track_label(None, Some("ita"), 1), "Italiano");
        assert_eq!(track_label(Some("Commento"), Some("eng"), 2), "Inglese (Commento)");
        assert_eq!(track_label(Some("Italiano"), Some("ita"), 2), "Italiano");
        assert_eq!(track_label(None, Some("xyz"), 3), "XYZ");
        assert_eq!(track_label(None, None, 4), "Traccia 4");
    }
}
