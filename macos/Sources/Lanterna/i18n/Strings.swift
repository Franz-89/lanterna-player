import Foundation

/// All interface text, in the active interface language. The texts live in `shared/i18n/<lang>.toml` (shared
/// with the Windows app) and `macos/i18n/<lang>.toml` (Mac-only texts and Mac versions of shared ones); the build
/// turns them into the static tables of `Generated/StringTables.swift` (`tools/gen-strings.py`). Members read the
/// active language each time, so a language change shows at once wherever the text is asked for again.
enum Strings {
    /// The interface language: Italian until `InterfaceLanguage` picks one at launch, then whatever the user
    /// chooses. Written on the main thread only.
    private(set) static var language: Lang = .it

    static func setLanguage(_ lang: Lang) { language = lang }

    static func text(_ key: Key) -> String { text(key, in: language) }

    static func text(_ key: Key, in lang: Lang) -> String { StringTables.all[lang.rawValue][key.rawValue] }

    /// The text of `key` with every `{name}` replaced by its value.
    static func format(_ key: Key, _ values: [String: String]) -> String {
        var rest = Substring(text(key))
        var out = ""
        while let open = rest.firstIndex(of: "{"), let close = rest[open...].firstIndex(of: "}") {
            out += rest[..<open]
            let name = String(rest[rest.index(after: open)..<close])
            out += values[name] ?? "{\(name)}"
            rest = rest[rest.index(after: close)...]
        }
        return out + rest
    }

    /// A decimal number with at most two decimals, with the decimal separator of the interface language.
    static func decimal(_ value: Double) -> String {
        var text = String(format: "%.2f", value)
        while text.hasSuffix("0") { text.removeLast() }
        if text.hasSuffix(".") { text.removeLast() }
        return text.replacingOccurrences(of: ".", with: Strings.text(.decimalSeparator))
    }

