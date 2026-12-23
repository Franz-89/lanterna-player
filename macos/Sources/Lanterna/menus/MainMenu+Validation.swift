import AppKit
import LanternaCore
import UniformTypeIdentifiers

extension MainMenu {
    // MARK: State

    private var context: MenuContext {
        let info = controls.info
        return MenuContext(
            hasMedia: controls.hasMedia,
            hasPreviousFile: controls.folder.map { $0.index > 0 } ?? false,
            hasNextFile: controls.folder.map { $0.index + 1 < $0.count } ?? false,
            chapterCount: info?.chapters.count ?? 0,
            audioTrackCount: info?.tracks.filter { $0.kind == .audio }.count ?? 0,
            speed: controls.state.speed,
            is360: controls.look.is360,
            playerWindowIsKey: NSApp.keyWindow === window,
            pip: window.isPip, profile: controls.profile, canRepeatAb: controls.canRepeatAb, playlistCount: controls.folder?.count ?? 0,
            passthrough: controls.passthroughActive, muted: controls.state.muted,
            address: SourceName.isAddress(controls.state.path ?? ""), canSlideshow: controls.canSlideshow,
            canMotion: controls.motionOffered, loading: player()?.loading ?? false)
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if let item = item as? ActionItem { return item.entryEnabled }
        guard let item = item as? CommandItem, let command = item.command else { return true }
        let context = context
        switch command {
        case .playPause: item.title = controls.state.paused ? Strings.play : Strings.pause
        case .seekForward: item.title = Strings.seekForward(seekStep)
        case .seekBack: item.title = Strings.seekBack(seekStep)
        case .fullscreen: item.title = window.styleMask.contains(.fullScreen) ? Strings.windowed : Strings.fullscreen
        case .mute: item.state = controls.state.muted ? .on : .off
        case .alwaysOnTop: item.state = isTopmost ? .on : .off
        case .pictureInPicture: item.state = window.isPip ? .on : .off
        case .repeatAb:
            item.title = Strings.text(controls.abLoop.menuKey)
            item.state = controls.abLoop != .off ? .on : .off
        case .modelAutoRotate: item.state = controls.modelState?.autoRotate == true ? .on : .off
        case .modelWireframe: item.state = controls.modelState?.wireframe == true ? .on : .off
        case .motion:
            item.title = Strings.text(controls.state.motion ? .motionStop : .motionPlay)
        case .shuffle: item.state = controls.shuffled && context.playlistCount > 1 ? .on : .off
        case .fillScreen: item.state = controls.fillScreen ? .on : .off
        case .sleepMenu: item.title = MenuModel.sleepTitle(controls.series.sleepMenuState)
        case .phoneRemote: item.state = controls.createdPhoneRemote?.isOn == true ? .on : .off
        default: break
        }
        return MenuRules.isEnabled(command, context)
    }

