import AppKit
import LanternaCore

/// The painted part of a panel that the core runs through a `PanelBridge`: the pointer and the keys go to the bridge,
/// the scene it gives back after each input is what is painted and what VoiceOver is told. The subclasses paint.
class BridgedPanelContentView: NSView {
    private(set) var bridge: PanelBridge
    private(set) var scene: PanelScene
    /// What the user did: a changed value or a request to close.
    var onOutcome: ((PanelOutcome) -> Void)?

    override var isFlipped: Bool { true }

    init(bridge: PanelBridge) {
        self.bridge = bridge
        scene = bridge.scene()
        super.init(frame: .zero)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    // MARK: What it shows

    /// The panel opens again: nothing of the last time is left.
    func reset(bridge: PanelBridge) {
        self.bridge = bridge
        scene = bridge.scene()
        needsDisplay = true
        NSAccessibility.post(element: self, notification: .layoutChanged)
    }

    /// Takes the scene after an input or after new rows were given to the bridge.
    func reload() {
        let before = scene
        scene = bridge.scene()
        guard scene != before else { return }
        needsDisplay = true
        if before.items.map(\.id) != scene.items.map(\.id) || before.items.map(\.value) != scene.items.map(\.value) {
            NSAccessibility.post(element: self, notification: .layoutChanged)
        }
    }

    /// Does what an input came to: the bridge has changed, so the scene is read first.
    func apply(_ outcome: PanelOutcome) {
        reload()
        if outcome != .none { onOutcome?(outcome) }
    }

    /// A key; the panel is not a responder, the controller hands the keys over.
    func handle(key: PanelKeyInput) { apply(bridge.key(key: key)) }

    // MARK: Pointer

    private func point(_ event: NSEvent) -> CGPoint { convert(event.locationInWindow, from: nil) }

    override func mouseMoved(with event: NSEvent) {
        let at = point(event)
        if bridge.pointerMove(x: Double(at.x), y: Double(at.y), inside: true) { reload() }
    }

    override func mouseExited(with event: NSEvent) {
        let at = point(event)
        if bridge.pointerMove(x: Double(at.x), y: Double(at.y), inside: false) { reload() }
    }

    override func mouseDown(with event: NSEvent) {
        let at = point(event)
        bridge.pointerDown(x: Double(at.x), y: Double(at.y))
        reload()
    }

    override func mouseDragged(with event: NSEvent) {
        let at = point(event)
        if bridge.pointerMove(x: Double(at.x), y: Double(at.y), inside: bounds.contains(at)) { reload() }
    }

    override func mouseUp(with event: NSEvent) {
        let at = point(event)
        apply(bridge.pointerUp(x: Double(at.x), y: Double(at.y)))
    }

    override func scrollWheel(with event: NSEvent) {
        guard scene.maxScroll > 0 else { return }
        let delta = event.hasPreciseScrollingDeltas ? event.scrollingDeltaY : event.scrollingDeltaY * 12
        let at = point(event)
        bridge.wheel(x: Double(at.x), y: Double(at.y), delta: Double(-delta))
        reload()
    }

    // MARK: VoiceOver

    override func accessibilityChildren() -> [Any]? {
        scene.items.compactMap { item -> ActionAccessibilityElement? in
            guard let role = item.role else { return nil }
            let press: (() -> Void)? = item.enabled && role != .text ? { [weak self] in self?.press(item.id) } : nil
            return panelElement(
                role: role.accessibility, label: item.name, rect: CGRect(item.visible ?? item.rect), value: value(of: item),
                enabled: item.enabled, press: press)
        }
    }

    private func press(_ id: Int32) {
        apply(bridge.press(id: id))
        needsDisplay = true
    }

    /// A switch and a choice say whether they are on; the rest says its words, if it has some.
    private func value(of item: PanelItem) -> Any? {
        switch item.kind {
        case .segment(_, let selected): selected ? 1 : 0
        case .toggle(let on, _): on ? 1 : 0
        default: item.value.isEmpty ? nil : item.value
        }
    }
}

extension PanelRole {
    var accessibility: NSAccessibility.Role {
        switch self {
        case .text: .staticText
        case .button: .button
        case .radio: .radioButton
        case .checkBox: .checkBox
        }
    }
}
