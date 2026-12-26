import AppKit
import LanternaCore
import UniformTypeIdentifiers

extension MainMenu {
    // MARK: State

    /// What decides which entries can be used.
    private var facts: MenuFacts {
        let info = controls.info
        return MenuFacts(
            hasMedia: controls.hasMedia, loading: player()?.loading ?? false, profile: controls.profile, is360: controls.look.is360,
            canLevel: controls.look.canLevel, pip: window.isPip, casting: controls.cast.isActive,
            transcriptOpen: window.audioPanel != nil, address: playsAddress,
            playlistCount: playlistCount, hasPrevious: controls.canStep(forward: false), hasNext: controls.canStep(forward: true),
            slideshow: controls.state.slideshow, canMotion: controls.motionOffered, model: controls.modelState, canRepeatAb: controls.canRepeatAb,
            chapterCount: UInt32(clamping: info?.chapters.count ?? 0),
            audioCount: UInt32(clamping: info?.tracks.filter { $0.kind == .audio }.count ?? 0),
            passthrough: controls.passthroughActive, muted: controls.state.muted)
    }

    private var playlistCount: UInt32 { UInt32(clamping: controls.folder?.count ?? 0) }
    private var playsAddress: Bool { SourceName.isAddress(controls.state.path ?? "") }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if let item = item as? ActionItem { return item.entryEnabled }
        guard let item = item as? CommandItem, let command = item.command else { return true }
        switch command {
        case .playPause: item.title = controls.state.paused ? Strings.play : Strings.pause
        case .seekForward: item.title = Strings.seekForward(seekStep)
        case .seekBack: item.title = Strings.seekBack(seekStep)
        case .fullscreen: item.title = window.styleMask.contains(.fullScreen) ? Strings.windowed : Strings.fullscreen
        case .mute: item.state = controls.state.muted ? .on : .off
        case .alwaysOnTop: item.state = isTopmost ? .on : .off
        case .pictureInPicture: item.state = window.isPip ? .on : .off
        case .repeatAb:
            item.title = controls.abLoop.menuTitle
            item.state = controls.abLoop != .off ? .on : .off
        case .modelAutoRotate: item.state = controls.modelState?.autoRotate == true ? .on : .off
        case .modelWireframe: item.state = controls.modelState?.wireframe == true ? .on : .off
        case .motion:
            item.title = Strings.text(controls.state.motion ? .motionStop : .motionPlay)
        case .shuffle: item.state = controls.shuffled && playlistCount > 1 ? .on : .off
        case .fillScreen: item.state = controls.fillScreen ? .on : .off
        case .sleepMenu: 
            let sleep = controls.series.sleepMenuState
            Strings.handOverTexts()
            item.title = sleepMenuTitle(setting: sleep.setting, minutesLeft: sleep.minutesLeft)
        case .phoneRemote: item.state = controls.createdPhoneRemote?.isOn == true ? .on : .off
        default: break
        }
        return MenuRules.isEnabled(command, facts, speed: controls.state.speed, playerWindowIsKey: NSApp.keyWindow === window)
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
        let facts = self.facts
        state.transcriptOpen = facts.transcriptOpen
        state.audio = items(.audio)
        state.audioCurrent = controls.state.audioTrack
        state.subtitles = items(.subtitle)
        state.subtitleCurrent = controls.state.subtitleTrack
        state.speed = controls.state.speed
        state.chapters = controls.info?.chapters ?? []
        state.chapterCurrent = ChapterText.playing(at: controls.state.position, starts: state.chapters.map(\.start)).map(UInt32.init)
        state.loadId = controls.loadID.map(Int64.init)
        state.subtitleDelay = controls.subtitleDelay
        state.audioDelay = controls.audioDelay
        state.repeatMode = controls.repeatMode
        state.abLoop = controls.abLoop
        state.canRepeatAb = controls.canRepeatAb
        state.playlistCount = playlistCount
        state.address = playsAddress
        state.shuffled = controls.shuffled
        state.fillScreen = controls.fillScreen
        state.rotation = UInt32(clamping: controls.rotation)
        state.hasPrevious = controls.canStep(forward: false)
        state.hasNext = controls.canStep(forward: true)
        state.slideshow = controls.state.slideshow
        state.canMotion = controls.motionOffered
        state.motion = controls.state.motion
        state.imageView = controls.imageViewState
        state.model = controls.modelState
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
        state.cast = controls.cast.menuState
        state.speech = controls.speech.menuState
        state.secondary = controls.secondaryMenuState
        state.subtitleSync = controls.syncMenuState
        state.sleep = controls.series.sleepMenuState
        state.remoteOn = controls.createdPhoneRemote?.isOn == true
        state.intro = controls.series.introMenuState
        state.subStyle = controls.cast.subStyleState(info: controls.info, subtitleTrack: controls.state.subtitleTrack)
        if withRecents { state.recents = RecentFiles.list(recents).map { RecentItem(path: $0.path, title: $0.title) } }
        return state
    }

    /// Fills a submenu. AppKit asks for this also with every menu closed, to look for the item of a ⌘ key or for
    /// VoiceOver: nothing the user would notice may start here (`menuWillOpen` is for that).
    func menuNeedsUpdate(_ menu: NSMenu) {
        if menu === audioTopMenu { return refreshAudioOptions(menu) }
        if menu === modelLayersMenu { return fillModelLayers(menu) }
        let parts: [(NSMenu, MenuPart)] = [
            (audioMenu, .audioTracks), (subtitleMenu, .subtitles), (speedMenu, .speed), (repeatMenu, .`repeat`), (chaptersMenu, .chapters),
            (introMenu, .intro), (sleepMenu, .sleep), (aspectMenu, .aspect), (rotateMenu, .rotate), (logColorsMenu, .logColors),
            (projectionMenu, .projection), (recentMenu, .recent), (castMenu, .cast),
        ]
        guard let part = parts.first(where: { $0.0 === menu })?.1 else { return }
        if part == .recent { recents.refresh() }
        fill(menu, MenuModel.part(part, menuState(withRecents: part == .recent)))
        // The key of the intro lives in the keyboard table: a key equivalent here would only ever mark the start.
        if part == .intro { menu.items.forEach { $0.keyEquivalent = "" } }
    }

    /// Puts the delay, output device and clearer dialogue lines after the tracks of the Audio menu.
    private func refreshAudioOptions(_ menu: NSMenu) {
        for item in menu.items where item.tag == Self.dynamicTag { menu.removeItem(item) }
        var state = menuState()
        controls.checkRememberedDevice()
        state.audioDevices = player()?.audioDevices() ?? []
        var items = MenuModel.part(.audioOptions, state).map { item(for: $0) }
        items.append(.separator())
        for (offset, item) in items.enumerated() {
            item.tag = Self.dynamicTag
            menu.insertItem(item, at: 1 + offset)
        }
    }
}

extension MainMenu {
    /// Video > 3D models > Layers: a check item for each layer the open file has, the core's rows of the gear panel of a model.
    /// No key is shown: a bare digit would clash with a menu key equivalent.
    fileprivate func fillModelLayers(_ menu: NSMenu) {
        menu.removeAllItems()
        menu.autoenablesItems = false
        guard controls.isModelScope else { return }
        for row in GearPanelModel.build(.root, menuState()).rows where row.isSwitch {
            guard case .action(let action, _, let checked) = row.kind else { continue }
            let item = ActionItem(title: row.label, action: #selector(runMenuAction(_:)), keyEquivalent: "")
            item.menuAction = action
            item.target = self
            item.state = checked ? .on : .off
            item.isEnabled = row.enabled
            item.entryEnabled = row.enabled
            menu.addItem(item)
        }
    }
}
