import AppKit
import LanternaCore

/// Opens and closes the settings panel and connects it to the player: builds the rows from the current
/// settings, applies each change at once (the core re-applies what it can to the playing file and keeps the
/// rest for the next one, and the file is written), plays the 260 ms fade and slide, and routes the keys and
/// the clicks outside the panel while it is open. The panel itself is built the first time it opens.
///
/// The About panel uses the same overlay slot: opening one while the other is shown swaps the content in place
/// (the panel stays open, no new animation), and closing, the keys and the outside click work for both.
final class SettingsController: NSObject {
    private unowned let window: PlayerWindow
    private let player: () -> PlayerController?
    private var panel: SettingsPanelView?
    private var aboutPanel: AboutPanelView?
    private var shortcutsPanel: ShortcutsPanelView?
    private var playlistPanel: PlaylistPanelView?
    /// The app's resources folder, where `Licenses` lives.
    private let resources: URL?
    private var link: CADisplayLink?
    private var animation: (from: Double, to: Double, start: CFTimeInterval)?

    enum Content { case settings, about, shortcuts, playlist }

    private(set) var isOpen = false
    /// What the open (or closing) panel shows.
    private(set) var content: Content = .settings
    /// 0 hidden, 1 shown: opacity, slide and the width taken from the video area.
    private(set) var progress: Double = 0

    var onProgress: ((CGFloat) -> Void)?
    /// Called when the panel opens or starts to close.
    var onOpenChanged: ((Bool) -> Void)?
    /// Called after the user picked another interface language (already saved in the settings).
    var onLanguageChanged: (() -> Void)?
    /// Called after a setting changed and was saved, with the row that changed.
    var onSettingChanged: ((SettingsRowID) -> Void)?
    /// The summary of the online translation service and the bytes the speech models use, for their rows.
    var speechRows: (() -> (summary: String, bytes: UInt64))?
    /// A button of an action row was pressed.
    var onAction: ((SettingsRowID) -> Void)?
    /// A row of the playlist panel was chosen: its index and the file it held when it was shown.
    var onPlayPlaylistItem: ((Int, String) -> Void)?

    init(window: PlayerWindow, player: @escaping () -> PlayerController?, resources: URL? = Bundle.main.resourceURL) {
        self.window = window
        self.player = player
        self.resources = resources
        super.init()
    }

    private var host: NSView? { window.contentView }

    /// The settings shortcut: closes the settings, or shows them (also over the About panel).
    func toggle() {
        if isOpen, content == .settings { close() } else { open() }
    }

    /// The panel the user sees now.
    private var activeView: NSView? {
        switch content {
        case .settings: panel
        case .about: aboutPanel
        case .shortcuts: shortcutsPanel
        case .playlist: playlistPanel
        }
    }

    /// Whether the shown panel takes its width from the video area. The wide shortcuts panel covers the video instead.
    var reservesSpace: Bool { content != .shortcuts }

    /// Whether the playlist is what the open panel shows.
    var playlistOpen: Bool { isOpen && content == .playlist }

    /// F1 and the Help item: shows the keyboard shortcuts, or closes them when they are shown.
    func toggleShortcuts() {
        if isOpen, content == .shortcuts { close() } else { openShortcuts() }
    }

    func open() {
        guard let host, let settings = player()?.settings else { return }
        if isOpen, content == .settings { return }
        content = .settings
        aboutPanel?.isHidden = true
        shortcutsPanel?.isHidden = true
        playlistPanel?.isHidden = true
        let wasOpen = isOpen
        isOpen = true
        let height = SettingsLayout.panelFrame(client: host.bounds.size).height
        let model = SettingsPanelModel(rows: rows(for: settings), height: height)
        let view: SettingsPanelView
        if let panel {
            view = panel
            view.reset(model: model)
        } else {
            view = SettingsPanelView(model: model)
            view.onOutcome = { [weak self] in self?.apply($0) }
            host.addSubview(view)
            panel = view
        }
        view.isHidden = false
        place(view)
        if !wasOpen {
            onOpenChanged?(true)
            animate(to: 1)
        } else {
            onProgress?(CGFloat(progress))
        }
        window.makeFirstResponder(nil)
    }

