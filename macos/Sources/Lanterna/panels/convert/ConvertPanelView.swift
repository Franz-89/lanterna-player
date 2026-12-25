import AppKit
import LanternaCore

/// What the conversion panel does with the pointer and with assistive technology. `ConvertController` does it; points
/// are in the coordinates of the panel.
protocol ConvertPanelInput: AnyObject {
    func panelPointerMoved(to point: CGPoint, inside: Bool)
    func panelPressed(at point: CGPoint)
    func panelReleased(at point: CGPoint)
    /// Scrolls down by `points`.
    func panelScrolled(by points: CGFloat)
    /// Assistive technology presses the part with this id. Whether it is there to be used.
    func press(part: String) -> Bool
    func focus(part: String) -> Bool
}

/// The panel of the file conversion, in the settings' place. The core decides what it holds and where; this paints it.
final class ConvertPanelView: GlassPanelView {
    let content: ConvertContentView

    init(scene: ConvertScene) {
        let content = ConvertContentView(scene: scene)
        self.content = content
        super.init(content: content, accessibilityLabel: scene.title)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// The panel opens again: nothing of the last time is left.
    func reset(scene: ConvertScene) {
        setAccessibilityLabel(scene.title)
        content.reset(scene: scene)
    }

    func show(_ scene: ConvertScene) {
        setAccessibilityLabel(scene.title)
        content.show(scene)
    }
}

/// The painted part of the panel, its pointer events and its accessibility elements.
final class ConvertContentView: NSView {
    weak var input: ConvertPanelInput?
    private(set) var shown: ConvertScene
    /// The accessibility elements by the id of their part or block: the same one stands for it as long as it is there.
    var elements: [String: ConvertElement] = [:]
    /// The list of the failed files.
    var failures: ConvertElement?

    override var isFlipped: Bool { true }

    init(scene: ConvertScene) {
        shown = scene
        super.init(frame: .zero)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    func reset(scene: ConvertScene) {
        shown = scene
        elements = [:]
        failures = nil
        needsDisplay = true
        NSAccessibility.post(element: self, notification: .layoutChanged)
    }

    func show(_ scene: ConvertScene) {
        guard scene != shown else { return }
        let before = shown
        shown = scene
        needsDisplay = true
        tellChanges(since: before)
    }

    // MARK: Pointer

    private func point(_ event: NSEvent) -> CGPoint { convert(event.locationInWindow, from: nil) }

    override func mouseMoved(with event: NSEvent) { input?.panelPointerMoved(to: point(event), inside: true) }
    override func mouseExited(with event: NSEvent) { input?.panelPointerMoved(to: point(event), inside: false) }
    override func mouseDown(with event: NSEvent) { input?.panelPressed(at: point(event)) }

    override func mouseDragged(with event: NSEvent) {
        let at = point(event)
        input?.panelPointerMoved(to: at, inside: bounds.contains(at))
    }

    override func mouseUp(with event: NSEvent) { input?.panelReleased(at: point(event)) }

    override func scrollWheel(with event: NSEvent) {
        let delta = event.hasPreciseScrollingDeltas ? event.scrollingDeltaY : event.scrollingDeltaY * 12
        if delta != 0 { input?.panelScrolled(by: -delta) }
    }
}
