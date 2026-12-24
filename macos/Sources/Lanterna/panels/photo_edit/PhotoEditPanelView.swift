import AppKit
import LanternaCore

/// What the panel of the photo editor does with the pointer and with assistive technology. The controller of the editor
/// does it; points are in the coordinates of the panel.
protocol PhotoEditPanelInput: AnyObject {
    func panelPressed(at point: CGPoint, doubleClick: Bool)
    func panelPointerMoved(to point: CGPoint, inside: Bool)
    func panelReleased(at point: CGPoint)
    /// Scrolls down by `points`.
    func panelScrolled(by points: CGFloat)
    /// Assistive technology uses the part with this number. Whether it is there to be used.
    func press(part: Int32) -> Bool
    func setValue(_ value: Double, ofPart part: Int32) -> Bool
    func focus(part: Int32) -> Bool
}

/// The panel of the photo editor. The core decides what it holds and where; this paints it. Built when the editor is
/// first opened.
final class PhotoEditPanelView: GlassPanelView {
    let content: PhotoEditContentView

    init(view: EditorView) {
        let content = PhotoEditContentView(view: view)
        self.content = content
        super.init(content: content, accessibilityLabel: PhotoEditPanelView.title(of: view))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    private static func title(of view: EditorView) -> String {
        view.parts.first { $0.kind == .title }?.name ?? ""
    }

    /// The editor opens again: nothing of the last time is left.
    func reset(view: EditorView) {
        setAccessibilityLabel(Self.title(of: view))
        content.reset(view: view)
    }

    func show(_ view: EditorView) {
        setAccessibilityLabel(Self.title(of: view))
        content.show(view)
    }
}

/// The painted part of the panel, its pointer events and its accessibility elements.
final class PhotoEditContentView: NSView {
    weak var input: PhotoEditPanelInput?
    private(set) var shown: EditorView
    /// The part whose name shows under the pointer, and the one it is about to show for.
    private(set) var tip: Int32?
    private var tipFor: Int32?
    private var tipTimer: Timer?
    /// The accessibility elements by the number of their part: the same one stands for a part as long as it is there.
    var elements: [Int32: PhotoEditElement] = [:]

    override var isFlipped: Bool { true }

    init(view: EditorView) {
        shown = view
        super.init(frame: .zero)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit { tipTimer?.invalidate() }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    // MARK: What it shows

    func reset(view: EditorView) {
        hideTip()
        shown = view
        elements = [:]
        needsDisplay = true
        NSAccessibility.post(element: self, notification: .layoutChanged)
    }

    func show(_ view: EditorView) {
        let before = shown
        shown = view
        waitForTip(view.parts.first { $0.hovered && $0.mayNeedTip }?.id)
        needsDisplay = true
        tellChanges(since: before)
    }

    // MARK: The name under the pointer

    /// Hides the name that shows, and shows the one of `part` after a moment. Nothing changes while the pointer stays
    /// on the same part.
    private func waitForTip(_ part: Int32?) {
        guard part != tipFor else { return }
        hideTip()
        tipFor = part
        guard part != nil else { return }
        let timer = Timer(timeInterval: Theme.barTooltipDelay, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.showTip() }
        }
        RunLoop.main.add(timer, forMode: .common)
        tipTimer = timer
    }

    private func showTip() {
        tipTimer = nil
        tip = tipFor
        needsDisplay = true
    }

    /// A press or a key: the name goes, and does not come back until the pointer is on another part.
    func hideTip() {
        tipTimer?.invalidate()
        tipTimer = nil
        guard tip != nil else { return }
        tip = nil
        needsDisplay = true
    }

    // MARK: Pointer

    private func point(_ event: NSEvent) -> CGPoint { convert(event.locationInWindow, from: nil) }

    override func mouseMoved(with event: NSEvent) { input?.panelPointerMoved(to: point(event), inside: true) }
    override func mouseExited(with event: NSEvent) { input?.panelPointerMoved(to: point(event), inside: false) }

    override func mouseDown(with event: NSEvent) {
        hideTip()
        // Every second press of a quick row is a double one.
        input?.panelPressed(at: point(event), doubleClick: event.clickCount > 0 && event.clickCount.isMultiple(of: 2))
    }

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