    /// The "Informazioni su Lanterna" entries: shows the About panel (over the settings when they are open).
    func openAbout() {
        guard let host else { return }
        if isOpen, content == .about { return }
        panel?.isHidden = true
        shortcutsPanel?.isHidden = true
        playlistPanel?.isHidden = true
        let wasOpen = isOpen
        content = .about
        isOpen = true
        let height = SettingsLayout.panelFrame(client: host.bounds.size).height
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
        let model = AboutPanelModel(version: version, content: AboutContent.load(resources: resources), height: height)
        let view: AboutPanelView
        if let aboutPanel {
            view = aboutPanel
            view.reset(model: model)
        } else {
            view = AboutPanelView(model: model)
            view.onOutcome = { [weak self] in self?.apply($0) }
            host.addSubview(view)
            aboutPanel = view
        }
        view.isHidden = false
        place(view)
        if !wasOpen {
            onOpenChanged?(true)
            animate(to: 1)
        } else {
            onProgress?(CGFloat(progress))
        }
        window.makeFirstResponder(nil)
    }

    /// The "Scorciatoie da tastiera" entries: shows the shortcuts panel (over the settings or the About panel when open).
    func openShortcuts() {
        guard let host else { return }
        if isOpen, content == .shortcuts { return }
        panel?.isHidden = true
        aboutPanel?.isHidden = true
        playlistPanel?.isHidden = true
        let wasOpen = isOpen
        content = .shortcuts
        isOpen = true
        let client = host.bounds.size
        let model = ShortcutsPanelModel(
            groups: ShortcutGroups.from(KeyBindings.all), width: ShortcutsPanelModel.width(forClient: client.width),
            height: SettingsLayout.panelFrame(client: client).height, measure: ShortcutsPanelView.measure)
        let view: ShortcutsPanelView
        if let shortcutsPanel {
            view = shortcutsPanel
            view.reset(model: model)
        } else {
            view = ShortcutsPanelView(model: model)
            view.onOutcome = { [weak self] in self?.apply($0) }
            host.addSubview(view)
            shortcutsPanel = view
        }
        view.isHidden = false
        place(view)
        if !wasOpen {
            onOpenChanged?(true)
            animate(to: 1)
        } else {
            onProgress?(CGFloat(progress))
        }
        window.makeFirstResponder(nil)
    }

    /// Ctrl+P (⌘P) and the Playlist menu item: shows the playlist, or closes it when it is shown.
    func togglePlaylist(paths: [String], current: Int) {
        if isOpen, content == .playlist { close() } else { openPlaylist(paths: paths, current: current) }
    }

    /// Shows the playlist panel (over the settings, About or shortcuts panel when open); it takes the settings' place.
    func openPlaylist(paths: [String], current: Int) {
        guard let host, !paths.isEmpty else { return }
        if isOpen, content == .playlist { return }
        panel?.isHidden = true
        aboutPanel?.isHidden = true
        shortcutsPanel?.isHidden = true
        let wasOpen = isOpen
        content = .playlist
        isOpen = true
        let client = host.bounds.size
        let model = PlaylistPanelModel(
            width: PlaylistPanelModel.width(forClient: client.width), height: SettingsLayout.panelFrame(client: client).height,
            paths: paths, current: current)
        let view: PlaylistPanelView
        if let playlistPanel {
            view = playlistPanel
            view.reset(model: model)
        } else {
            view = PlaylistPanelView(model: model)
            view.onOutcome = { [weak self] in self?.apply($0) }
            host.addSubview(view)
            playlistPanel = view
        }
        view.isHidden = false
        place(view)
        if !wasOpen {
            onOpenChanged?(true)
            animate(to: 1)
        } else {
            onProgress?(CGFloat(progress))
        }
        window.makeFirstResponder(nil)
    }

    /// The playlist or the playing file changed while the panel is open.
    func updatePlaylist(paths: [String], current: Int) {
        guard playlistOpen else { return }
        playlistPanel?.update(paths: paths, current: current)
    }

    func close() {
        guard isOpen else { return }
        isOpen = false
        onOpenChanged?(false)
        animate(to: 0)
    }

    /// The interface language changed: the panels that exist are redrawn in the new language.
    func languageChanged() {
        if let panel, let settings = player()?.settings { panel.refreshLanguage(rows: rows(for: settings)) }
        aboutPanel?.refreshLanguage()
        playlistPanel?.refreshLanguage()
        // The shortcuts are worded again in the new language.
        if shortcutsPanel != nil { rebuildShortcuts() }
    }

