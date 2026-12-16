import AppKit
import LanternaCore
import UniformTypeIdentifiers

/// The menu bar: builds the menus (Italian text from `Strings`), enables and disables the items from
/// the playback state (`MenuRules`), keeps the track submenus current and runs the commands.
final class MainMenu: NSObject, NSMenuItemValidation, NSMenuDelegate {
    private final class CommandItem: NSMenuItem {
        var command: MenuCommand?
    }

    /// A radio item of the 360 submenu: the mode it selects (`nil`: automatic).
    private final class ProjectionItem: NSMenuItem {
        var choice: ProjectionOverride?
    }

    private unowned let window: PlayerWindow
    private let controls: ControlsController
    private let player: () -> PlayerController?
    private let openFile: () -> Void
    private let audioMenu = NSMenu(title: Strings.audioTracks)
    private let subtitleMenu = NSMenu(title: Strings.subtitlesMenu)

    init(window: PlayerWindow, controls: ControlsController, player: @escaping () -> PlayerController?, openFile: @escaping () -> Void) {
        self.window = window
        self.controls = controls
        self.player = player
        self.openFile = openFile
        super.init()
    }

    // MARK: Building

    func install() {
        let main = NSMenu()
        main.addItem(submenu(Strings.appName) { menu in
            add(menu, Strings.about, #selector(showAbout(_:)), command: .about)
            menu.addItem(.separator())
            add(menu, Strings.settings, #selector(showSettings(_:)), ",", command: .settings)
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
            add(menu, Strings.open, #selector(openDocument(_:)), "o", command: .open)
            menu.addItem(.separator())
            add(menu, Strings.close, #selector(closeWindow(_:)), "w", command: .close)
        })
        main.addItem(submenu(Strings.playbackMenu) { menu in
            add(menu, Strings.play, #selector(playPause(_:)), " ", command: .playPause, bare: true)
            menu.addItem(.separator())
            add(menu, Strings.seekForward(5), #selector(seekForward(_:)), arrow(NSRightArrowFunctionKey), command: .seekForward, bare: true)
            add(menu, Strings.seekBack(5), #selector(seekBack(_:)), arrow(NSLeftArrowFunctionKey), command: .seekBack, bare: true)
            menu.addItem(.separator())
            add(menu, Strings.nextFile, #selector(nextFile(_:)), command: .nextFile)
            add(menu, Strings.previousFile, #selector(previousFile(_:)), command: .previousFile)
            menu.addItem(.separator())
            add(menu, Strings.nextChapter, #selector(nextChapter(_:)), arrow(NSPageDownFunctionKey), command: .nextChapter, bare: true)
            add(menu, Strings.previousChapter, #selector(previousChapter(_:)), arrow(NSPageUpFunctionKey), command: .previousChapter, bare: true)
            menu.addItem(.separator())
            add(menu, Strings.speedUp, #selector(speedUp(_:)), "]", command: .speedUp, bare: true)
            add(menu, Strings.speedDown, #selector(speedDown(_:)), "[", command: .speedDown, bare: true)
            add(menu, Strings.speedNormal, #selector(speedReset(_:)), "\u{8}", command: .speedReset, bare: true)
        })
        let audio = NSMenuItem(title: Strings.audioTracks, action: nil, keyEquivalent: "")
        audio.submenu = audioMenu
        audioMenu.delegate = self
        main.addItem(submenu(Strings.audioMenu) { menu in
            menu.addItem(audio)
            menu.addItem(.separator())
            add(menu, Strings.volumeUp, #selector(volumeUp(_:)), arrow(NSUpArrowFunctionKey), command: .volumeUp, bare: true)
            add(menu, Strings.volumeDown, #selector(volumeDown(_:)), arrow(NSDownArrowFunctionKey), command: .volumeDown, bare: true)
            add(menu, Strings.muteItem, #selector(toggleMute(_:)), command: .mute)
        })
        let subtitles = submenu(Strings.subtitlesMenu) { _ in }
        subtitles.submenu = subtitleMenu
        subtitleMenu.delegate = self
        main.addItem(subtitles)
        main.addItem(submenu(Strings.videoMenu) { menu in
            let full = add(menu, Strings.fullscreen, #selector(toggleFullscreen(_:)), "f", command: .fullscreen)
            full.keyEquivalentModifierMask = [.command, .control]
            let shot = add(menu, Strings.screenshot, #selector(takeScreenshot(_:)), "s", command: .screenshot)
            shot.keyEquivalentModifierMask = [.command, .shift]
            menu.addItem(.separator())
            add360(to: menu)
        })
        let windowMenu = submenu(Strings.windowMenu) { menu in
            menu.addItem(withTitle: Strings.minimize, action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
            menu.addItem(withTitle: Strings.zoom, action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
            menu.addItem(.separator())
            menu.addItem(withTitle: Strings.bringAllToFront, action: #selector(NSApplication.arrangeInFront(_:)), keyEquivalent: "")
        }
        main.addItem(windowMenu)
        let help = submenu(Strings.helpMenu) { _ in }
        main.addItem(help)
        NSApp.mainMenu = main
        NSApp.windowsMenu = windowMenu.submenu
        NSApp.helpMenu = help.submenu
    }

    /// "Video a 360°": the mode for the current file (radio items) and "Ripristina vista".
    private func add360(to menu: NSMenu) {
        let parent = CommandItem(title: Strings.menu360, action: #selector(openSubmenu(_:)), keyEquivalent: "")
        parent.command = .projectionMenu
        parent.target = self
        let sub = NSMenu(title: Strings.menu360)
        sub.autoenablesItems = true
        let mono = StereoLayout.mono
        let modes: [(String, ProjectionOverride?)] = [
            (Strings.projectionAuto, nil),
            (Strings.projectionOn, .equirectangular(stereo: mono)),
            (Strings.projectionOn180, .equirectangular180(stereo: mono)),
            (Strings.projectionOff, .flat),
        ]
        for (title, choice) in modes {
            let item = ProjectionItem(title: title, action: #selector(pickProjection(_:)), keyEquivalent: "")
            item.choice = choice
            item.target = self
            sub.addItem(item)
        }
        sub.addItem(.separator())
        let reset = CommandItem(title: Strings.resetView, action: #selector(resetView(_:)), keyEquivalent: "r")
        reset.command = .resetView
        reset.target = self
        reset.keyEquivalentModifierMask = []
        sub.addItem(reset)
        parent.submenu = sub
        menu.addItem(parent)
    }

    private func submenu(_ title: String, _ fill: (NSMenu) -> Void) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        let menu = NSMenu(title: title)
        menu.autoenablesItems = true
        fill(menu)
        item.submenu = menu
        return item
    }

    @discardableResult
    private func add(
        _ menu: NSMenu, _ title: String, _ action: Selector, _ key: String = "", command: MenuCommand, bare: Bool = false
    ) -> NSMenuItem {
        let item = CommandItem(title: title, action: action, keyEquivalent: key)
        item.command = command
        item.target = self
        // A bare key (arrows, Space, brackets) has no modifier; AppKit defaults to ⌘.
        if bare { item.keyEquivalentModifierMask = [] }
        menu.addItem(item)
        return item
    }

    private func arrow(_ key: Int) -> String { String(UnicodeScalar(UInt32(key)).map(Character.init) ?? " ") }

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
            playerWindowIsKey: NSApp.keyWindow === window)
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if let item = item as? ProjectionItem {
            item.state = controls.look.choice == item.choice ? .on : .off
            return MenuRules.isEnabled(.projectionMode, context)
        }
        guard let item = item as? CommandItem, let command = item.command else { return true }
        let context = context
        switch command {
        case .playPause: item.title = controls.state.paused ? Strings.play : Strings.pause
        case .seekForward: item.title = Strings.seekForward(seekStep)
        case .seekBack: item.title = Strings.seekBack(seekStep)
        case .fullscreen: item.title = window.styleMask.contains(.fullScreen) ? Strings.windowed : Strings.fullscreen
        case .mute: item.state = controls.state.muted ? .on : .off
        default: break
        }
        return MenuRules.isEnabled(command, context)
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        if menu === audioMenu { fillAudio() } else if menu === subtitleMenu { fillSubtitles() }
    }

    private func fillAudio() {
        audioMenu.removeAllItems()
        let tracks = controls.info?.tracks.filter { $0.kind == .audio } ?? []
        for track in tracks {
            let item = audioMenu.addItem(withTitle: label(track), action: #selector(pickAudio(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = NSNumber(value: track.id)
            item.state = controls.state.audioTrack == track.id ? .on : .off
        }
    }

    private func fillSubtitles() {
        subtitleMenu.removeAllItems()
        let hasMedia = controls.hasMedia
        let off = subtitleMenu.addItem(withTitle: Strings.subtitlesNone, action: #selector(pickSubtitle(_:)), keyEquivalent: "")
        off.target = self
        off.isEnabled = hasMedia
        off.state = hasMedia && controls.state.subtitleTrack == nil ? .on : .off
        for track in controls.info?.tracks.filter({ $0.kind == .subtitle }) ?? [] {
            let item = subtitleMenu.addItem(withTitle: label(track), action: #selector(pickSubtitle(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = NSNumber(value: track.id)
            item.state = controls.state.subtitleTrack == track.id ? .on : .off
        }
        subtitleMenu.addItem(.separator())
        add(subtitleMenu, Strings.loadSubtitles, #selector(loadSubtitles(_:)), command: .loadSubtitles)
    }

    private func label(_ track: Track) -> String {
        Strings.trackLabel(title: track.title, lang: track.lang, id: track.id)
    }

    private var seekStep: Int { Int(player()?.settings?.seekStepSecs ?? 5) }
    private var volumeStep: Double { Double(player()?.settings?.volumeStep ?? 5) }

    // MARK: Actions

    @objc private func showAbout(_ sender: Any?) { NSApp.orderFrontStandardAboutPanel(nil) }
    /// The submenu's own item: it only needs an action so that it can be enabled and disabled.
    @objc private func openSubmenu(_ sender: Any?) {}
    @objc private func pickProjection(_ sender: NSMenuItem) {
        guard let item = sender as? ProjectionItem else { return }
        controls.look.choose(item.choice)
    }
    @objc private func resetView(_ sender: Any?) { controls.look.resetView() }
    @objc private func showSettings(_ sender: Any?) { controls.toggleSettings() }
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

    @objc private func pickAudio(_ sender: NSMenuItem) {
        guard let id = (sender.representedObject as? NSNumber)?.int64Value else { return }
        player()?.selectAudio(id)
        if let track = controls.info?.tracks.first(where: { $0.id == id }) { controls.osd(Strings.audioTrack(label(track))) }
    }

    @objc private func pickSubtitle(_ sender: NSMenuItem) {
        let id = (sender.representedObject as? NSNumber)?.int64Value
        player()?.selectSubtitle(id)
        if let id, let track = controls.info?.tracks.first(where: { $0.id == id }) {
            controls.osd(Strings.subtitleTrack(label(track)))
        } else {
            controls.osd(Strings.subtitlesOff)
        }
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