    static var appName: String { text(.appName) }
    static var menu360: String { text(.menu360) }
    static var projectionAuto: String { text(.projectionAuto) }
    static var projectionOn: String { text(.projectionOn) }
    static var projectionOn180: String { text(.projectionOn180) }
    static var projectionOff: String { text(.projectionOff) }
    static var resetView: String { text(.resetView) }
    static var levelHorizon: String { text(.levelHorizon) }
    static var osd360On: String { text(.osd360On) }
    static var osd360Off: String { text(.osd360Off) }
    static var osd360Unsupported: String { text(.osd360Unsupported) }
    static var insta360Slow: String { text(.osdInsta360Slow) }
    static var insta360Preview: String { text(.osdInsta360Preview) }
    static var insta360MissingLens: String { text(.osdInsta360MissingLens) }
    static func insta360MissingTwin(file: String) -> String { format(.osdInsta360MissingTwin, ["file": file]) }
    static func fieldOfView(_ degrees: Int) -> String { format(.fieldOfView, ["degrees": "\(degrees)"]) }
    /// What the compass reports to VoiceOver as its value.
    static func compassValue(heading: Int, fov: Int) -> String {
        format(.compassHelp, ["heading": "\(heading)", "fov": "\(fov)"])
    }
    static var about: String { text(.menuAbout) }
    static var settings: String { text(.menuSettings) }
    static var settingUiLanguage: String { text(.settingUiLanguage) }
    static var settingUiLanguageAuto: String { text(.settingUiLanguageAuto) }
    static var settingsTitle: String { text(.settingsTitle) }
    static var settingsClose: String { text(.settingsClose) }
    static var settingAudioLanguage: String { text(.settingAudioLanguage) }
    static var settingSubtitleLanguage: String { text(.settingSubtitleLanguage) }
    static var settingSubtitleMode: String { text(.settingSubtitleMode) }
    static var settingRemember: String { text(.settingRemember) }
    static var settingRememberHint: String { text(.settingRememberHint) }
    static var settingHwdec: String { text(.settingHwdec) }
    static var settingHwdecHint: String { text(.settingHwdecHint) }
    static var settingWindowSize: String { text(.settingWindowSize) }
    static var settingWindowSizeHint: String { text(.settingWindowSizeHint) }
    static var windowSizeHalf: String { text(.windowSizeHalf) }
    static var windowSizeOriginal: String { text(.windowSizeOriginal) }
    static var windowSizeDouble: String { text(.windowSizeDouble) }
    static var windowSizeCustom: String { text(.windowSizeCustom) }
    static var settingSeekStep: String { text(.settingSeekStep) }
    static var settingVolumeStep: String { text(.settingVolumeStep) }
    static var aboutClose: String { text(.aboutClose) }
    static var aboutVersion: String { text(.aboutVersion) }
    static var aboutTagline: String { text(.aboutTagline) }
    static var aboutComponents: String { text(.aboutComponents) }
    static var aboutNoLicences: String { text(.aboutNoLicenses) }
    static var aboutOpenLicences: String { text(.aboutOpenLicenses) }
    static var aboutOpenNotices: String { text(.aboutOpenNotices) }
    static var settingsFootnote: String { text(.settingsFootnote) }
    static var noLanguage: String { text(.noLanguage) }
    static var modeAuto: String { text(.modeAuto) }
    static var modeAlways: String { text(.modeAlways) }
    static var modeNever: String { text(.modeNever) }
    static var settingOn: String { text(.settingYes) }
    static var settingOff: String { text(.settingNo) }
    static var previousValue: String { text(.macPreviousValue) }
    static var nextValue: String { text(.macNextValue) }
    static var hide: String { text(.macHide) }
    static var hideOthers: String { text(.macHideOthers) }
    static var showAll: String { text(.macShowAll) }
    static var playbackMenu: String { text(.macPlaybackMenu) }
    static var audioMenu: String { text(.macAudioMenu) }
    static var audioTracks: String { text(.menuAudio) }
    static var subtitlesMenu: String { text(.menuSubtitles) }
    static var videoMenu: String { text(.macVideoMenu) }
    static var helpMenu: String { text(.macHelpMenu) }
    static var bringAllToFront: String { text(.macBringAllToFront) }
    static var nextChapter: String { text(.macNextChapter) }
    static var previousChapter: String { text(.macPreviousChapter) }
    static var speedUp: String { text(.macSpeedUp) }
    static var speedDown: String { text(.macSpeedDown) }
    static var speedNormal: String { text(.macSpeedNormal) }
    static var volumeUp: String { text(.macVolumeUp) }
    static var volumeDown: String { text(.macVolumeDown) }
    static var muteItem: String { text(.macMuteItem) }
    static var speedMenu: String { text(.menuSpeed) }
    static var speedNormalLabel: String { text(.speedNormal) }
    static var aspectMenu: String { text(.menuAspect) }
    static var aspectAuto: String { text(.aspectAuto) }
    static func aspectRatio(_ label: String) -> String { format(.aspectRatio, ["label": label]) }
    static var noTracks: String { text(.menuNoTracks) }
    static var alwaysOnTop: String { text(.alwaysOnTop) }
    static var pictureInPicture: String { text(.pictureInPicture) }
    static var pipRestore: String { text(.pipRestore) }
    static var pipClose: String { text(.pipClose) }
    static var openRecent: String { text(.macOpenRecent) }
    static var clearRecents: String { text(.macClearRecents) }
    static var loadSubtitles: String { text(.loadSubtitles) }
    static var loadSubtitlesMessage: String { text(.macLoadSubtitlesMessage) }
    static var subtitlesLoaded: String { text(.subtitlesLoaded) }
    static var subtitlesFailed: String { text(.subtitlesFailed) }
    static var screenshot: String { text(.macScreenshot) }
    static var screenshotSaved: String { text(.screenshotSaved) }
    static var screenshotFailed: String { text(.screenshotFailed) }
    static func seekForward(_ secs: Int) -> String { format(.macSeekForward, ["secs": "\(secs)"]) }
    static func seekBack(_ secs: Int) -> String { format(.macSeekBack, ["secs": "\(secs)"]) }
    static func seekOffset(_ secs: Double) -> String {
        let value = Int(secs.rounded())
        return format(value >= 0 ? .seekOffset : .seekOffsetNegative, ["value": "\(abs(value))"])
    }
    static func seekPercent(percent: Int, time: String) -> String { format(.osdSeekPercent, ["percent": "\(percent)", "time": time]) }
    static func speed(_ value: Double) -> String { format(.speed, ["value": decimal(value)]) }
    static func audioTrack(_ label: String) -> String { format(.audioTrack, ["label": label]) }
    static var quit: String { text(.macQuit) }
    static var fileMenu: String { text(.macFileMenu) }
    static var open: String { text(.macOpen) }
    static var close: String { text(.macClose) }
    static var windowMenu: String { text(.macWindowMenu) }
    static var minimize: String { text(.macMinimize) }
    static var zoom: String { text(.macZoom) }
    static var openPanelMessage: String { text(.macOpenPanelMessage) }
    /// The open panel's file type menu.
    static var openFilterLabel: String { text(.macOpenFilterLabel) }
    static var mediaFiles: String { text(.mediaFiles) }
    static var allFiles: String { text(.allFiles) }
    static var cannotOpen: String { text(.errorOpen) }
    /// A 3D model that uses `feature`, which the app cannot open yet.
    static func modelUnsupported(_ feature: String) -> String { format(.modelUnsupported, ["feature": feature]) }
    static func unsupportedRaw(_ maker: String) -> String { format(.errorUnsupportedRaw, ["maker": maker]) }
    static var openFile: String { text(.openFile) }
    static var emptyHint: String { text(.emptyHint) }

