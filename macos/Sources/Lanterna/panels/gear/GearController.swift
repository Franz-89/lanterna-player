import AppKit
import LanternaCore

/// Where the gear panel gets what it lists and how a choice is run: the menu bar owns both (the same entries and
/// actions as its menus).
struct GearSource {
    var state: () -> MenuState
    var run: (MenuAction) -> Void
}

/// Opens and closes the gear panel above the bar, and routes its keys and the clicks outside it. The panel fades
/// in over 260 ms (it does not slide, and it takes no room from the video). Built the first time it opens.
final class GearController: NSObject {
    unowned let window: PlayerWindow
    private let source: () -> GearSource?
    /// The bar's frame in the host view (top-left origin) and the load of the open file.
    private let barFrame: () -> CGRect
    private let loadID: () -> Int?
    private(set) var panel: GearPanelView?
    private var link: CADisplayLink?
    private var animation: (from: Double, to: Double, start: CFTimeInterval)?
    private(set) var progress: Double = 0
    private(set) var isOpen = false
    /// What the panel showed last, to rebuild it only when something it lists changed.
    private var status: Status?
    /// When the state was last read for `status`. The state is a long list to build (the labelled tracks, the chapters,
    /// the cast, sleep and intro states) and the player reports many times a second, so a plain refresh reads it at most
    /// every `minInterval`; the timer of the series refreshes the panel every quarter second, so a change shows at once
    /// enough.
    private var lastRead: CFTimeInterval = 0
    private var trailing: DispatchWorkItem?
    private static let minInterval: CFTimeInterval = 0.2

    /// Called when the panel opens (`true`) or starts to close (`false`); on closing, whether the keyboard
    /// ring was showing.
    var onOpenChanged: ((Bool, _ keyboardFocus: Bool) -> Void)?

    private struct Status: Equatable {
        var speed: Double
        var audio: Int64?
        var subtitle: Int64?
        var secondary: Int64?
        var original: Int64?
        var speech: SpeechMenuState
        var chapter: UInt32?
        var sleep: SleepMenuState
        var casting: Bool
        /// The ids of the audio and subtitle tracks: a track replaced by another keeps the count.
        var tracks: [Int64]
        var rotation: UInt32
        var projection: ProjectionOverride?
        var slideshowInterval: UInt32
        /// The layers of a 3D model that are on: they change from the keys and the menu while the panel is open.
        var modelLayers: [ModelLayer]
        var loading: Bool
    }

    init(window: PlayerWindow, source: @escaping () -> GearSource?, barFrame: @escaping () -> CGRect, loadID: @escaping () -> Int?) {
        self.window = window
        self.source = source
        self.barFrame = barFrame
        self.loadID = loadID
        super.init()
    }

    private var host: NSView? { window.contentView }

    // MARK: Opening and closing

    func toggle(page: GearPage = .root, byKeyboard: Bool) {
        if isOpen { close() } else { open(page: page, byKeyboard: byKeyboard) }
    }

    func open(page: GearPage = .root, byKeyboard: Bool) {
        guard !isOpen, let host, let source = source(), loadID() != nil else { return }
        let state = source.state()
        var model = GearPanelModel(state: state, maxHeight: maxHeight(in: host), focusVisible: byKeyboard)
        model.width = width(in: host)
        if page != .root { model.openSubpanel(page, state) }
        status = makeStatus(state)
        lastRead = CACurrentMediaTime()
        if let panel {
            panel.reset(model: model)
        } else {
            let view = GearPanelView(model: model)
            view.state = { [weak self] in self?.source()?.state() ?? MenuState() }
            view.onOutcome = { [weak self] in self?.apply($0) }
            host.addSubview(view)
            panel = view
        }
        guard let panel else { return }
        isOpen = true
        panel.isHidden = false
        place(panel)
        onOpenChanged?(true, byKeyboard)
        animate(to: 1)
        NSAccessibility.post(element: panel, notification: .layoutChanged)
    }

    func close() {
        guard isOpen else { return }
        isOpen = false
        let keyboard = panel?.model.focusVisible ?? false
        panel?.content.model.pressed = nil
        onOpenChanged?(false, keyboard)
        animate(to: 0)
    }

    // MARK: State

    private func makeStatus(_ s: MenuState) -> Status {
        Status(
            speed: s.speed, audio: s.audioCurrent, subtitle: s.subtitleCurrent, secondary: s.secondary.current,
            original: s.secondary.original, speech: s.speech, chapter: s.chapterCurrent, sleep: s.sleep, casting: s.cast.casting,
            tracks: s.audio.map(\.id) + s.subtitles.map(\.id), rotation: s.rotation, projection: s.projection,
            slideshowInterval: s.slideshowIntervalSecs, modelLayers: s.model?.layers ?? [], loading: s.loading)
    }

    /// Something the panel lists may have changed (the player's state or the track list): the rows are rebuilt when
    /// it did, and the panel closes when another file loaded.
    func refresh(force: Bool = false) {
        guard isOpen, let panel, let source = source() else { return }
        if panel.model.isStale(current: loadID()) { return close() }
        let clock = CACurrentMediaTime()
        guard force || clock - lastRead >= Self.minInterval else {
            scheduleTrailingRefresh(after: Self.minInterval - (clock - lastRead))
            return
        }
        trailing?.cancel()
        trailing = nil
        lastRead = clock
        let state = source.state()
        let now = makeStatus(state)
        guard force || now != status else { return }
        status = now
        panel.update(state: state)
        if panel.model.maxHeight != maxHeight(in: host) { windowResized() }
        place(panel)
    }

