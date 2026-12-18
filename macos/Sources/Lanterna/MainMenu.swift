import AppKit
import LanternaCore
import UniformTypeIdentifiers

/// The menu bar: builds the menus (text from `Strings`, in the interface language), enables and disables the items from
/// the playback state (`MenuRules`), keeps the track submenus current and runs the commands.
final class MainMenu: NSObject, NSMenuItemValidation, NSMenuDelegate {
    private final class CommandItem: NSMenuItem {
        var command: MenuCommand?
    }

    /// An item built from the shared menu model (`MenuModel`): it carries what choosing it does.
    private final class ActionItem: NSMenuItem {
        var menuAction: MenuAction?
        /// Whether the model enabled it (the validation of a menu with automatic enabling would force it on).
        var entryEnabled = true
    }

    /// Tag of the items of the Audio menu that are rebuilt each time it opens.
    private static let dynamicTag = 4417

    private unowned let window: PlayerWindow
    private let controls: ControlsController
    private let player: () -> PlayerController?
    private let openFile: () -> Void
    private let openPath: (String) -> Void
    private let recents: RecentStore
    // The submenus below are filled when they open (`menuNeedsUpdate`), so start-up builds none of them.
    // They are made again with the whole menu bar when the interface language changes (`install`).
    private var audioMenu = NSMenu()
    private var subtitleMenu = NSMenu()
    private var speedMenu = NSMenu()
    private var repeatMenu = NSMenu()
    private var rotateMenu = NSMenu()
    /// The Audio menu of the menu bar: its options after the tracks are made when it opens.
    private var audioTopMenu: NSMenu?
    private var aspectMenu = NSMenu()
    private var projectionMenu = NSMenu()
    private var recentMenu = NSMenu()
    private var castMenu = NSMenu()
    /// The aspect ratio forced on the video (it stays across files, as mpv keeps it).
    private var aspect = AspectChoice.auto

    init(
        window: PlayerWindow, controls: ControlsController, player: @escaping () -> PlayerController?,
        openFile: @escaping () -> Void, openPath: @escaping (String) -> Void, recents: RecentStore = SystemRecentStore()
    ) {
        self.window = window
        self.controls = controls
        self.player = player
        self.openFile = openFile
        self.openPath = openPath
        self.recents = recents
        super.init()
    }

    // MARK: Building

