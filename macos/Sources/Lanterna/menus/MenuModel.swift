import AppKit
import LanternaCore

/// The menus' contents. Each function is one submenu; `contextMenu` is the right-click menu.
enum MenuModel {
    static let speeds: [Double] = [0.5, 0.75, 1, 1.25, 1.5, 2]

    private static func choice(_ action: MenuAction, _ title: String, checked: Bool, enabled: Bool = true, key: MenuKey? = nil) -> MenuEntry {
        .item(action: action, title: title, checked: checked, enabled: enabled, key: key)
    }

    /// The audio tracks only (the Audio menu of the menu bar lists the other options itself).
    static func audioTracks(_ s: MenuState) -> [MenuEntry] {
        guard !s.audio.isEmpty else {
            // The action is never run: the entry is disabled.
            return [choice(.audio(0), Strings.noTracks, checked: false, enabled: false)]
        }
        return s.audio.map { choice(.audio($0.id), $0.label, checked: s.audioCurrent == $0.id) }
    }

    /// The delay value, its reset, the output device and the clearer dialogue: after the tracks in the Audio menu.
    static func audioOptions(_ s: MenuState) -> [MenuEntry] {
        delay(s.audioDelay, audio: true, enabled: s.hasMedia && !s.audio.isEmpty)
            + [
                .submenu(title: Strings.text(.menuOutputDevice), enabled: true, items: outputDevices(s)),
                choice(.toggleClearerDialogue, Strings.text(.clearerDialogue), checked: s.clearerDialogue, enabled: true),
            ]
    }

    static func audio(_ s: MenuState) -> [MenuEntry] {
        audioTracks(s) + [.separator] + audioOptions(s)
    }

    private static func delay(_ seconds: Double, audio: Bool, enabled: Bool) -> [MenuEntry] {
        [
            choice(.delayValue, DelayFormat.menuLabel(seconds), checked: false, enabled: false),
            choice(audio ? .resetAudioDelay : .resetSubtitleDelay, Strings.text(.resetDelay), checked: false,
                   enabled: enabled && DelayFormat.millis(seconds) != 0),
        ]
    }

    /// "System default", then every device mpv lists (its own "auto" entry is the first choice already).
    static func outputDevices(_ s: MenuState) -> [MenuEntry] {
        var entries = [choice(.outputDevice(nil), Strings.text(.windowsDefault), checked: s.audioDevice == nil)]
        for device in s.audioDevices where device.name != "auto" {
            entries.append(choice(.outputDevice(device.name), device.description, checked: s.audioDevice == device.name))
        }
        return entries
    }

    /// Off and the subtitle tracks.
    static func subtitleTracks(_ s: MenuState) -> [MenuEntry] {
        let video = s.hasMedia && !s.isAudioFile
        var entries = [choice(.subtitle(nil), Strings.subtitlesNone, checked: s.hasMedia && s.subtitleCurrent == nil, enabled: video)]
        entries += s.subtitles.map { choice(.subtitle($0.id), $0.label, checked: s.subtitleCurrent == $0.id) }
        return entries
    }

    /// The chapters of the open file; they cannot be jumped to while a TV plays.
    static func chapters(_ s: MenuState) -> [MenuEntry] {
        guard s.loadID != nil else { return [] }
        return s.chapters.enumerated().map { index, chapter in
            choice(.chapter(index), ChapterText.osdText(index: index, title: chapter.title), checked: s.chapterCurrent == index,
                   enabled: !s.cast.casting)
        }
    }

    static func subtitles(_ s: MenuState) -> [MenuEntry] {
        let video = s.hasMedia && !s.isAudioFile
        var entries = subtitleTracks(s)
        entries.append(.separator)
        entries.append(choice(.loadSubtitles, Strings.loadSubtitles, checked: false, enabled: video))
        entries += delay(s.subtitleDelay, audio: false, enabled: video)
        entries.append(.submenu(title: Strings.text(.subtitleSize), enabled: true, items: SubtitleSizes.all.map {
            choice(.subtitleSize($0.size), Strings.text($0.key), checked: s.subtitleSize == $0.size)
        }))
        entries.append(choice(.toggleSubtitleBackground, Strings.text(.subtitleBackground), checked: s.subtitleBackground, enabled: true))
        if s.subStyle.shown {
            entries.append(s.subStyle.noEncoder
                ? choice(.toggleKeepSubStyle, Strings.text(.menuKeepSubStyleNoEncoder), checked: false, enabled: false)
                : choice(.toggleKeepSubStyle, Strings.text(.menuKeepSubStyle), checked: s.subStyle.on, enabled: true))
        }
        entries += speechEntries(s, video: video)
        return entries
    }