    /// The panel's lines depend on the language: make the model again for the open panel.
    private func rebuildShortcuts() {
        guard let host, let view = shortcutsPanel else { return }
        let client = host.bounds.size
        view.reset(model: ShortcutsPanelModel(
            groups: ShortcutGroups.from(KeyBindings.all), width: ShortcutsPanelModel.width(forClient: client.width),
            height: SettingsLayout.panelFrame(client: client).height, measure: ShortcutsPanelView.measure))
        place(view)
    }

    /// The window changed size: the panel keeps its inset from the right and fills the height.
    func windowResized() {
        let height = SettingsLayout.panelFrame(client: host?.bounds.size ?? .zero).height
        if let panel {
            panel.setHeight(height)
            place(panel)
        }
        if let aboutPanel {
            aboutPanel.setHeight(height)
            place(aboutPanel)
        }
        if let shortcutsPanel {
            shortcutsPanel.setSize(width: ShortcutsPanelModel.width(forClient: host?.bounds.width ?? 0), height: height)
            place(shortcutsPanel)
        }
        if let playlistPanel {
            playlistPanel.setSize(width: PlaylistPanelModel.width(forClient: host?.bounds.width ?? 0), height: height)
            place(playlistPanel)
        }
    }

    // MARK: Events

    /// A key while the panel is open. Returns whether the panel took it: Tab, the arrows, Space and Return move
    /// and change values, Esc closes; everything else keeps its normal meaning.
    func handleKey(_ event: NSEvent) -> Bool {
        guard isOpen else { return false }
        guard event.modifierFlags.intersection([.command, .control, .option]).isEmpty else { return false }
        if content == .about { return handleAboutKey(event) }
        if content == .shortcuts { return handleShortcutsKey(event) }
        if content == .playlist { return handlePlaylistKey(event) }
        guard let panel else { return false }
        switch event.keyCode {
        case 53: close()
        case 48: panel.handle(key: .tab(backwards: event.modifierFlags.contains(.shift)))
        case 123: panel.handle(key: .left)
        case 124: panel.handle(key: .right)
        case 125: panel.handle(key: .down)
        case 126: panel.handle(key: .up)
        case 49, 36, 76: panel.handle(key: .activate)
        default: return false
        }
        return true
    }

    private func handleShortcutsKey(_ event: NSEvent) -> Bool {
        guard let shortcuts = shortcutsPanel else { return false }
        switch event.keyCode {
        case 53, 122: close()
        case 48: shortcuts.handle(key: .tab(backwards: event.modifierFlags.contains(.shift)))
        case 123: shortcuts.handle(key: .left)
        case 124: shortcuts.handle(key: .right)
        case 125: shortcuts.handle(key: .down)
        case 126: shortcuts.handle(key: .up)
        case 49, 36, 76: shortcuts.handle(key: .activate)
        case 116: shortcuts.handle(scroll: .page(-1))
        case 121: shortcuts.handle(scroll: .page(1))
        case 115: shortcuts.handle(scroll: .home)
        case 119: shortcuts.handle(scroll: .end)
        default: return false
        }
        return true
    }

    /// Arrows and Page keys move through the files, Home and End go to the ends, Esc closes. Return and Space
    /// play the row only once the focus ring is showing: before that Space keeps toggling pause.
    private func handlePlaylistKey(_ event: NSEvent) -> Bool {
        guard let list = playlistPanel else { return false }
        let key: PlaylistKey
        switch event.keyCode {
        case 53:
            if !event.isARepeat { close() }
            return true
        case 126: key = .line(-1)
        case 125: key = .line(1)
        case 116: key = .page(-1)
        case 121: key = .page(1)
        case 115: key = .home
        case 119: key = .end
        case 48: key = .tab(backwards: event.modifierFlags.contains(.shift))
        case 49, 36, 76:
            guard list.model.focusVisible else { return false }
            if event.isARepeat { return true }
            key = .activate
        default: return false
        }
        if event.isARepeat, case .tab = key { return true }
        list.handle(key: key)
        return true
    }

    private func handleAboutKey(_ event: NSEvent) -> Bool {
        guard let about = aboutPanel else { return false }
        switch event.keyCode {
        case 53: close()
        case 48: about.handle(key: .tab(backwards: event.modifierFlags.contains(.shift)))
        case 123: about.handle(key: .left)
        case 124: about.handle(key: .right)
        case 125: about.handle(key: .down)
        case 126: about.handle(key: .up)
        case 49, 36, 76: about.handle(key: .activate)
        case 116: about.handle(scroll: .page(-1))
        case 121: about.handle(scroll: .page(1))
        case 115: about.handle(scroll: .home)
        case 119: about.handle(scroll: .end)
        default: return false
        }
        return true
    }

