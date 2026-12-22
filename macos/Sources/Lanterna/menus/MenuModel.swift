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
            // The volume items are off while a receiver has the volume: this line, greyed, says where it is.
            + (s.passthrough ? [choice(.delayValue, Strings.text(.volumePassthrough), checked: false, enabled: false)] : [])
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
        let subtitles = s.capabilities.subtitles
        var entries = [choice(.subtitle(nil), Strings.subtitlesNone, checked: s.subtitleCurrent == nil, enabled: subtitles)]
        entries += s.subtitles.map { choice(.subtitle($0.id), $0.label, checked: s.subtitleCurrent == $0.id) }
        return entries
    }

    /// The chapters of the open file; they cannot be jumped to while a TV plays.
    /// With `timestamps` each title is followed by where the chapter starts (the menus; the gear panel has no room).
    static func chapters(_ s: MenuState, timestamps: Bool = false) -> [MenuEntry] {
        guard s.loadID != nil else { return [] }
        return s.chapters.enumerated().map { index, chapter in
            let title = ChapterText.osdText(index: index, title: chapter.title)
            return choice(.chapter(index), timestamps ? "\(title)  (\(TimeFormat.clock(chapter.start)))" : title,
                          checked: s.chapterCurrent == index, enabled: !s.cast.casting)
        }
    }

    /// The Subtitles menu, in the order of the Windows menu: the tracks, loading a file, the delay, the
    /// appearance, the second subtitle, the synchronization with the audio, then generated and translated subtitles.
    static func subtitles(_ s: MenuState) -> [MenuEntry] {
        let subtitles = s.capabilities.subtitles
        var entries = subtitleTracks(s)
        entries.append(.separator)
        entries.append(choice(.loadSubtitles, Strings.loadSubtitles, checked: false, enabled: subtitles))
        entries.append(delayMenu(s.subtitleDelay, secondary: false, enabled: subtitles))
        entries.append(.submenu(title: Strings.text(.subtitleAppearance), enabled: true, items: appearance(s)))
        entries.append(secondarySubtitles(s))
        entries.append(syncEntry(s, subtitles: subtitles))
        entries += speechEntries(s)
        return entries
    }

    /// Size, background and, while casting could print them, the keep-the-style choice.
    private static func appearance(_ s: MenuState) -> [MenuEntry] {
        var entries = [
            MenuEntry.submenu(title: Strings.text(.subtitleSize), enabled: true, items: SubtitleSizes.all.map {
                choice(.subtitleSize($0.size), Strings.text($0.key), checked: s.subtitleSize == $0.size)
            }),
            choice(.toggleSubtitleBackground, Strings.text(.subtitleBackground), checked: s.subtitleBackground, enabled: true),
        ]
        if s.subStyle.shown {
            entries.append(s.subStyle.noEncoder
                ? choice(.toggleKeepSubStyle, Strings.text(.menuKeepSubStyleNoEncoder), checked: false, enabled: false)
                : choice(.toggleKeepSubStyle, Strings.text(.menuKeepSubStyle), checked: s.subStyle.on, enabled: true))
        }
        return entries
    }

    /// "Delay: +300 ms" with the earlier, later and reset choices below it. The first track moves by 100 ms, the
    /// second by 50 ms.
    static func delayMenu(_ seconds: Double, secondary: Bool, enabled: Bool) -> MenuEntry {
        let ms = DelayFormat.millis(seconds)
        let step = Strings.format(.delayMs, ["value": secondary ? "50" : "100"])
        let size = secondary ? 50 : DelayFormat.subtitleStep
        return .submenu(title: DelayFormat.menuLabel(seconds), enabled: enabled, items: [
            choice(secondary ? .secondaryDelay(-size) : .subtitleDelay(-size),
                   Strings.format(.subtitleEarlier, ["value": step]), checked: false),
            choice(secondary ? .secondaryDelay(size) : .subtitleDelay(size),
                   Strings.format(.subtitleLater, ["value": step]), checked: false),
            choice(secondary ? .secondaryDelay(nil) : .resetSubtitleDelay, Strings.text(.resetDelay), checked: false, enabled: ms != 0),
        ])
    }

    /// The tracks that can be the second one: every track but the one shown first.
    static func hasSecondarySubtitles(_ s: MenuState) -> Bool {
        s.capabilities.subtitles && s.subtitles.contains { $0.id != s.subtitleCurrent }
    }

    /// Off, the other tracks and, for a translation, its original: shared by the menu and the gear panel.
    static func secondaryTracks(_ s: MenuState) -> [MenuEntry] {
        let subtitles = s.capabilities.subtitles
        var entries = [choice(.secondarySubtitle(nil), Strings.subtitlesNone, checked: s.secondary.current == nil)]
        entries += s.subtitles.filter { $0.id != s.subtitleCurrent }.map {
            choice(.secondarySubtitle($0.id), $0.label, checked: s.secondary.current == $0.id)
        }
        if let original = s.secondary.original {
            entries.append(choice(.showOriginalSubtitle(original), Strings.text(.subtitleShowOriginal),
                                  checked: s.secondary.current == original, enabled: subtitles))
        }
        return entries
    }

    private static func secondarySubtitles(_ s: MenuState) -> MenuEntry {
        let enabled = s.secondary.current != nil
        let standard = secondarySubtitleDefaultPosition()
        let top = secondarySubtitleMaxPosition()
        let position = s.secondary.position ?? standard
        var entries = secondaryTracks(s)
        entries.append(.separator)
        entries.append(delayMenu(s.secondary.delay, secondary: true, enabled: enabled))
        entries.append(.submenu(
            title: Strings.format(.secondarySubtitlePosition, ["value": "\(position)"]), enabled: enabled,
            items: [
                choice(.secondaryPosition(position >= 5 ? position - 5 : 0), Strings.text(.subtitleHigher), checked: false,
                       enabled: position > 0),
                choice(.secondaryPosition(min(position + 5, top)), Strings.text(.subtitleLower), checked: false,
                       enabled: position < top),
                choice(.secondaryPosition(standard), Strings.text(.subtitleResetPosition), checked: false,
                       enabled: position != standard),
            ]))
        return .submenu(title: Strings.text(.secondSubtitle), enabled: hasSecondarySubtitles(s), items: entries)
    }

    /// "Synchronize with audio", the percentage with a way to cancel while it runs, or the way back afterwards.
    private static func syncEntry(_ s: MenuState, subtitles: Bool) -> MenuEntry {
        let sync = s.subtitleSync
        if sync.undo { return choice(.undoSubtitleSync, Strings.text(.subtitleSyncUndo), checked: false, enabled: subtitles) }
        let title = sync.progress.map { Strings.format(.subtitleSyncCancel, ["percent": "\($0)"]) } ?? Strings.text(.subtitleSyncAudio)
        return choice(.subtitleSync, title, checked: false, enabled: sync.progress != nil || (subtitles && sync.enabled))
    }

    /// The entry that generates (or stops generating) subtitles, the language of the speech, and the entry that
    /// translates the selected subtitles. The same words and order as the Windows menu.
    static func speechEntries(_ s: MenuState) -> [MenuEntry] {
        let speech = s.speech
        let canSpeech = s.hasMedia && s.profile.speech
        let canTranslate = s.capabilities.subtitles
        let generate: (String, Bool)
        switch speech.run {
        case .idle: generate = (Strings.text(.menuSpeechGenerate), speech.canGenerate && canSpeech)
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
            case .ready: translate = (Strings.format(.menuTranslate, ["language": name]), canTranslate)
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

    /// Previous, next, the slideshow and (a picture with a clip) the motion, first in the Playback menu of a picture.
    static func imagePlayback(_ s: MenuState) -> [MenuEntry] {
        var entries = [
            choice(.previousFile, Strings.previousFile, checked: false, enabled: s.hasPrevious),
            choice(.nextFile, Strings.nextFile, checked: false, enabled: s.hasNext),
            choice(.toggleSlideshow, Strings.text(.slideshow), checked: s.slideshow, enabled: s.hasMedia && s.canSlideshow),
        ]
        if s.hasMedia && s.canMotion {
            // Like the slideshow it shows no key: a plain letter would clash with a menu key equivalent. The title says
            // what the entry does now, so it carries no check.
            entries.append(choice(.toggleMotion, Strings.text(s.motion ? .motionStop : .motionPlay), checked: false))
        }
        return entries + [.separator]
    }

    /// Previous, next and the playlist: the Playback menu of a 3D model.
    static func modelPlayback(_ s: MenuState) -> [MenuEntry] {
        [
            choice(.previousFile, Strings.previousFile, checked: false, enabled: s.hasPrevious),
            choice(.nextFile, Strings.nextFile, checked: false, enabled: s.hasNext),
            choice(.openPlaylist, Strings.text(.playlistTitle), checked: false,
                   enabled: s.capabilities.playlist, key: MenuKey.of(.playlist)),
        ]
    }

    /// Reset view, the turntable and the wireframe of a 3D model, the last two checked while they are on, then the
    /// information panel (never checked, off in Picture-in-Picture). Like the slideshow they show no key: a bare letter
    /// or Space would clash with a menu key equivalent.
    static func modelView(_ s: MenuState) -> [MenuEntry] {
        let enabled = s.hasMedia && s.modelView != nil
        return [
            choice(.modelResetView, Strings.resetView, checked: false, enabled: enabled),
            choice(.modelAutoRotate, Strings.text(.modelAutoRotate), checked: s.modelView?.autoRotate ?? false, enabled: enabled),
            choice(.modelWireframe, Strings.text(.modelWireframe), checked: s.modelView?.wireframe ?? false, enabled: enabled),
            choice(.showImageInfo, Strings.text(.imageInfo), checked: false,
                   enabled: ImageInfoPanel.offered(hasMedia: s.hasMedia, profile: s.profile) && !s.pip),
        ]
    }

    /// The right-click menu of a 3D model: no audio, subtitles, speed, aspect, screenshot or cast, only what a model has.
    static func modelContextMenu(_ s: MenuState) -> [MenuEntry] {
        [
            .submenu(title: Strings.playbackMenu, enabled: s.hasMedia, items: modelPlayback(s)),
            .submenu(title: Strings.text(.modelFiles), enabled: s.hasMedia, items: modelView(s)),
            .separator,
            choice(.toggleTopmost, Strings.alwaysOnTop, checked: s.topmost || s.pip, enabled: !s.pip),
            .separator,
            .submenu(title: Strings.text(.menuOpen), enabled: true, items: [
                choice(.openFile, Strings.text(.menuOpenFile), checked: false, key: MenuKey.of(.open)),
                choice(.openAddress, Strings.text(.menuAddress), checked: false, key: MenuKey.of(.openAddress)),
            ]),
            .submenu(title: Strings.openRecent, enabled: s.rememberRecent && !s.recents.isEmpty, items: recents(s)),
            choice(.openSettings, Strings.settings, checked: false, enabled: s.settingsEnabled, key: MenuKey.of(.settings)),
            choice(.openAbout, Strings.about, checked: false, enabled: s.aboutEnabled),
        ]
    }

    /// The zoom of a flat picture: fit, actual size, and a step in and out.
    static func zoom(_ s: MenuState) -> MenuEntry {
        let enabled = s.hasMedia && s.profile.zoomPan && !s.is360
        let isFit = s.imageView?.fit ?? true
        let isActual = s.imageView.map { imageActualSizeStep(state: $0) == .keep } ?? false
        return .submenu(title: Strings.text(.menuZoom), enabled: enabled, items: [
            choice(.imageFit, Strings.text(.zoomFit), checked: isFit, enabled: enabled),
            choice(.imageActualSize, Strings.text(.zoomActual), checked: isActual, enabled: enabled),
            .separator,
            choice(.imageZoomIn, Strings.text(.shortcutZoomIn), checked: false, enabled: enabled),
            choice(.imageZoomOut, Strings.text(.shortcutZoomOut), checked: false, enabled: enabled),
        ])
    }

    /// The seconds a picture stays in a slideshow, for the gear panel.
    static let slideshowIntervals: [UInt32] = [2, 3, 5, 10, 20, 30, 60]

    /// The interval choices, with `current` added in its place when it is not one of them.
    static func slideshowIntervalChoices(current: UInt32) -> [UInt32] {
        slideshowIntervals.contains(current) ? slideshowIntervals : (slideshowIntervals + [current]).sorted()
    }

    static func slideshowInterval(_ s: MenuState) -> [MenuEntry] {
        slideshowIntervalChoices(current: s.slideshowIntervalSecs).map {
            choice(.slideshowInterval($0), Strings.seekStep($0), checked: $0 == s.slideshowIntervalSecs)
        }
    }

    /// Playback: the A-B repeat, shuffle and the playlist, after the speed and repeat submenus.
    static func playbackExtras(_ s: MenuState) -> [MenuEntry] {
        let caps = s.capabilities
        var entries: [MenuEntry] = [
            choice(.repeatAb, Strings.text(s.abLoop.menuKey), checked: s.abLoop != .off, enabled: s.canRepeatAb, key: MenuKey.of(.repeatAb)),
            choice(.toggleShuffle, Strings.text(.menuShuffle), checked: s.shuffled && s.playlistCount > 1,
                   enabled: caps.shuffle),
            choice(.openPlaylist, Strings.text(.playlistTitle), checked: false,
                   enabled: caps.playlist, key: MenuKey.of(.playlist)),
        ]
        if s.profile.introMenu {
            entries.append(.submenu(title: Strings.text(.menuIntro), enabled: true, items: intro(s)))
        }
        if s.profile.sleepTimer {
            entries.append(.submenu(title: sleepTitle(s.sleep), enabled: true, items: sleep(s)))
        }
        entries.append(choice(.phoneRemote, Strings.text(.remoteMenu), checked: s.remoteOn, enabled: !s.pip))
        return entries
    }

    /// Series intro: mark where the opening starts and ends in this episode, or forget the mark of the series. The
    /// same entries, order and enabled states as the Windows menu.
    static func intro(_ s: MenuState) -> [MenuEntry] {
        let intro = s.intro
        let end = intro.startAt.map { Strings.format(.introMarkEndFrom, ["time": TimeFormat.clock($0)]) } ?? Strings.text(.introMarkEnd)
        return [
            choice(.markIntroStart, Strings.text(.introMarkStart), checked: false, enabled: intro.canMark, key: MenuKey.markIntro),
            choice(.markIntroEnd, end, checked: false, enabled: intro.canMark && intro.startAt != nil),
            .separator,
            choice(.forgetIntro, Strings.text(.introForget), checked: false, enabled: intro.hasMark),
        ]
    }

    /// The title of the sleep submenu: its name, and what it is set to once it is on.
    static func sleepTitle(_ sleep: SleepMenuState) -> String {
        guard sleep.setting != .off else { return Strings.text(.menuSleepTimer) }
        let value = SeriesRules.sleepStateText(sleep.setting, minutesLeft: sleep.minutesLeft)
        return Strings.format(.menuSleepTimerOn, ["value": value])
    }

    /// What the sleep timer waits for, then what it does at the end: shared by the menus and the gear panel.
    static func sleep(_ s: MenuState) -> [MenuEntry] {
        var entries = SeriesRules.sleepLadder.map {
            choice(.sleepSetting($0), SeriesRules.sleepChoiceText($0), checked: s.sleep.setting == $0)
        }
        entries.append(.separator)
        entries += [SleepAction.pause, .close, .suspend, .shutdown].map {
            choice(.sleepAction($0), SeriesRules.sleepActionText($0), checked: s.sleep.action == $0)
        }
        return entries
    }

    /// Video: the crop that fills the window, and the rotation. Neither applies to audio or 360 video.
    static func pictureOptions(_ s: MenuState) -> [MenuEntry] {
        let caps = s.capabilities
        return [
            choice(.toggleFillScreen, Strings.text(.menuFillScreen), checked: s.fillScreen, enabled: caps.fillScreen, key: MenuKey.of(.fillScreen)),
            .submenu(title: Strings.text(.menuRotate), enabled: caps.rotate, items: rotations(s)),
            .submenu(title: Strings.text(.menuLogColors), enabled: caps.logColors, items: logColors(s)),
        ]
    }

    static func rotations(_ s: MenuState) -> [MenuEntry] {
        let canRotate = s.capabilities.rotate
        return VideoRotations.all.map { choice(.rotate($0), "\($0)°", checked: s.rotation == $0, enabled: canRotate) }
    }

    /// Video > Log colors: off, one entry per camera format, and the user's own `.cube` file.
    static func logColors(_ s: MenuState) -> [MenuEntry] {
        let enabled = s.capabilities.logColors
        var entries = [choice(.logColors("off"), Strings.text(.logColorsOff), checked: s.logColors == "off", enabled: enabled)]
        entries += logColorFormats().map { choice(.logColors($0.id), $0.label, checked: s.logColors == $0.id, enabled: enabled) }
        entries.append(.separator)
        entries.append(choice(.loadLut, Strings.text(.menuLogColorsLut), checked: s.logColors.hasPrefix("lut:"), enabled: enabled))
        return entries
    }

    static func speed(_ s: MenuState) -> [MenuEntry] {
        speeds.map { choice(.speed($0), speedLabel($0), checked: abs(s.speed - $0) < 0.005) }
    }

    static func aspect(_ s: MenuState) -> [MenuEntry] {
        AspectChoice.allCases.map { choice(.aspect($0), $0.label, checked: s.aspect == $0) }
    }

    /// The 360 modes. The menus add the level-horizon choice and Reset view; the gear panel shows only the four modes
    /// and, for a 360 file, Reset view.
    static func projection(_ s: MenuState, forGear: Bool = false) -> [MenuEntry] {
        let mono = StereoLayout.mono
        let modes: [(String, ProjectionOverride?)] = [
            (Strings.projectionAuto, nil),
            (Strings.projectionOn, .equirectangular(stereo: mono)),
            (Strings.projectionOn180, .equirectangular180(stereo: mono)),
            (Strings.projectionOff, .flat),
        ]
        let view360 = s.capabilities.view360
        var entries = modes.map { choice(.projection($0.1), $0.0, checked: s.projection == $0.1, enabled: view360) }
        if forGear {
            if s.is360 { entries += [.separator, choice(.resetView, Strings.resetView, checked: false)] }
            return entries
        }
        entries.append(.separator)
        entries.append(choice(.toggleLevelHorizon, Strings.levelHorizon, checked: s.levelHorizon, enabled: view360 && s.is360 && s.canLevel))
        entries.append(choice(.resetView, Strings.resetView, checked: false, enabled: view360 && s.is360, key: MenuKey.of(.resetView)))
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
        var entries = files.map { choice(.openRecent($0.path), $0.title, checked: false) }
        if !entries.isEmpty { entries.append(.separator) }
        entries.append(choice(.clearRecents, Strings.clearRecents, checked: false, enabled: !files.isEmpty))
        return entries
    }

    /// The right-click menu, in the order of the Windows one: Playback holds the
    /// speed, Video the aspect ratio, the 360 view and the screenshot.
    static func contextMenu(_ s: MenuState) -> [MenuEntry] {
        if s.hasMedia && s.profile.renderer == .model { return modelContextMenu(s) }
        let caps = s.capabilities
        let videoMenuEnabled = caps.aspect || caps.fillScreen || caps.rotate || caps.view360 || caps.logColors || caps.screenshot
        // A picture has no audio, subtitles, speed, sleep timer or series; the menus that hold preferences stay for
        // the empty window and for music.
        let hasSound = !s.hasMedia || s.profile.volume
        // The playback menu of a picture is its own; the bar tells which one the file has (a model's menu is
        // `modelContextMenu`, taken above).
        var playback: [MenuEntry] = switch s.profile.bar {
        case .picture: imagePlayback(s)
        case .timeline, .compact, .model: []
        }
        playback += [
            .submenu(title: Strings.speedMenu, enabled: s.hasMedia && s.profile.speed, items: speed(s)),
            .submenu(title: Strings.text(.menuRepeat), enabled: s.hasMedia, items: repeatModes(s)),
        ] + playbackExtras(s)
        if !s.chapters.isEmpty, s.loadID != nil {
            playback.append(.submenu(title: Strings.text(.accChapters), enabled: true, items: chapters(s, timestamps: true)))
        }
        var video: [MenuEntry] = [
            choice(.showStatistics, Strings.text(.statisticsTitle), checked: false, enabled: s.hasMedia && !s.pip, key: MenuKey.of(.statistics)),
        ]
        if s.profile.zoomPan { video.append(zoom(s)) }
        if s.profile.info {
            video.append(choice(.showImageInfo, Strings.text(.imageInfo), checked: false,
                                enabled: ImageInfoPanel.offered(hasMedia: s.hasMedia, profile: s.profile) && !s.pip))
        }
        video += [.submenu(title: Strings.aspectMenu, enabled: caps.aspect, items: aspect(s))] + pictureOptions(s) + [
            .submenu(title: Strings.menu360, enabled: caps.view360, items: projection(s)),
            .separator,
            choice(.screenshot, Strings.screenshot, checked: false, enabled: caps.screenshot, key: MenuKey.of(.screenshot)),
        ]
        return [
            .submenu(title: Strings.audioTracks, enabled: hasSound, items: audio(s)),
            .submenu(title: Strings.subtitlesMenu, enabled: hasSound, items: subtitles(s)),
            .submenu(title: Strings.playbackMenu, enabled: s.hasMedia, items: playback),
            .submenu(title: Strings.videoMenu, enabled: videoMenuEnabled, items: video),
            .separator,
            choice(.toggleTopmost, Strings.alwaysOnTop, checked: s.topmost || s.pip, enabled: !s.pip),
            choice(.togglePip, Strings.pictureInPicture, checked: s.pip, enabled: caps.pip, key: MenuKey.of(.pictureInPicture)),
            .submenu(title: Strings.text(.menuCast), enabled: s.hasMedia && s.profile.cast, items: cast(s.cast)),
            .separator,
            .submenu(title: Strings.text(.menuOpen), enabled: true, items: [
                choice(.openFile, Strings.text(.menuOpenFile), checked: false, key: MenuKey.of(.open)),
                choice(.openAddress, Strings.text(.menuAddress), checked: false, key: MenuKey.of(.openAddress)),
            ]),
            .submenu(title: Strings.openRecent, enabled: s.rememberRecent && !s.recents.isEmpty, items: recents(s)),
            choice(.openSettings, Strings.settings, checked: false, enabled: s.settingsEnabled, key: MenuKey.of(.settings)),
            choice(.openAbout, Strings.about, checked: false, enabled: s.aboutEnabled),
        ]
    }

    /// The normal-speed word, or the speed with the decimal separator of the interface language ("0.75×", "0,75×").
    static func speedLabel(_ v: Double) -> String {
        if abs(v - 1) < 1e-9 { return Strings.speedNormalLabel }
        return Strings.format(.speedLabel, ["value": Strings.decimal(v)])
    }
}
