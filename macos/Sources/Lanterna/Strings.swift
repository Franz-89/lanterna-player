import Foundation

/// All interface text (Italian for now; a String Catalog replaces this later).
enum Strings {
    static let appName = "Lanterna"
    static let menu360 = "Video a 360°"
    static let projectionAuto = "Automatico"
    static let projectionOn = "Attivo"
    static let projectionOn180 = "Attivo (180°)"
    static let projectionOff = "Disattivato"
    static let resetView = "Ripristina vista"
    static let osd360On = "Video a 360°"
    static let osd360Off = "Video normale"
    static let osd360Unsupported = "Proiezione a 360° non supportata"
    static func fieldOfView(_ degrees: Int) -> String { "Campo visivo \(degrees)°" }
    /// What the compass reports to VoiceOver as its value.
    static func compassValue(heading: Int, fov: Int) -> String { "Direzione \(heading)°, campo visivo \(fov)°" }
    static let about = "Informazioni su Lanterna"
    static let settings = "Impostazioni…"
    static let settingsTitle = "Impostazioni"
    static let settingsClose = "Chiudi impostazioni"
    static let settingAudioLanguage = "Lingua audio preferita"
    static let settingSubtitleLanguage = "Lingua sottotitoli preferita"
    static let settingSubtitleMode = "Sottotitoli"
    static let settingRemember = "Ricorda la posizione"
    static let settingRememberHint = "Riprende da dove eri rimasto"
    static let settingHwdec = "Decodifica hardware"
    static let settingHwdecHint = "Usa la GPU quando disponibile"
    static let settingWindowSize = "Dimensione finestra"
    static let settingWindowSizeHint = "Dimensione della finestra quando apri un video"
    static let windowSizeHalf = "Metà"
    static let windowSizeOriginal = "Originale"
    static let windowSizeDouble = "Doppia"
    static let windowSizeCustom = "Personalizzata"
    static let settingSeekStep = "Salto con le frecce"
    static let settingVolumeStep = "Passo del volume"
    static let aboutClose = "Chiudi informazioni"
    static let aboutVersion = "Versione"
    static let aboutTagline = "Lettore video basato su mpv e FFmpeg."
    static let aboutComponents = "Componenti di terze parti"
    static let aboutNoLicences = "Licenze non disponibili"
    static let aboutOpenLicences = "Apri le licenze"
    static let aboutOpenNotices = "Note sulle terze parti"
    static let settingsFootnote = "Solo la lingua audio cambia dal prossimo video."
    static let noLanguage = "Nessuna"
    static let modeAuto = "Automatico"
    static let modeAlways = "Sempre"
    static let modeNever = "Mai"
    static let settingOn = "Sì"
    static let settingOff = "No"
    static let previousValue = "Valore precedente"
    static let nextValue = "Valore successivo"
    static let hide = "Nascondi Lanterna"
    static let hideOthers = "Nascondi altre"
    static let showAll = "Mostra tutte"
    static let playbackMenu = "Riproduzione"
    static let audioMenu = "Audio"
    static let audioTracks = "Traccia audio"
    static let subtitlesMenu = "Sottotitoli"
    static let videoMenu = "Video"
    static let helpMenu = "Aiuto"
    static let bringAllToFront = "Porta tutto in primo piano"
    static let nextChapter = "Capitolo successivo"
    static let previousChapter = "Capitolo precedente"
    static let speedUp = "Aumenta velocità"
    static let speedDown = "Riduci velocità"
    static let speedNormal = "Velocità normale"
    static let volumeUp = "Alza il volume"
    static let volumeDown = "Abbassa il volume"
    static let muteItem = "Muto"
    static let speedMenu = "Velocità"
    static let speedNormalLabel = "Normale"
    static let aspectMenu = "Rapporto d’aspetto"
    static let aspectAuto = "Automatico"
    static func aspectRatio(_ label: String) -> String { "Rapporto d’aspetto: \(label)" }
    static let noTracks = "Nessuna traccia"
    static let alwaysOnTop = "Sempre in primo piano"
    static let pictureInPicture = "Picture-in-Picture"
    static let pipRestore = "Torna alla finestra"
    static let pipClose = "Chiudi"
    static let openRecent = "Apri recenti"
    static let clearRecents = "Cancella menu"
    static let loadSubtitles = "Carica sottotitoli…"
    static let loadSubtitlesMessage = "Scegli un file di sottotitoli"
    static let subtitlesLoaded = "Sottotitoli caricati"
    static let subtitlesFailed = "Impossibile caricare i sottotitoli"
    static let screenshot = "Istantanea"
    static let screenshotSaved = "Schermata salvata"
    static let screenshotFailed = "Impossibile salvare la schermata"
    static func seekForward(_ secs: Int) -> String { "Avanti di \(secs) s" }
    static func seekBack(_ secs: Int) -> String { "Indietro di \(secs) s" }
    static func seekOffset(_ secs: Double) -> String { "\(secs < 0 ? "−" : "+")\(Int(abs(secs).rounded())) s" }
    static func speed(_ value: Double) -> String { "Velocità \(value.formatted(.number.precision(.fractionLength(0...2)).locale(Locale(identifier: "it_IT"))))×" }
    static func audioTrack(_ label: String) -> String { "Audio: \(label)" }
    static let quit = "Esci da Lanterna"
    static let fileMenu = "File"
    static let open = "Apri…"
    static let close = "Chiudi"
    static let windowMenu = "Finestra"
    static let minimize = "Riduci a icona"
    static let zoom = "Ingrandisci"
    static let openPanelMessage = "Scegli un file da riprodurre"
    /// The open panel's file type menu.
    static let openFilterLabel = "Formato:"
    static let mediaFiles = "Tutti i file multimediali"
    static let videoFiles = "Video"
    static let audioFiles = "Audio"
    static let allFiles = "Tutti i file"
    static let cannotOpen = "Impossibile aprire il file"
    static let openFile = "Apri file"
    static let emptyHint = "Trascina qui un video o premi ⌘O"