    /// A click on the video outside the panel closes it and does nothing else (the traffic lights keep working).
    func handleOutsideClick(_ event: NSEvent) -> Bool {
        guard isOpen, let panel = activeView else { return false }
        if panel.bounds.contains(panel.convert(event.locationInWindow, from: nil)) { return false }
        // The traffic lights belong to the window frame: close, minimise and fullscreen keep working.
        if Self.isOnWindowButton(event.locationInWindow, in: window) { return false }
        close()
        return true
    }

    private static func isOnWindowButton(_ point: NSPoint, in window: NSWindow) -> Bool {
        [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton].contains { kind in
            guard let button = window.standardWindowButton(kind) else { return false }
            return button.convert(button.bounds, to: nil).insetBy(dx: -4, dy: -4).contains(point)
        }
    }

    private func rows(for settings: Settings) -> [SettingsRow] {
        let extras = speechRows?()
        return SettingsRows.rows(for: settings, serviceSummary: extras?.summary ?? "", speechBytes: extras?.bytes ?? 0)
    }

    /// Draws the rows again with the current summary and space (the service was set up, the models were deleted).
    func refreshSpeechRows() {
        guard let panel, let settings = player()?.settings else { return }
        panel.refreshLanguage(rows: rows(for: settings))
    }

    private func apply(_ outcome: SettingsOutcome) {
        switch outcome {
        case .none: break
        case .close: close()
        case .changed(let change) where change.row == .translationService || change.row == .speechSpace:
            onAction?(change.row)
        case .changed(let change):
            guard let player = player(), var settings = player.settings else { return }
            if SettingsRows.apply(change, to: &settings) {
                player.updateSettings(settings)
                if change.row == .uiLanguage { onLanguageChanged?() }
                onSettingChanged?(change.row)
            }
        }
    }

    private func apply(_ outcome: PlaylistOutcome) {
        switch outcome {
        case .none: break
        case .close: close()
        case .play(let index, let path): onPlayPlaylistItem?(index, path)
        }
    }

    private func apply(_ outcome: ShortcutsOutcome) {
        if outcome == .close { close() }
    }

    private func apply(_ outcome: AboutOutcome) {
        switch outcome {
        case .none: break
        case .close: close()
        case .openLicences:
            if let folder = resources?.appendingPathComponent(AboutContent.folderName, isDirectory: true) { NSWorkspace.shared.open(folder) }
        case .openNotices:
            if let file = resources?.appendingPathComponent(AboutContent.folderName).appendingPathComponent(AboutContent.noticesName),
                FileManager.default.fileExists(atPath: file.path)
            {
                NSWorkspace.shared.open(file)
            }
        }
    }

    // MARK: Motion

    /// Puts the panel where it belongs for the current progress.
    private func place(_ view: NSView) {
        guard let host else { return }
        let width = (view as? ShortcutsPanelView)?.model.width ?? (view as? PlaylistPanelView)?.model.width ?? Theme.settingsW
        var frame = SettingsLayout.panelFrame(client: host.bounds.size, width: width)
        frame.origin.x += SettingsLayout.slide(progress: progress)
        if !host.isFlipped { frame.origin.y = host.bounds.height - frame.maxY }
        view.frame = frame
        view.alphaValue = CGFloat(progress)
    }

    private func animate(to target: Double) {
        animation = (progress, target, CACurrentMediaTime())
        guard link == nil, let created = host?.displayLink(target: self, selector: #selector(tick(_:))) else {
            finish(target)
            return
        }
        created.add(to: .main, forMode: .common)
        link = created
    }

    @objc private func tick(_ link: CADisplayLink) {
        guard let animation else { return stop() }
        let linear = min((CACurrentMediaTime() - animation.start) / Theme.settingsFade, 1)
        let eased = animation.from + (animation.to - animation.from) * Motion.easeOutCubic(linear)
        setProgress(eased)
        if linear >= 1 { finish(animation.to) }
    }

    private func finish(_ target: Double) {
        setProgress(target)
        animation = nil
        stop()
        if target == 0 {
            panel?.isHidden = true
            aboutPanel?.isHidden = true
            shortcutsPanel?.isHidden = true
            playlistPanel?.isHidden = true
        }
    }

    private func stop() {
        link?.invalidate()
        link = nil
    }

    private func setProgress(_ value: Double) {
        progress = value
        if let view = activeView { place(view) }
        onProgress?(CGFloat(value))
    }
}