    /// Builds the menu bar in the interface language. Called again after a language change: the old menus go
    /// and the new ones replace them at once.
    func install() {
        audioMenu = NSMenu(title: Strings.audioTracks)
        subtitleMenu = NSMenu(title: Strings.subtitlesMenu)
        speedMenu = NSMenu(title: Strings.speedMenu)
        repeatMenu = NSMenu(title: Strings.text(.menuRepeat))
        rotateMenu = NSMenu(title: Strings.text(.menuRotate))
        aspectMenu = NSMenu(title: Strings.aspectMenu)
        projectionMenu = NSMenu(title: Strings.menu360)
        recentMenu = NSMenu(title: Strings.openRecent)
        castMenu = NSMenu(title: Strings.text(.menuCast))
        let main = NSMenu()
        main.addItem(submenu(Strings.appName) { menu in
            add(menu, Strings.about, #selector(showAbout(_:)), command: .about)
            menu.addItem(.separator())
            add(menu, Strings.settings, #selector(showSettings(_:)), command: .settings)
            menu.addItem(.separator())
            menu.addItem(withTitle: Strings.hide, action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
            let others = menu.addItem(
                withTitle: Strings.hideOthers, action: #selector(NSApplication.hideOtherApplications(_:)), keyEquivalent: "h")
            others.keyEquivalentModifierMask = [.command, .option]
            menu.addItem(withTitle: Strings.showAll, action: #selector(NSApplication.unhideAllApplications(_:)), keyEquivalent: "")
            menu.addItem(.separator())
            menu.addItem(withTitle: Strings.quit, action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        })
        main.addItem(submenu(Strings.fileMenu) { menu in
            add(menu, Strings.open, #selector(openDocument(_:)), command: .open)
            menu.addItem(lazySubmenu(Strings.openRecent, recentMenu, command: .recentMenu))
            menu.addItem(.separator())
            add(menu, Strings.close, #selector(closeWindow(_:)), command: .close)
        })
        main.addItem(submenu(Strings.playbackMenu) { menu in
            add(menu, Strings.play, #selector(playPause(_:)), command: .playPause)
            menu.addItem(.separator())
            add(menu, Strings.seekForward(5), #selector(seekForward(_:)), command: .seekForward)
            add(menu, Strings.seekBack(5), #selector(seekBack(_:)), command: .seekBack)
            menu.addItem(.separator())
            add(menu, Strings.nextFile, #selector(nextFile(_:)), command: .nextFile)
            add(menu, Strings.previousFile, #selector(previousFile(_:)), command: .previousFile)
            menu.addItem(.separator())
            add(menu, Strings.nextChapter, #selector(nextChapter(_:)), command: .nextChapter)
            add(menu, Strings.previousChapter, #selector(previousChapter(_:)), command: .previousChapter)
            menu.addItem(.separator())
            add(menu, Strings.speedUp, #selector(speedUp(_:)), command: .speedUp)
            add(menu, Strings.speedDown, #selector(speedDown(_:)), command: .speedDown)
            add(menu, Strings.speedNormal, #selector(speedReset(_:)), command: .speedReset)
            menu.addItem(lazySubmenu(Strings.speedMenu, speedMenu, command: .speedMenu))
            menu.addItem(.separator())
            menu.addItem(lazySubmenu(Strings.text(.menuRepeat), repeatMenu, command: .repeatMenu))
            add(menu, Strings.text(.shortcutRepeat), #selector(cycleRepeat(_:)), command: .cycleRepeat)
            menu.addItem(.separator())
            add(menu, Strings.text(.menuRepeatAb), #selector(repeatAb(_:)), command: .repeatAb)
            add(menu, Strings.text(.menuShuffle), #selector(toggleShuffle(_:)), command: .shuffle)
            add(menu, Strings.text(.playlistTitle), #selector(showPlaylist(_:)), command: .playlist)
        })
        main.addItem(submenu(Strings.audioMenu) { menu in
            audioTopMenu = menu
            menu.delegate = self
            menu.addItem(lazySubmenu(Strings.audioTracks, audioMenu, command: .audioTracks))
            menu.addItem(.separator())
            add(menu, Strings.volumeUp, #selector(volumeUp(_:)), command: .volumeUp)
            add(menu, Strings.volumeDown, #selector(volumeDown(_:)), command: .volumeDown)
            add(menu, Strings.muteItem, #selector(toggleMute(_:)), command: .mute)
        })
        let subtitles = NSMenuItem(title: Strings.subtitlesMenu, action: nil, keyEquivalent: "")
        subtitleMenu.delegate = self
        subtitleMenu.autoenablesItems = false
        subtitles.submenu = subtitleMenu
        main.addItem(subtitles)
        main.addItem(submenu(Strings.videoMenu) { menu in
            add(menu, Strings.fullscreen, #selector(toggleFullscreen(_:)), command: .fullscreen)
            add(menu, Strings.screenshot, #selector(takeScreenshot(_:)), command: .screenshot)
            add(menu, Strings.pictureInPicture, #selector(togglePip(_:)), command: .pictureInPicture)
            menu.addItem(lazySubmenu(Strings.text(.menuCast), castMenu, command: .castMenu))
            menu.addItem(.separator())
            menu.addItem(lazySubmenu(Strings.aspectMenu, aspectMenu, command: .aspectMenu))
            add(menu, Strings.text(.menuFillScreen), #selector(toggleFillScreen(_:)), command: .fillScreen)
            menu.addItem(lazySubmenu(Strings.text(.menuRotate), rotateMenu, command: .rotateMenu))
            menu.addItem(lazySubmenu(Strings.menu360, projectionMenu, command: .projectionMenu))
        })
        let windowMenu = submenu(Strings.windowMenu) { menu in
            menu.addItem(withTitle: Strings.minimize, action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
            menu.addItem(withTitle: Strings.zoom, action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
            menu.addItem(.separator())
            menu.addItem(withTitle: Strings.bringAllToFront, action: #selector(NSApplication.arrangeInFront(_:)), keyEquivalent: "")
            menu.addItem(.separator())
            add(menu, Strings.alwaysOnTop, #selector(toggleTopmost(_:)), command: .alwaysOnTop)
        }
        main.addItem(windowMenu)
        let help = submenu(Strings.helpMenu) { menu in
            add(menu, Strings.text(.shortcutsTitle), #selector(showShortcuts(_:)), command: .shortcuts)
        }
        main.addItem(help)
        NSApp.mainMenu = main
        NSApp.windowsMenu = windowMenu.submenu
        NSApp.helpMenu = help.submenu
    }

    /// A submenu whose items are built when it opens; its parent item is enabled by `MenuRules`.
    private func lazySubmenu(_ title: String, _ menu: NSMenu, command: MenuCommand) -> NSMenuItem {
        // The parent needs an action to be enabled by validation; it does nothing.
        let parent = CommandItem(title: title, action: #selector(openSubmenu(_:)), keyEquivalent: "")
        parent.command = command
        parent.target = self
        menu.delegate = self
        menu.autoenablesItems = false
        parent.submenu = menu
        return parent
    }

    private func submenu(_ title: String, _ fill: (NSMenu) -> Void) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        let menu = NSMenu(title: title)
        menu.autoenablesItems = true
        fill(menu)
        item.submenu = menu
        return item
    }

    /// Adds a command. Its key comes from the keyboard table (`KeyBindings`), the one the shortcuts panel lists.
    @discardableResult
    private func add(_ menu: NSMenu, _ title: String, _ action: Selector, command: MenuCommand) -> NSMenuItem {
        let key = MenuKey.of(command)
        let item = CommandItem(title: title, action: action, keyEquivalent: key?.key ?? "")
        item.command = command
        item.target = self
        // A bare key (arrows, Space, brackets) has no modifier; AppKit defaults to ⌘.
        if let key { item.keyEquivalentModifierMask = key.modifiers }
        menu.addItem(item)
        return item
    }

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
            pip: window.isPip, audio: controls.isAudio, canRepeatAb: controls.canRepeatAb, playlistCount: controls.folder?.count ?? 0)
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
        case .shuffle: item.state = controls.shuffled && context.playlistCount > 1 ? .on : .off
        case .fillScreen: item.state = controls.fillScreen ? .on : .off
        default: break
        }
        return MenuRules.isEnabled(command, context)
    }

    /// What the dynamic menus show now. Recent files are read only for the menu that lists them.
    private func menuState(withRecents: Bool = false) -> MenuState {
        let tracks = controls.info?.tracks ?? []
        func items(_ kind: TrackKind) -> [TrackItem] {
            tracks.filter { $0.kind == kind }.map { TrackItem(id: $0.id, label: label($0)) }
        }
        var state = MenuState()
        state.hasMedia = controls.hasMedia
        state.isAudioFile = controls.isAudio
        state.audio = items(.audio)
        state.audioCurrent = controls.state.audioTrack
        state.subtitles = items(.subtitle)
        state.subtitleCurrent = controls.state.subtitleTrack
        state.speed = controls.state.speed
        state.subtitleDelay = controls.subtitleDelay
        state.audioDelay = controls.audioDelay
        state.repeatMode = controls.repeatMode
        state.abLoop = controls.abLoop
        state.canRepeatAb = controls.canRepeatAb
        state.playlistCount = controls.folder?.count ?? 0
        state.shuffled = controls.shuffled
        state.fillScreen = controls.fillScreen
        state.rotation = controls.rotation
        if let settings = player()?.settings {
            state.subtitleSize = settings.subtitleScale
            state.subtitleBackground = settings.subtitleBackground
            state.audioDevice = settings.audioDevice
            state.clearerDialogue = settings.clearerDialogue
            state.rememberRecent = settings.rememberRecent
        }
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

    /// The right-click menu on the video, built from the same model as the submenus above.
    func makeContextMenu() -> NSMenu {
        let menu = NSMenu()
        recents.refresh()
        var state = menuState(withRecents: true)
        controls.checkRememberedDevice()
        state.audioDevices = player()?.audioDevices() ?? []
        fill(menu, MenuModel.contextMenu(state))
        return menu
    }

    private func fill(_ menu: NSMenu, _ entries: [MenuEntry]) {
        menu.removeAllItems()
        menu.autoenablesItems = false
        for entry in entries { menu.addItem(item(for: entry)) }
    }

    private func item(for entry: MenuEntry) -> NSMenuItem {
        switch entry {
        case .separator:
            return .separator()
        case .item(let action, let title, let checked, let enabled, let key):
            let item = ActionItem(title: title, action: #selector(runMenuAction(_:)), keyEquivalent: key?.key ?? "")
            item.menuAction = action
            item.target = self
            item.state = checked ? .on : .off
            item.isEnabled = enabled
            item.entryEnabled = enabled
            if let key { item.keyEquivalentModifierMask = key.modifiers }
            return item
        case .submenu(let title, let enabled, let items):
            let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            let sub = NSMenu(title: title)
            fill(sub, items)
            item.submenu = sub
            item.isEnabled = enabled
            return item
        }
    }

    private func label(_ track: Track) -> String {
        Strings.trackLabel(title: track.title, lang: track.lang, id: track.id)
    }

    private var seekStep: Int { Int(player()?.settings?.seekStepSecs ?? 5) }
    private var volumeStep: Double { Double(player()?.settings?.volumeStep ?? 5) }

    // MARK: Actions

    @objc private func showAbout(_ sender: Any?) { controls.showAbout() }
    /// The submenu's own item: it only needs an action so that it can be enabled and disabled.
    @objc private func openSubmenu(_ sender: Any?) {}
    @objc private func runMenuAction(_ sender: NSMenuItem) {
        guard let action = (sender as? ActionItem)?.menuAction else { return }
        switch action {
        case .audio(let id): pickAudio(id)
        case .subtitle(let id): pickSubtitle(id)
        case .loadSubtitles: loadSubtitles(nil)
        case .delayValue: break
        case .resetSubtitleDelay: controls.changeDelay(audio: false, step: nil)
        case .resetAudioDelay: controls.changeDelay(audio: true, step: nil)
        case .subtitleSize(let size): controls.changeSettings { $0.subtitleScale = size }
        case .toggleSubtitleBackground: controls.changeSettings { $0.subtitleBackground.toggle() }
        case .repeatMode(let mode): controls.setRepeat(mode)
        case .repeatAb: controls.cycleAbLoop()
        case .toggleShuffle: controls.toggleShuffle()
        case .openPlaylist: controls.togglePlaylist()
        case .toggleFillScreen: controls.toggleFillScreen()
        case .rotate(let degrees): controls.rotateVideo(degrees)
        case .outputDevice(let name): controls.chooseOutputDevice(name)
        case .toggleClearerDialogue: controls.toggleClearerDialogue()
        case .speed(let value): setSpeed(value)
        case .aspect(let choice): setAspect(choice)
        case .projection(let choice): controls.look.choose(choice)
        case .resetView: controls.look.resetView()
        case .toggleLevelHorizon: toggleLevelHorizon()
        case .screenshot: takeScreenshot(nil)
        case .toggleTopmost: toggleTopmost(nil)
        case .togglePip: togglePip(nil)
        case .openFile: openFile()
        case .openSettings: showSettings(nil)
        case .openAbout: showAbout(nil)
        case .openRecent(let url): openPath(url.path)
        case .clearRecents: recents.clear()
        case .castTo, .castStop, .castSearch, .toggleKeepSubStyle: controls.cast.run(action)
        case .speechToggle: controls.speech.toggleGeneration()
        case .spokenLanguage(let code): controls.speech.setSpokenLanguage(code)
        case .translateToggle: controls.speech.toggleTranslation()
        }
    }

    @objc private func cycleRepeat(_ sender: Any?) { controls.cycleRepeat() }
    @objc private func repeatAb(_ sender: Any?) { controls.cycleAbLoop() }
    @objc private func toggleShuffle(_ sender: Any?) { controls.toggleShuffle() }
    @objc private func showPlaylist(_ sender: Any?) { controls.togglePlaylist() }
    @objc private func toggleFillScreen(_ sender: Any?) { controls.toggleFillScreen() }
    @objc private func showSettings(_ sender: Any?) { controls.toggleSettings() }
    @objc private func showShortcuts(_ sender: Any?) { controls.toggleShortcuts() }
    @objc private func openDocument(_ sender: Any?) { openFile() }
    @objc private func closeWindow(_ sender: Any?) { window.performClose(nil) }

    @objc private func playPause(_ sender: Any?) { player()?.togglePause() }
    @objc private func seekForward(_ sender: Any?) { seek(Double(seekStep)) }
    @objc private func seekBack(_ sender: Any?) { seek(-Double(seekStep)) }
    @objc private func nextFile(_ sender: Any?) { player()?.stepFile(forward: true) }
    @objc private func previousFile(_ sender: Any?) { player()?.stepFile(forward: false) }
    @objc private func nextChapter(_ sender: Any?) { player()?.nextChapter() }
    @objc private func previousChapter(_ sender: Any?) { player()?.previousChapter() }
    @objc private func speedUp(_ sender: Any?) { setSpeed(controls.state.speed + 0.25) }
    @objc private func speedDown(_ sender: Any?) { setSpeed(controls.state.speed - 0.25) }
    @objc private func speedReset(_ sender: Any?) { setSpeed(1) }
    @objc private func volumeUp(_ sender: Any?) { setVolume(controls.state.volume + volumeStep) }
    @objc private func volumeDown(_ sender: Any?) { setVolume(controls.state.volume - volumeStep) }
    @objc private func toggleFullscreen(_ sender: Any?) { window.toggleFullScreen(nil) }

    @objc private func toggleMute(_ sender: Any?) {
        let muted = !controls.state.muted
        player()?.setMuted(muted)
        controls.osd(muted ? Strings.muted : Strings.unmuted)
    }

    private func pickAudio(_ id: Int64) {
        player()?.selectAudio(id)
        if let track = controls.info?.tracks.first(where: { $0.id == id }) { controls.osd(Strings.audioTrack(label(track))) }
    }

    private func pickSubtitle(_ id: Int64?) {
        player()?.selectSubtitle(id)
        if let id, let track = controls.info?.tracks.first(where: { $0.id == id }) {
            controls.osd(Strings.subtitleTrack(label(track)))
        } else {
            controls.osd(Strings.subtitlesOff)
        }
    }

    private func setAspect(_ choice: AspectChoice) {
        guard !controls.isAudio else { return }
        aspect = choice
        let ratio = choice.ratio
        player()?.run("aspect ratio") { try $0.setAspectOverride(ratio: ratio) }
        controls.osd(Strings.aspectRatio(choice.label))
    }

    @objc private func togglePip(_ sender: Any?) { controls.togglePip() }

    private var isTopmost: Bool { window.level == .floating }

    @objc private func toggleTopmost(_ sender: Any?) {
        window.level = isTopmost ? .normal : .floating
    }

    @objc private func loadSubtitles(_ sender: Any?) {
        let panel = NSOpenPanel()
        panel.message = Strings.loadSubtitlesMessage
        panel.allowedContentTypes = SubtitleFiles.extensions.compactMap { UTType(filenameExtension: $0) }
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        // Not modal: playback keeps running while the panel is open.
        panel.begin { [weak self] response in
            guard response == .OK, let url = panel.url else { return }
            self?.player()?.addSubtitleFile(url.path) { error in
                if let error { Log.error("subtitles: \(error)") }
                self?.controls.osd(error == nil ? Strings.subtitlesLoaded : Strings.subtitlesFailed)
            }
        }
    }

    @objc private func takeScreenshot(_ sender: Any?) {
        guard !controls.isAudio else { return }
        let dir = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Pictures/Lanterna", isDirectory: true)
        let title = WindowTitle.make(mediaTitle: controls.info?.title, path: controls.info?.path)
        let name = ScreenshotName.make(title: title, date: Date())
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        } catch {
            Log.error("screenshot folder: \(error)")
            controls.osd(Strings.screenshotFailed)
            return
        }
        player()?.screenshot(to: dir.appendingPathComponent(name).path) { [weak self] error in
            if let error { Log.error("screenshot: \(error)") }
            self?.controls.osd(error == nil ? Strings.screenshotSaved : Strings.screenshotFailed)
        }
    }

    private func seek(_ seconds: Double) {
        player()?.seekRelative(seconds)
        controls.osd(Strings.seekOffset(seconds))
    }

    /// "Level horizon": flips the setting (the core levels the picture again at once and the choice is saved).
    private func toggleLevelHorizon() {
        guard let player = player(), var settings = player.settings else { return }
        settings.levelHorizon.toggle()
        player.updateSettings(settings)
    }

    private func setSpeed(_ speed: Double) {
        let clamped = min(max(speed, 0.25), 4)
        player()?.setSpeed(clamped)
        controls.osd(Strings.speed(clamped))
    }

    private func setVolume(_ volume: Double) {
        let clamped = min(max(volume, 0), 100)
        player()?.setVolume(clamped)
        controls.osd(Strings.volume(clamped))
    }
}

/// Subtitle file extensions the "Carica sottotitoli…" panel offers.
enum SubtitleFiles {
    static let extensions = ["srt", "ass", "ssa", "sub", "vtt", "idx", "sup"]
}
