import AppKit

/// What the pointer handling of a painted panel needs from its model: the part under the pointer, the part being
/// pressed, and the scroll range.
protocol PanelPointerModel {
    associatedtype Part: Equatable
    var hot: Part? { get set }
    var pressed: Part? { get set }
    var maxScroll: CGFloat { get }
    func hit(_ x: CGFloat, _ y: CGFloat) -> Part?
    mutating func scrollBy(_ delta: CGFloat)
}

/// Keys the panels with a Swift model (About, Shortcuts) react to.
enum SettingsKey: Equatable {
    case left, right, up, down
    case tab(backwards: Bool)
    case activate
}

extension AboutPanelModel: PanelPointerModel {}
extension PlaylistPanelModel: PanelPointerModel {}
extension ShortcutsPanelModel: PanelPointerModel {}

/// The painted part of a side panel and its pointer events: hover and press follow the pointer, a press released on
/// the part it started on activates it, and the wheel scrolls. The panels differ in what activating does and in
/// when they tell assistive technology about a change; the subclasses say so through the hooks below.
class PaintedPanelContentView<Model: PanelPointerModel>: NSView {
    var model: Model

    override var isFlipped: Bool { true }

    init(model: Model) {
        self.model = model
        super.init(frame: .zero)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    // MARK: Hooks

    /// A press was released on the part it started on.
    func activate(_ part: Model.Part) {}

    /// The pointer went down (before the pressed part is recorded).
    func pointerWillPress() {}

    /// Whether releasing the pointer tells assistive technology that the layout changed.
    var refreshesAccessibilityAfterRelease: Bool { false }

    /// Whether scrolling with the wheel tells assistive technology that the layout changed.
    var refreshesAccessibilityAfterScroll: Bool { true }

    func refreshAccessibility() {
        NSAccessibility.post(element: self, notification: .layoutChanged)
    }

    // MARK: Pointer

    private func hit(_ event: NSEvent) -> Model.Part? {
        let p = convert(event.locationInWindow, from: nil)
        return model.hit(p.x, p.y)
    }

    override func mouseMoved(with event: NSEvent) {
        let part = hit(event)
        guard part != model.hot, model.pressed == nil else { return }
        model.hot = part
        needsDisplay = true
    }

    override func mouseExited(with event: NSEvent) {
        guard model.hot != nil else { return }
        model.hot = nil
        needsDisplay = true
    }

    override func mouseDown(with event: NSEvent) {
        pointerWillPress()
        model.pressed = hit(event)
        needsDisplay = true
    }

    override func mouseDragged(with event: NSEvent) {
        // The pressed part stays pressed; releasing away from it does nothing.
        let part = hit(event)
        let hot = part == model.pressed ? part : nil
        if hot != model.hot {
            model.hot = hot
            needsDisplay = true
        }
    }

    override func mouseUp(with event: NSEvent) {
        guard let pressed = model.pressed else { return }
        model.pressed = nil
        let part = hit(event)
        model.hot = part
        if part == pressed { activate(pressed) }
        needsDisplay = true
        if refreshesAccessibilityAfterRelease { refreshAccessibility() }
    }

    override func scrollWheel(with event: NSEvent) {
        guard model.maxScroll > 0 else { return }
        let delta = event.hasPreciseScrollingDeltas ? event.scrollingDeltaY : event.scrollingDeltaY * 12
        model.scrollBy(-delta)
        model.hot = hit(event)
        needsDisplay = true
        if refreshesAccessibilityAfterScroll { refreshAccessibility() }
    }
}