    // On-screen messages (OSD)
    static var muted: String { text(.muted) }
    static var unmuted: String { text(.unmuted) }
    static var noSubtitles: String { text(.noSubtitles) }
    static var subtitlesOff: String { text(.subtitlesOff) }
    static var noAudioTracks: String { text(.noAudioTracks) }
    static var frameForward: String { text(.frameForward) }
    static var frameBack: String { text(.frameBack) }
    static var lastFile: String { text(.lastFile) }
    static var firstFile: String { text(.firstFile) }
    static var subtitlesNone: String { text(.subtitlesNone) }
    static func volume(_ percent: Double) -> String { format(.volume, ["value": "\(Int(percent.rounded()))"]) }
    /// "Chapter 3" or "Chapter 3: Name"; `title` empty for a chapter without a meaningful name.
    static func chapter(index: Int, title: String) -> String {
        title.isEmpty
            ? format(.chapter, ["number": "\(index + 1)"])
            : format(.chapterWithTitle, ["number": "\(index + 1)", "title": title])
    }
    static func resume(_ seconds: Double) -> String { format(.resume, ["time": TimeFormat.clock(seconds)]) }
    static func subtitleTrack(_ label: String) -> String { format(.subtitleTrack, ["label": label]) }

    // Accessibility names of the controls
    static var play: String { text(.accPlay) }
    static var pause: String { text(.accPause) }
    static var previousFile: String { text(.accPrevious) }
    static var nextFile: String { text(.accNext) }
    static var elapsed: String { text(.accElapsed) }
    static var total: String { text(.accTotal) }
    static var seek: String { text(.accSeek) }
    static var mute: String { text(.accMute) }
    static var unmute: String { text(.accUnmute) }
    static var volumeName: String { text(.accVolume) }
    static var subtitles: String { text(.accSubtitles) }
    static var fullscreen: String { text(.accFullscreen) }
    static var windowed: String { text(.accWindowed) }
    static var remaining: String { text(.macRemaining) }
    static var subtitlesActive: String { text(.macSubtitlesActive) }
    static var subtitlesInactive: String { text(.macSubtitlesInactive) }
    static var videoArea: String { text(.macVideoArea) }
    /// Spoken value of the seek bar: "1:23 di 4:56".
    static func seekValue(position: Double, duration: Double) -> String {
        format(.macSeekValue, ["position": TimeFormat.clock(position), "duration": TimeFormat.clock(duration)])
    }
    static func percent(_ value: Double) -> String { format(.macPercentSpoken, ["value": "\(Int(value.rounded()))"]) }
    static func videoArea(title: String) -> String {
        title.isEmpty ? videoArea : format(.macVideoAreaTitled, ["title": title])
    }
    /// "Version 1.2.3", the way the About panel says it.
    static func aboutVersionLabel(_ version: String) -> String { format(.aboutVersionLabel, ["label": aboutVersion, "version": version]) }
    /// A value of the seek or volume step rows: "5 s", "10 %".
    static func seekStep(_ seconds: UInt32) -> String { format(.seekStep, ["value": "\(seconds)"]) }
    static func volumeStep(_ percent: UInt32) -> String { format(.volumeStep, ["value": "\(percent)"]) }

    /// The window title of an audio file: "Titolo – Artista", or just the title without an artist.
    static func audioWindowTitle(title: String, artist: String?) -> String {
        guard let artist = artist?.trimmingCharacters(in: .whitespaces), !artist.isEmpty else { return title }
        return format(.audioWindowTitle, ["title": title, "artist": artist])
    }

    /// The line under the title of an audio file: "Artista · Album", or whichever of the two exists.
    static func audioDetails(artist: String?, album: String?) -> String {
        let artist = artist?.trimmingCharacters(in: .whitespaces) ?? ""
        let album = album?.trimmingCharacters(in: .whitespaces) ?? ""
        if artist.isEmpty || album.isEmpty { return artist + album }
        return format(.audioDetails, ["artist": artist, "album": album])
    }

    /// Label of a track: its language name (with the title when it adds something), else the title,
    /// else "Traccia N".
    static func trackLabel(title: String?, lang: String?, id: Int64) -> String {
        let title = title.flatMap { $0.isEmpty ? nil : $0 }
        if let lang, !lang.isEmpty {
            let name = languageName(lang) ?? lang.uppercased()
            if let title, title.caseInsensitiveCompare(name) != .orderedSame, title.caseInsensitiveCompare(lang) != .orderedSame {
                return format(.trackLabelWithTitle, ["name": name, "title": title])
            }
            return name
        }
        return title ?? format(.trackLabel, ["id": "\(id)"])
    }

    /// Name, in the interface language, of an ISO 639-1/639-2 language code, when known.
    static func languageName(_ code: String) -> String? {
        let key: Key? = switch code.lowercased() {
        case "it", "ita": .langIt
        case "en", "eng": .langEn
        case "fr", "fre", "fra": .langFr
        case "de", "ger", "deu": .langDe
        case "es", "spa": .langEs
        case "pt", "por": .langPt
        case "ja", "jpn": .langJa
        case "zh", "chi", "zho": .langZh
        case "ru", "rus": .langRu
        case "ko", "kor": .langKo
        case "nl", "dut", "nld": .langNl
        case "pl", "pol": .langPl
        case "sv", "swe": .langSv
        case "tr", "tur": .langTr
        case "ar", "ara": .langAr
        case "hi", "hin": .langHi
        case "el", "gre", "ell": .langEl
        case "cs", "cze", "ces": .langCs
        case "uk", "ukr": .langUk
        case "ro", "rum", "ron": .langRo
        default: nil
        }
        return key.map { text($0) }
    }
}
