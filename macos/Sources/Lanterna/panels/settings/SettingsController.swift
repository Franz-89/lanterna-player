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
    unowned let window: PlayerWindow
    let player: () -> PlayerController?
    var panel: SettingsPanelView?
    var aboutPanel: AboutPanelView?
    var shortcutsPanel: ShortcutsPanelView?
    var playlistPanel: PlaylistPanelView?
    var photoEditPanel: PhotoEditPanelView?
    var convertPanel: ConvertPanelView?
    /// The app's resources folder, where `Licenses` lives.
    let resources: URL?
    private var link: CADisplayLink?
    private var animation: (from: Double, to: Double, start: CFTimeInterval)?

    enum Content { case settings, about, shortcuts, playlist, statistics, remote, imageInfo, photoEdit, convert }

    var isOpen = false
    /// What the open (or closing) panel shows.
    var content: Content = .settings
    /// 0 hidden, 1 shown: opacity, slide and the width taken from the video area.
    private(set) var progress: Double = 0

    var onProgress: ((CGFloat) -> Void)?
    /// Called when the panel opens or starts to close.
    var onOpenChanged: ((Bool) -> Void)?
    /// Called after the user picked another interface language (already saved in the settings).
    var onLanguageChanged: (() -> Void)?
    /// Whether the open file is a 3D model: the shortcuts panel lists the keys of what is open.
    var modelOpen: () -> Bool = { false }
    /// Called after a setting changed and was saved, with the row that changed.
    var onSettingChanged: ((RowId) -> Void)?
    /// The switch of the automatic translation was turned on or off. Told before the setting is saved.
    var onTranslateAuto: ((Bool) -> Void)?
    /// The bytes the speech models use, for their row.
    var speechRows: (() -> UInt64)?
    /// A button of an action row was pressed.
    var onAction: ((RowId) -> Void)?
    /// The statistics panel stopped being shown (closed, or another panel took its place): its readings stop.
    var onStatisticsLeft: (() -> Void)?
    /// The interface language changed while the statistics are shown: they are worded again.
    var onStatisticsLanguageChanged: (() -> Void)?
    /// The picture information stopped being shown (closed, or another panel took its place): nothing is read for it.
    var onImageInfoLeft: (() -> Void)?
    /// The interface language changed while the picture information is shown: its rows are worded again.
    var onImageInfoLanguageChanged: (() -> Void)?
    /// The photo editor stopped being shown without having closed itself (another panel took its place).
    var onPhotoEditLeft: (() -> Void)?
    /// The interface language changed while the phone remote panel is shown: its rows are worded again.
    var onRemoteLanguageChanged: (() -> Void)?
    /// The conversion panel stopped being shown: closed (`true`), or another panel took its place.
    var onConvertLeft: ((Bool) -> Void)?
    /// A key while the conversion panel is shown. Returns whether it took it.
    var onConvertKey: ((NSEvent) -> Bool)?
    /// The interface language changed while the conversion panel is shown, or with a session behind it.
    var onConvertLanguageChanged: (() -> Void)?
    /// A row of the playlist panel was chosen: its index and the file it held when it was shown.
    var onPlayPlaylistItem: ((Int, String) -> Void)?

    init(window: PlayerWindow, player: @escaping () -> PlayerController?, resources: URL? = Bundle.main.resourceURL) {
        self.window = window
        self.player = player
        self.resources = resources
        super.init()
    }

    var host: NSView? { window.contentView }

    /// The settings shortcut: closes the settings, or shows them (also over the About panel).
    func toggle() {
        if isOpen, content == .settings { close() } else { open() }
    }

    /// The panel the user sees now.
    private var activeView: NSView? {
        switch content {
        case .settings, .statistics, .remote, .imageInfo: panel
        case .about: aboutPanel
        case .shortcuts: shortcutsPanel
        case .playlist: playlistPanel
        case .photoEdit: photoEditPanel
        case .convert: convertPanel
        }
    }

    /// Whether the shown panel takes its width from the video area. The wide shortcuts panel covers the video instead.
    var reservesSpace: Bool { content != .shortcuts }

    /// Whether the bar gives way to the shown panel. It stays in use beside the photo editor.
    var dimsBar: Bool { content != .photoEdit }

    /// Whether the statistics are what the open panel shows.
    var statisticsOpen: Bool { isOpen && content == .statistics }

    /// Whether the picture information is what the open panel shows.
    var imageInfoOpen: Bool { isOpen && content == .imageInfo }

    /// Whether the phone remote control is what the open panel shows.
    var remoteOpen: Bool { isOpen && content == .remote }

    /// Whether the playlist is what the open panel shows.
    var playlistOpen: Bool { isOpen && content == .playlist }

    /// F1 and the Help item: shows the keyboard shortcuts, or closes them when they are shown.
    func toggleShortcuts() {
        if isOpen, content == .shortcuts { close() } else { openShortcuts() }
    }

    /// Shows the panel of `kind` in `host`, hiding the others: reuses the view kept in `slot` (`reset` gives it the new
    /// content) or builds one with `make`. The panel slides in when nothing was open; when another panel was open it
    /// takes its place at once.
    func presentPanel<View: NSView>(
        _ kind: Content, in host: NSView, slot: ReferenceWritableKeyPath<SettingsController, View?>, make: () -> View,
        reset: (View) -> Void
    ) {
        let existing = self[keyPath: slot]
        let leavesStatistics = isOpen && content == .statistics && kind != .statistics
        let leavesImageInfo = isOpen && content == .imageInfo && kind != .imageInfo
        let leavesPhotoEdit = isOpen && content == .photoEdit && kind != .photoEdit
        let leavesConvert = isOpen && content == .convert && kind != .convert
        defer {
            if leavesConvert { onConvertLeft?(false) }
            if leavesStatistics { onStatisticsLeft?() }
            if leavesImageInfo { onImageInfoLeft?() }
            if leavesPhotoEdit { onPhotoEditLeft?() }
        }
        for other in [panel, aboutPanel, shortcutsPanel, playlistPanel, photoEditPanel, convertPanel] as [NSView?] where other !== existing { other?.isHidden = true }
        let wasOpen = isOpen
        content = kind
        isOpen = true
        let view: View
        if let existing {
            view = existing
            reset(view)
        } else {
            view = make()
            host.addSubview(view)
            self[keyPath: slot] = view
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

    func open() {
        guard let host, let settings = player()?.settings else { return }
        if isOpen, content == .settings { return }
        let height = SettingsLayout.panelFrame(client: host.bounds.size).height
        let bridge = settingsBridge(for: settings, height: height)
        presentPanel(
            .settings, in: host, slot: \.panel,
            make: {
                let view = SettingsPanelView(bridge: bridge)
                view.onOutcome = { [weak self] in self?.apply($0) }
                return view
            },
            reset: { $0.reset(bridge: bridge) })
    }

    func close() {
        guard isOpen else { return }
        let wasStatistics = content == .statistics
        let wasImageInfo = content == .imageInfo
        let wasPhotoEdit = content == .photoEdit
        let wasConvert = content == .convert
        isOpen = false
        if wasConvert { onConvertLeft?(true) }
        if wasStatistics { onStatisticsLeft?() }
        if wasImageInfo { onImageInfoLeft?() }
        if wasPhotoEdit { onPhotoEditLeft?() }
        onOpenChanged?(false)
        animate(to: 0)
    }

    /// The interface language changed: the panels that exist are redrawn in the new language.
    func languageChanged() {
        if content == .statistics {
            onStatisticsLanguageChanged?()
        } else if content == .imageInfo {
            onImageInfoLanguageChanged?()
        } else if content == .remote {
            onRemoteLanguageChanged?()
        } else {
            refreshSpeechRows()
        }
        aboutPanel?.refreshLanguage()
        playlistPanel?.refreshLanguage()
        onConvertLanguageChanged?()
        // The shortcuts are worded again in the new language.
        if shortcutsPanel != nil { rebuildShortcuts() }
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
        if let convertPanel { place(convertPanel) }
        // The core lays its parts out again for the new height (`PhotoEditController.windowResized`,
        // `ConvertController.windowResized`).
        if let photoEditPanel { place(photoEditPanel) }
    }

    // MARK: Events

    /// A key while the panel is open. Returns whether the panel took it: Tab, the arrows, Space and Return move
    /// and change values, Esc closes; everything else keeps its normal meaning.
    func handleKey(_ event: NSEvent) -> Bool {
        // The photo editor has its own keys (`PhotoEditController.handleKey`).
        guard isOpen, content != .photoEdit else { return false }
        guard event.modifierFlags.intersection([.command, .control, .option]).isEmpty else { return false }
        if content == .convert { return onConvertKey?(event) ?? false }
        if content == .about { return handleAboutKey(event) }
        if content == .shortcuts { return handleShortcutsKey(event) }
        if content == .playlist { return handlePlaylistKey(event) }
        guard let panel else { return false }
        switch event.keyCode {
        // No row of the picture information takes the arrows: they step to another picture.
        case 123 where content == .imageInfo, 124 where content == .imageInfo: return false
        case 53: close()
        case 48: panel.handle(key: .tab(backwards: event.modifierFlags.contains(.shift)))
        case 123: panel.handle(key: .left)
        case 124: panel.handle(key: .right)
        case 125: panel.handle(key: .down)
        case 126: panel.handle(key: .up)
        case 49, 36, 76: panel.handle(key: .activate)
        case 116: panel.handle(key: .pageUp)
        case 121: panel.handle(key: .pageDown)
        case 115: panel.handle(key: .home)
        case 119: panel.handle(key: .end)
        default: return false
        }
        return true
    }

    /// A click on the video outside the panel closes it. A left click is then spent (the traffic lights keep working);
    /// a right click, also as Control-click, goes on to open the context menu.
    func handleOutsideClick(_ event: NSEvent) -> Bool {
        // The picture beside the photo editor is part of it.
        guard isOpen, content != .photoEdit, let panel = activeView else { return false }
        if panel.bounds.contains(panel.convert(event.locationInWindow, from: nil)) { return false }
        // The traffic lights belong to the window frame: close, minimise and fullscreen keep working.
        if Self.isOnWindowButton(event.locationInWindow, in: window) { return false }
        close()
        return Self.isSpentByClosing(event)
    }

    /// Whether the click that closed a panel does nothing else.
    static func isSpentByClosing(_ event: NSEvent) -> Bool {
        event.type == .leftMouseDown && !event.modifierFlags.contains(.control)
    }

    static func isOnWindowButton(_ point: NSPoint, in window: NSWindow) -> Bool {
        [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton].contains { kind in
            guard let button = window.standardWindowButton(kind) else { return false }
            return button.convert(button.bounds, to: nil).insetBy(dx: -4, dy: -4).contains(point)
        }
    }

    #if DEBUG
    func debugScroll(_ delta: CGFloat) { panel?.debugScroll(delta) }
    #endif

    func apply(_ outcome: PanelOutcome) {
        switch outcome {
        case .none: break
        case .close: close()
        case .changed(let row, _)
        where row == .speechSpace || row == .statisticsCopy || row == .remoteAddress || row == .remoteStop:
            onAction?(row)
        case .changed(let row, let index):
            guard let player = player(), let settings = player.settings,
                let changed = settingsAfterChoice(settings: settings, row: row, index: index)
            else { return }
            if row == .translateAuto { onTranslateAuto?(changed.translateAuto) }
            player.updateSettings(changed)
            if row == .uiLanguage { onLanguageChanged?() }
            onSettingChanged?(row)
        }
    }

    // MARK: Motion

    /// Puts the panel where it belongs for the current progress.
    func place(_ view: NSView) {
        guard let host else { return }
        let width = (view as? ShortcutsPanelView)?.model.width ?? (view as? PlaylistPanelView)?.model.width ?? Theme.settingsW
        var frame = SettingsLayout.panelFrame(client: host.bounds.size, width: width)
        frame.origin.x += SettingsLayout.slide(progress: progress)
        if !host.isFlipped { frame.origin.y = host.bounds.height - frame.maxY }
        view.frame = frame
        view.alphaValue = CGFloat(progress)
    }

    func animate(to target: Double) {
        animation = (progress, target, CACurrentMediaTime())
        // A fade that runs only changes direction; the next frame follows the new target from where it is.
        if link != nil { return }
        guard let created = host?.displayLink(target: self, selector: #selector(tick(_:))) else {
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
            photoEditPanel?.isHidden = true
            convertPanel?.isHidden = true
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