    /// The entry that generates (or stops generating) subtitles, the language of the speech, and the entry that
    /// translates the selected subtitles. The same words and order as the Windows menu.
    static func speechEntries(_ s: MenuState, video: Bool) -> [MenuEntry] {
        let speech = s.speech
        let generate: (String, Bool)
        switch speech.run {
        case .idle: generate = (Strings.text(.menuSpeechGenerate), speech.canGenerate && video)
        case .downloading(let percent): generate = (Strings.format(.menuSpeechCancelDownload, ["percent": "\(percent)"]), true)
        case .generating(let percent): generate = (Strings.format(.menuSpeechStop, ["percent": "\(percent)"]), true)
        }
        var languages = [choice(.spokenLanguage(nil), Strings.text(.speechLanguageAuto), checked: speech.language == nil)]
        languages += SettingsRows.languages.map {
            choice(.spokenLanguage($0.code), $0.name, checked: speech.language == $0.code)
        }
        let name = Strings.languageName(speech.translateTarget) ?? speech.translateTarget.uppercased()
        let translate: (String, Bool)
        switch speech.translateRun {
        case .downloading(let percent): translate = (Strings.format(.menuSpeechCancelDownload, ["percent": "\(percent)"]), true)
        case .translating(let percent): translate = (Strings.format(.menuTranslateStop, ["percent": "\(percent)"]), true)
        case .idle:
            switch speech.translate {
            case .ready: translate = (Strings.format(.menuTranslate, ["language": name]), video)
            case .sameLanguage: translate = (Strings.format(.menuTranslateSame, ["language": name]), false)
            case .pictures: translate = (Strings.format(.menuTranslatePictures, ["language": name]), false)
            case .noSubtitle: translate = (Strings.format(.menuTranslate, ["language": name]), false)
            }
        }
        return [
            choice(.speechToggle, generate.0, checked: speech.run != .idle, enabled: generate.1),
            .submenu(title: Strings.text(.menuSpeechLanguage), enabled: true, items: languages),
            choice(.translateToggle, translate.0, checked: speech.translateRun != .idle, enabled: translate.1),
        ]
    }

    static func repeatModes(_ s: MenuState) -> [MenuEntry] {
        RepeatModes.all.map { choice(.repeatMode($0.mode), Strings.text($0.key), checked: s.repeatMode == $0.mode, enabled: s.hasMedia) }
    }

    /// Playback: the A-B repeat, shuffle and the playlist, after the speed and repeat submenus.
    static func playbackExtras(_ s: MenuState) -> [MenuEntry] {
        [
            choice(.repeatAb, Strings.text(s.abLoop.menuKey), checked: s.abLoop != .off, enabled: s.canRepeatAb, key: MenuKey.of(.repeatAb)),
            choice(.toggleShuffle, Strings.text(.menuShuffle), checked: s.shuffled && s.playlistCount > 1,
                   enabled: s.hasMedia && s.playlistCount > 1),
            choice(.openPlaylist, Strings.text(.playlistTitle), checked: false,
                   enabled: s.hasMedia && s.playlistCount > 0 && !s.pip, key: MenuKey.of(.playlist)),
        ]
    }

    /// Video: the crop that fills the window, and the rotation. Neither applies to audio or 360 video.
    static func pictureOptions(_ s: MenuState) -> [MenuEntry] {
        let flat = s.hasMedia && !s.isAudioFile && !s.is360
        return [
            choice(.toggleFillScreen, Strings.text(.menuFillScreen), checked: s.fillScreen, enabled: flat, key: MenuKey.of(.fillScreen)),
            .submenu(title: Strings.text(.menuRotate), enabled: flat, items: rotations(s)),
        ]
    }

    static func rotations(_ s: MenuState) -> [MenuEntry] {
        let flat = s.hasMedia && !s.isAudioFile && !s.is360
        return VideoRotations.all.map { choice(.rotate($0), "\($0)°", checked: s.rotation == $0, enabled: flat) }
    }

    static func speed(_ s: MenuState) -> [MenuEntry] {
        speeds.map { choice(.speed($0), speedLabel($0), checked: abs(s.speed - $0) < 0.005) }
    }

    static func aspect(_ s: MenuState) -> [MenuEntry] {
        AspectChoice.allCases.map { choice(.aspect($0), $0.label, checked: s.aspect == $0) }
    }

