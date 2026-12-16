/// All interface text (Italian for now; a String Catalog replaces this later).
enum Strings {
    static let appName = "Lanterna"
    static let about = "Informazioni su Lanterna"
    static let hide = "Nascondi Lanterna"
    static let quit = "Esci da Lanterna"
    static let fileMenu = "File"
    static let open = "Apri…"
    static let close = "Chiudi"
    static let windowMenu = "Finestra"
    static let minimize = "Riduci a icona"
    static let zoom = "Ingrandisci"
    static let openPanelMessage = "Scegli un video da riprodurre"
    static let cannotOpen = "Impossibile aprire il file"

    // On-screen messages (OSD)
    static let muted = "Audio disattivato"
    static let unmuted = "Audio attivato"
    static let noSubtitles = "Nessun sottotitolo"
    static let subtitlesOff = "Sottotitoli: disattivati"
    static let lastFile = "Ultimo file della cartella"
    static let firstFile = "Primo file della cartella"
    static let subtitlesNone = "Disattivati"
    static func volume(_ percent: Double) -> String { "Volume \(Int(percent.rounded())) %" }
    static func resume(_ seconds: Double) -> String { "Ripresa da \(TimeFormat.clock(seconds))" }
    static func subtitleTrack(_ label: String) -> String { "Sottotitoli: \(label)" }

    // Accessibility names of the controls
    static let play = "Riproduci"
    static let pause = "Pausa"
    static let previousFile = "File precedente"
    static let nextFile = "File successivo"
    static let elapsed = "Tempo trascorso"
    static let total = "Durata"
    static let seek = "Posizione"
    static let mute = "Disattiva audio"
    static let unmute = "Riattiva audio"
    static let volumeName = "Volume"
    static let subtitles = "Sottotitoli"
    static let fullscreen = "Schermo intero"
    static let windowed = "Esci dallo schermo intero"

    /// Label of a track: its language name (with the title when it adds something), else the title,
    /// else "Traccia N".
    static func trackLabel(title: String?, lang: String?, id: Int64) -> String {
        let title = title.flatMap { $0.isEmpty ? nil : $0 }
        if let lang, !lang.isEmpty {
            let name = languageName(lang) ?? lang.uppercased()
            if let title, title.caseInsensitiveCompare(name) != .orderedSame, title.caseInsensitiveCompare(lang) != .orderedSame {
                return "\(name) (\(title))"
            }
            return name
        }
        return title ?? "Traccia \(id)"
    }

    /// Italian name of an ISO 639-1/639-2 language code, when known.
    static func languageName(_ code: String) -> String? {
        switch code.lowercased() {
        case "it", "ita": "Italiano"
        case "en", "eng": "Inglese"
        case "fr", "fre", "fra": "Francese"
        case "de", "ger", "deu": "Tedesco"
        case "es", "spa": "Spagnolo"
        case "pt", "por": "Portoghese"
        case "ja", "jpn": "Giapponese"
        case "zh", "chi", "zho": "Cinese"
        case "ru", "rus": "Russo"
        case "ko", "kor": "Coreano"
        case "nl", "dut", "nld": "Olandese"
        case "pl", "pol": "Polacco"
        case "sv", "swe": "Svedese"
        case "tr", "tur": "Turco"
        case "ar", "ara": "Arabo"
        case "hi", "hin": "Hindi"
        case "el", "gre", "ell": "Greco"
        case "cs", "cze", "ces": "Ceco"
        case "uk", "ukr": "Ucraino"
        case "ro", "rum", "ron": "Rumeno"
        default: nil
        }
    }
}
