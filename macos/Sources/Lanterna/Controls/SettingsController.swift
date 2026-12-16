import AppKit

/// Opens and closes the settings panel and connects it to the player: builds the rows from the current
/// settings, applies each change at once (the core re-applies what it can to the playing file and keeps the
/// rest for the next one, and the file is written), plays the 260 ms fade and slide, and routes the keys and
/// the clicks outside the panel while it is open. The panel itself is built the first time it opens.
final class SettingsController: NSObject {
    private unowned let window: PlayerWindow
    private let player: () -> PlayerController?
    private var panel: SettingsPanelView?
    private var link: CADisplayLink?
    private var animation: (from: Double, to: Double, start: CFTimeInterval)?

    private(set) var isOpen = false
    /// 0 hidden, 1 shown: opacity, slide and the width taken from the video area.
    private(set) var progress: Double = 0

    var onProgress: ((CGFloat) -> Void)?
    /// Called when the panel opens or starts to close.
    var onOpenChanged: ((Bool) -> Void)?

    init(window: PlayerWindow, player: @escaping () -> PlayerController?) {
        self.window = window
        self.player = player
        super.init()
    }

    private var host: NSView? { window.contentView }

    func toggle() {
        if isOpen { close() } else { open() }
    }

    func open() {
        guard !isOpen, let host, let settings = player()?.settings else { return }
        isOpen = true
        let height = SettingsLayout.panelFrame(client: host.bounds.size).height
        let model = SettingsPanelModel(rows: SettingsRows.rows(for: settings), height: height)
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
        onOpenChanged?(true)
        animate(to: 1)
        window.makeFirstResponder(nil)
    }

    func close() {
        guard isOpen else { return }
        isOpen = false
        onOpenChanged?(false)
        animate(to: 0)
    }

    /// The window changed size: the panel keeps its inset from the right and fills the height.
    func windowResized() {
        guard let panel else { return }
        panel.setHeight(SettingsLayout.panelFrame(client: host?.bounds.size ?? .zero).height)
        place(panel)
    }

    // MARK: Events

    /// A key while the panel is open. Returns whether the panel took it: Tab, the arrows, Space and Return move
    /// and change values, Esc closes; everything else keeps its normal meaning.
    func handleKey(_ event: NSEvent) -> Bool {
        guard isOpen, let panel else { return false }
        guard event.modifierFlags.intersection([.command, .control, .option]).isEmpty else { return false }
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

    /// A click on the video outside the panel closes it and does nothing else (the traffic lights keep working).
    func handleOutsideClick(_ event: NSEvent) -> Bool {
        guard isOpen, let panel else { return false }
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

    private func apply(_ outcome: SettingsOutcome) {
        switch outcome {
        case .none: break
        case .close: close()
        case .changed(let change):
            guard let player = player(), var settings = player.settings else { return }
            if SettingsRows.apply(change, to: &settings) { player.updateSettings(settings) }
        }
    }

    // MARK: Motion

    /// Puts the panel where it belongs for the current progress.
    private func place(_ view: SettingsPanelView) {
        guard let host else { return }
        var frame = SettingsLayout.panelFrame(client: host.bounds.size)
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
        if target == 0 { panel?.isHidden = true }
    }

    private func stop() {
        link?.invalidate()
        link = nil
    }

    private func setProgress(_ value: Double) {
        progress = value
        if let panel { place(panel) }
        onProgress?(CGFloat(value))
    }
}