    // On-screen messages (OSD)
    static let muted = "Audio disattivato"
    static let unmuted = "Audio attivato"
    static let noSubtitles = "Nessun sottotitolo"
    static let subtitlesOff = "Sottotitoli: disattivati"
    static let noAudioTracks = "Nessuna traccia audio"
    static let frameForward = "Fotogramma successivo"
    static let frameBack = "Fotogramma precedente"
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
    static let remaining = "Tempo rimanente"
    static let subtitlesActive = "attivi"
    static let subtitlesInactive = "disattivati"
    static let videoArea = "Video"
    /// Spoken value of the seek bar: "1:23 di 4:56".
    static func seekValue(position: Double, duration: Double) -> String {
        "\(TimeFormat.clock(position)) di \(TimeFormat.clock(duration))"
    }
    static func percent(_ value: Double) -> String { "\(Int(value.rounded())) per cento" }
    static func videoArea(title: String) -> String { title.isEmpty ? videoArea : "\(videoArea): \(title)" }

    /// The window title of an audio file: "Titolo – Artista", or just the title without an artist.
    static func audioWindowTitle(title: String, artist: String?) -> String {
        guard let artist = artist?.trimmingCharacters(in: .whitespaces), !artist.isEmpty else { return title }
        return "\(title) – \(artist)"
    }

    /// The line under the title of an audio file: "Artista · Album", or whichever of the two exists.
    static func audioDetails(artist: String?, album: String?) -> String {
        let artist = artist?.trimmingCharacters(in: .whitespaces) ?? ""
        let album = album?.trimmingCharacters(in: .whitespaces) ?? ""
        if artist.isEmpty || album.isEmpty { return artist + album }
        return "\(artist) · \(album)"
    }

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