    /// The refresh that was held back runs once the interval is over, so the last change of a burst is shown even when
    /// nothing else reports (a paused video, two key presses close together).
    private func scheduleTrailingRefresh(after delay: CFTimeInterval) {
        guard trailing == nil else { return }
        let item = DispatchWorkItem { [weak self] in
            self?.trailing = nil
            self?.refresh()
        }
        trailing = item
        DispatchQueue.main.asyncAfter(deadline: .now() + delay + 0.01, execute: item)
    }

    func languageChanged() { refresh(force: true) }

    /// The window changed size: the panel keeps its place above the bar and the room above it.
    func windowResized() {
        guard let panel, let host else { return }
        panel.setSize(width: width(in: host), maxHeight: maxHeight(in: host))
        place(panel)
    }

    private func apply(_ outcome: GearOutcome) {
        switch outcome {
        case .none, .navigated: place(panel)
        case .close: close()
        case .pick(let action):
            guard let panel, !panel.model.isStale(current: loadID()) else { return close() }
            close()
            source()?.run(action)
        case .switch(let action):
            // The panel stays: the action runs, then the rows are listed again in place (the keyboard stays on the row) and
            // a screen reader is told the new state.
            guard let panel, !panel.model.isStale(current: loadID()) else { return close() }
            source()?.run(action)
            refresh(force: true)
            panel.content.refreshAccessibility()
        }
    }

    private func place(_ view: NSView?) {
        guard let view = view as? GearPanelView, let host else { return }
        let bar = barFrame()
        let inset = Theme.settingsInset
        let width = view.model.width
        let height = view.model.height
        let x = min(max(bar.maxX - width, inset), max(host.bounds.width - inset - width, inset)).rounded()
        var y = max(bar.minY - Theme.gearGap - height, inset).rounded()
        if !host.isFlipped { y = host.bounds.height - y - height.rounded() }
        view.frame = CGRect(x: x, y: y, width: width, height: height.rounded())
        view.alphaValue = CGFloat(progress)
    }

    private func width(in host: NSView) -> CGFloat { CGFloat(gearWidth(clientW: Float(host.bounds.width))) }

    /// The tallest the panel gets: 70 % of the window, and never above the top margin.
    private func maxHeight(in host: NSView?) -> CGFloat {
        guard let host else { return 0 }
        let aboveBar = max(barFrame().minY - Theme.gearGap - Theme.settingsInset, 0)
        return min(host.bounds.height * Theme.gearMaxHFraction, aboveBar)
    }

    // MARK: Events

    /// A key while the panel is open. Returns whether the panel took it: Tab, the arrows, Space, Return, Backspace,
    /// Page keys, Home and End; Esc steps back or closes. Everything else keeps its normal meaning.
    func handleKey(_ event: NSEvent) -> Bool {
        guard isOpen, let panel else { return false }
        guard event.modifierFlags.intersection([.command, .control, .option]).isEmpty else { return false }
        let repeating = event.isARepeat
        let key: GearKey
        switch event.keyCode {
        case 53: key = .escape
        case 51: key = .back
        case 123: key = .left
        case 124: key = .right
        case 125: key = .down
        case 126: key = .up
        case 48: key = .tab(backwards: event.modifierFlags.contains(.shift))
        case 49, 36, 76: key = .activate
        case 116: key = .scroll(.page(-1))
        case 121: key = .scroll(.page(1))
        case 115: key = .scroll(.home)
        case 119: key = .scroll(.end)
        default: return false
        }
        // Only the arrows and the scroll keys repeat.
        if repeating, ![.left, .down, .up].contains(key), !isScroll(key) { return true }
        panel.handle(key: key)
        return true
    }

    private func isScroll(_ key: GearKey) -> Bool {
        if case .scroll = key { return true }
        return false
    }

    /// A click outside the panel closes it. A left click is then spent (the traffic lights keep working); a right
    /// click goes on to open the context menu.
    func handleOutsideClick(_ event: NSEvent) -> Bool {
        guard isOpen, let panel else { return false }
        if panel.bounds.contains(panel.convert(event.locationInWindow, from: nil)) { return false }
        if SettingsController.isOnWindowButton(event.locationInWindow, in: window) { return false }
        close()
        return SettingsController.isSpentByClosing(event)
    }

    // MARK: Motion

    private func animate(to target: Double) {
        animation = (progress, target, CACurrentMediaTime())
        // A running fade only changes direction.
        if link != nil { return }
        // A window nobody sees has no frames to fade over.
        guard host?.window?.isVisible == true, let created = host?.displayLink(target: self, selector: #selector(tick(_:))) else {
            finish(target)
            return
        }
        created.add(to: .main, forMode: .common)
        link = created
    }

    @objc private func tick(_ link: CADisplayLink) {
        guard let animation else { return stop() }
        let linear = min((CACurrentMediaTime() - animation.start) / Theme.settingsFade, 1)
        setProgress(animation.from + (animation.to - animation.from) * Motion.easeOutCubic(linear))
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
        panel?.alphaValue = CGFloat(value)
    }
}