    /// What the dynamic menus show now. Recent files are read only for the menu that lists them.
    func menuState(withRecents: Bool = false) -> MenuState {
        let tracks = controls.info?.tracks ?? []
        func items(_ kind: TrackKind) -> [TrackItem] {
            tracks.filter { $0.kind == kind }.map { TrackItem(id: $0.id, label: label($0)) }
        }
        var state = MenuState()
        state.hasMedia = controls.hasMedia
        state.loading = player()?.loading ?? false
        state.profile = controls.profile
        state.audio = items(.audio)
        state.audioCurrent = controls.state.audioTrack
        state.subtitles = items(.subtitle)
        state.subtitleCurrent = controls.state.subtitleTrack
        state.speed = controls.state.speed
        state.chapters = controls.info?.chapters ?? []
        state.chapterCurrent = ChapterText.playing(at: controls.state.position, starts: state.chapters.map(\.start))
        state.loadID = controls.loadID
        state.subtitleDelay = controls.subtitleDelay
        state.audioDelay = controls.audioDelay
        state.repeatMode = controls.repeatMode
        state.abLoop = controls.abLoop
        state.canRepeatAb = controls.canRepeatAb
        state.playlistCount = controls.folder?.count ?? 0
        state.shuffled = controls.shuffled
        state.fillScreen = controls.fillScreen
        state.rotation = controls.rotation
        state.hasPrevious = controls.canStep(forward: false)
        state.hasNext = controls.canStep(forward: true)
        state.slideshow = controls.state.slideshow
        state.canSlideshow = controls.canSlideshow
        state.canMotion = controls.motionOffered
        state.motion = controls.state.motion
        state.imageView = controls.imageViewState
        state.modelView = controls.modelState
        state.logColors = controls.logColors
        if let settings = player()?.settings {
            state.slideshowIntervalSecs = settings.slideshowIntervalSecs
            state.subtitleSize = settings.subtitleScale
            state.subtitleBackground = settings.subtitleBackground
            state.audioDevice = settings.audioDevice
            state.clearerDialogue = settings.clearerDialogue
            state.rememberRecent = settings.rememberRecent
        }
        state.passthrough = controls.passthroughActive
        state.aspect = aspect
        state.projection = controls.look.choice
        state.is360 = controls.look.is360
        state.canLevel = controls.look.canLevel
        state.levelHorizon = player()?.settings?.levelHorizon ?? true
        state.topmost = isTopmost
        state.pip = window.isPip
        state.settingsEnabled = MenuRules.isEnabled(.settings, context)
        state.aboutEnabled = MenuRules.isEnabled(.about, context)
        state.cast = controls.cast.menuState
        state.speech = controls.speech.menuState
        state.secondary = controls.secondaryMenuState
        state.subtitleSync = controls.syncMenuState
        state.sleep = controls.series.sleepMenuState
        state.remoteOn = controls.createdPhoneRemote?.isOn == true
        state.intro = controls.series.introMenuState
        state.subStyle = controls.cast.subStyleState(info: controls.info, subtitleTrack: controls.state.subtitleTrack)
        if withRecents { state.recents = RecentFiles.list(recents) }
        return state
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        let entries: [MenuEntry]
        if menu === audioTopMenu {
            refreshAudioOptions(menu)
            return
        } else if menu === audioMenu {
            entries = MenuModel.audioTracks(menuState())
        } else if menu === repeatMenu {
            entries = MenuModel.repeatModes(menuState())
        } else if menu === rotateMenu {
            entries = MenuModel.rotations(menuState())
        } else if menu === chaptersMenu {
            entries = MenuModel.chapters(menuState(), timestamps: true)
        } else if menu === logColorsMenu {
            entries = MenuModel.logColors(menuState())
        } else if menu === subtitleMenu {
            entries = MenuModel.subtitles(menuState())
        } else if menu === speedMenu {
            entries = MenuModel.speed(menuState())
        } else if menu === aspectMenu {
            entries = MenuModel.aspect(menuState())
        } else if menu === projectionMenu {
            entries = MenuModel.projection(menuState())
        } else if menu === recentMenu {
            recents.refresh()
            entries = MenuModel.recents(menuState(withRecents: true))
        } else if menu === introMenu {
            // The key lives in the keyboard table: a key equivalent here would only ever mark the start.
            entries = MenuModel.intro(menuState()).map(\.withoutKey)
        } else if menu === sleepMenu {
            entries = MenuModel.sleep(menuState())
        } else if menu === castMenu {
            controls.cast.searchBeforeMenu(fromButton: false)
            entries = MenuModel.cast(menuState().cast)
        } else {
            return
        }
        fill(menu, entries)
    }

    /// Puts the delay, output device and clearer dialogue lines after the tracks of the Audio menu.
    private func refreshAudioOptions(_ menu: NSMenu) {
        for item in menu.items where item.tag == Self.dynamicTag { menu.removeItem(item) }
        var state = menuState()
        controls.checkRememberedDevice()
        state.audioDevices = player()?.audioDevices() ?? []
        var items = MenuModel.audioOptions(state).map { item(for: $0) }
        items.append(.separator())
        for (offset, item) in items.enumerated() {
            item.tag = Self.dynamicTag
            menu.insertItem(item, at: 1 + offset)
        }
    }
}