    static func projection(_ s: MenuState) -> [MenuEntry] {
        let mono = StereoLayout.mono
        let modes: [(String, ProjectionOverride?)] = [
            (Strings.projectionAuto, nil),
            (Strings.projectionOn, .equirectangular(stereo: mono)),
            (Strings.projectionOn180, .equirectangular180(stereo: mono)),
            (Strings.projectionOff, .flat),
        ]
        var entries = modes.map { choice(.projection($0.1), $0.0, checked: s.projection == $0.1, enabled: s.hasMedia && !s.isAudioFile) }
        entries.append(.separator)
        entries.append(choice(.toggleLevelHorizon, Strings.levelHorizon, checked: s.levelHorizon, enabled: s.hasMedia && !s.isAudioFile && s.is360 && s.canLevel))
        entries.append(choice(.resetView, Strings.resetView, checked: false, enabled: s.hasMedia && !s.isAudioFile && s.is360, key: MenuKey.of(.resetView)))
        return entries
    }

    /// The cast list: the TVs (or the stop entry while casting), then the search.
    static func cast(_ c: CastMenuState) -> [MenuEntry] {
        var entries: [MenuEntry] = []
        if c.casting {
            entries.append(choice(.castStop, Strings.text(.menuCastStop), checked: false))
        } else if c.devices.isEmpty {
            entries.append(choice(.castSearch, Strings.text(.menuCastNone), checked: false, enabled: false))
        } else {
            entries += c.devices.map { choice(.castTo($0.id), CastModel.deviceTitle($0), checked: false) }
        }
        entries.append(.separator)
        entries.append(c.searching
            ? choice(.castSearch, Strings.text(.menuCastSearching), checked: false, enabled: false)
            : choice(.castSearch, Strings.text(.menuCastSearch), checked: false))
        return entries
    }

        /// File > Apri recenti: the list, then "Cancella menu". Nothing is listed while the setting is off.
    static func recents(_ s: MenuState) -> [MenuEntry] {
        let files = s.rememberRecent ? s.recents : []
        var entries = files.map { choice(.openRecent($0.url), $0.title, checked: false) }
        if !entries.isEmpty { entries.append(.separator) }
        entries.append(choice(.clearRecents, Strings.clearRecents, checked: false, enabled: !files.isEmpty))
        return entries
    }

    /// The right-click menu, in the order of the Windows one: Playback holds the
    /// speed, Video the aspect ratio, the 360 view and the screenshot.
    static func contextMenu(_ s: MenuState) -> [MenuEntry] {
        let video = s.hasMedia && !s.isAudioFile
        return [
            .submenu(title: Strings.audioTracks, enabled: true, items: audio(s)),
            .submenu(title: Strings.subtitlesMenu, enabled: true, items: subtitles(s)),
            .submenu(title: Strings.playbackMenu, enabled: s.hasMedia, items: [
                .submenu(title: Strings.speedMenu, enabled: s.hasMedia, items: speed(s)),
                .submenu(title: Strings.text(.menuRepeat), enabled: s.hasMedia, items: repeatModes(s)),
            ] + playbackExtras(s)),
            .submenu(title: Strings.videoMenu, enabled: video, items: [
                .submenu(title: Strings.aspectMenu, enabled: video, items: aspect(s)),
            ] + pictureOptions(s) + [
                .submenu(title: Strings.menu360, enabled: video, items: projection(s)),
                .separator,
                choice(.screenshot, Strings.screenshot, checked: false, enabled: video, key: MenuKey.of(.screenshot)),
            ]),
            .separator,
            choice(.toggleTopmost, Strings.alwaysOnTop, checked: s.topmost || s.pip, enabled: !s.pip),
            choice(.togglePip, Strings.pictureInPicture, checked: s.pip, enabled: video, key: MenuKey.of(.pictureInPicture)),
            .submenu(title: Strings.text(.menuCast), enabled: s.hasMedia, items: cast(s.cast)),
            .separator,
            choice(.openFile, Strings.open, checked: false, key: MenuKey.of(.open)),
            .submenu(title: Strings.openRecent, enabled: s.rememberRecent && !s.recents.isEmpty, items: recents(s)),
            choice(.openSettings, Strings.settings, checked: false, enabled: s.settingsEnabled, key: MenuKey.of(.settings)),
            choice(.openAbout, Strings.about, checked: false, enabled: s.aboutEnabled),
        ]
    }

    /// "Normale", "0,75×", "1,5×".
    static func speedLabel(_ v: Double) -> String {
        if abs(v - 1) < 1e-9 { return Strings.speedNormalLabel }
        return v.formatted(.number.precision(.fractionLength(0...2)).locale(Locale(identifier: "it_IT"))) + "×"
    }
}
