import AppKit
import LanternaCore

/// The panel under the compact player: paints what the core's snapshot says and hands the pointer to the
/// controller. Coordinates are the panel's own, with the origin at its top left.
final class TranscriptView: NSView {
    weak var owner: TranscriptController?
    private(set) var snapshot: TranscriptSnapshot?
    /// The stand-ins of what the panel draws, kept by part between the queries of assistive technology so that its
    /// cursor stays where it is.
    private var kept: [ElementKey: TranscriptElement] = [:]

    private enum ElementKey: Hashable {
        case part(TranscriptPart)
        case message
    }

    /// How far the fill of a row goes beyond its words, into the padding of the panel.
    private static let rowBleed: CGFloat = 6
    private static let rowRadius: CGFloat = 7
    /// Between the edge of a button and its words.
    private static let labelPad: CGFloat = 8

    override var isFlipped: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }

    init() {
        super.init(frame: .zero)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    func show(_ new: TranscriptSnapshot?) {
        let before = shape
        snapshot = new
        needsDisplay = true
        // Nobody asked for the parts: nobody has to hear about them.
        if !kept.isEmpty { _ = refreshElements() }
        if before != shape { NSAccessibility.post(element: self, notification: .layoutChanged) }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        owner?.resized()
    }

    // MARK: Painting

    override func draw(_ dirtyRect: NSRect) {
        guard let snapshot, let ctx = NSGraphicsContext.current?.cgContext else { return }
        drawRows(snapshot, ctx)
        drawNote(snapshot)
        drawButtons(snapshot, ctx)
    }

    private func drawRows(_ snapshot: TranscriptSnapshot, _ ctx: CGContext) {
        let list = CGRect(snapshot.list)
        ctx.saveGState()
        ctx.clip(to: list.insetBy(dx: -Self.rowBleed, dy: 0))
        for row in snapshot.rows {
            let frame = CGRect(row.frame)
            guard frame.intersects(list) else { continue }
            let fill = CGRect(
                x: frame.minX - Self.rowBleed, y: frame.minY + 1, width: frame.width + Self.rowBleed, height: max(frame.height - 2, 0))
            let part = TranscriptPart.line(index: row.index)
            if row.current {
                PanelPaint.fill(ctx, fill, radius: Self.rowRadius, Theme.warm.withAlphaComponent(0.16))
                PanelPaint.fill(
                    ctx, CGRect(x: fill.minX + 1, y: fill.minY + 5, width: 2, height: max(fill.height - 10, 0)), radius: 1, Theme.warm)
            }
            if let color = PanelPaint.highlight(pressed: snapshot.pressed == part, hovered: snapshot.hot == part) {
                PanelPaint.fill(ctx, fill, radius: Self.rowRadius, color)
            }
            PanelPaint.text(
                row.time, in: CGRect(row.timeFrame), font: TranscriptWords.textFont,
                color: row.current ? Theme.warm : Theme.textDim, alignment: .left, wrap: true)
            PanelPaint.text(
                row.text, in: CGRect(row.textFrame), font: TranscriptWords.textFont, color: Theme.text, alignment: .left, wrap: true)
            if let translation = row.translation, let place = row.translationFrame {
                PanelPaint.text(
                    translation, in: CGRect(place), font: TranscriptWords.textFont, color: Theme.textDim, alignment: .left, wrap: true)
            }
            if snapshot.focus == part {
                // Inside the row: the list is cut at its first and last line.
                PanelPaint.focus(ctx, fill.insetBy(dx: 3, dy: 2), radius: Self.rowRadius - 3)
            }
        }
        ctx.restoreGState()
        if let thumb = snapshot.thumb { PanelPaint.fill(ctx, CGRect(thumb), radius: 1.5, Theme.sliderBuffered) }
    }

    private func drawNote(_ snapshot: TranscriptSnapshot) {
        guard let note = snapshot.note else { return }
        let text = TranscriptWords.message(note.message)
        let frame = CGRect(note.frame)
        let font = TranscriptWords.textFont
        if snapshot.lines == 0 {
            // Wrapped, in the middle of the room the lines would have.
            let height = min(TranscriptWords.height(text, width: frame.width), frame.height)
            let middle = CGRect(x: frame.minX, y: frame.minY + (frame.height - height) / 2, width: frame.width, height: height)
            PanelPaint.text(text, in: middle, font: font, color: Theme.textDim, alignment: .center, wrap: true)
        } else {
            PanelPaint.text(text, in: frame, font: font, color: Theme.textDim, alignment: .left)
        }
    }

    private func drawButtons(_ snapshot: TranscriptSnapshot, _ ctx: CGContext) {
        let hairline = Theme.hairline(scale: window?.backingScaleFactor ?? 2)
        for button in snapshot.buttons {
            let frame = CGRect(button.frame)
            let radius = frame.height / 2
            PanelPaint.fill(ctx, frame, radius: radius, Theme.buttonBg)
            if button.on { PanelPaint.fill(ctx, frame, radius: radius, Theme.warm.withAlphaComponent(0.16)) }
            if button.enabled,
                let color = PanelPaint.highlight(pressed: snapshot.pressed == button.part, hovered: snapshot.hot == button.part) {
                PanelPaint.fill(ctx, frame, radius: radius, color)
            }
            PanelPaint.stroke(ctx, frame, radius: radius, width: hairline, Theme.buttonBorder)
            let color = !button.enabled ? Theme.textDim.withAlphaComponent(0.55) : button.on ? Theme.warm : Theme.text
            let box = frame.insetBy(dx: min(Self.labelPad, frame.width / 2), dy: 0)
            PanelPaint.text(
                TranscriptWords.drawn(button, spoken: snapshot.spoken, room: box.width), in: box,
                font: TranscriptWords.buttonFont, color: color, alignment: .center)
            if snapshot.focus == button.part { PanelPaint.focus(ctx, frame, radius: radius) }
        }
    }

    // MARK: Pointer (a press on the panel stays in it: it never drags the window or goes full screen)

    private func point(_ event: NSEvent) -> CGPoint { convert(event.locationInWindow, from: nil) }

    override func mouseMoved(with event: NSEvent) { owner?.pointer(at: point(event)) }
    override func mouseExited(with event: NSEvent) { owner?.pointer(at: nil) }
    override func mouseDown(with event: NSEvent) { owner?.press(at: point(event)) }
    override func mouseDragged(with event: NSEvent) { owner?.pointer(at: point(event)) }
    override func mouseUp(with event: NSEvent) { owner?.release(at: point(event)) }

    override func scrollWheel(with event: NSEvent) {
        // A wheel reports notches, a trackpad points; a positive delta goes towards the start of the text.
        let step: CGFloat = event.hasPreciseScrollingDeltas ? 1 : 54
        owner?.scroll(by: -event.scrollingDeltaY * step)
    }

    // MARK: Accessibility

    /// What exists in the panel: a change of it is a change of the accessibility tree.
    private var shape: [String] {
        guard let snapshot else { return [] }
        var parts: [String] = snapshot.rows.map { "\($0.index)" }
        parts += snapshot.buttons.map { "\($0.part)" }
        if snapshot.note != nil { parts.append("note") }
        return parts
    }

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .group }
    override func accessibilityLabel() -> String? { Strings.text(.transcript) }
    override func accessibilityChildren() -> [Any]? { refreshElements() }

    /// The element of the part with the keyboard, for a screen reader to follow it.
    func element(of part: TranscriptPart) -> NSAccessibilityElement? {
        _ = refreshElements()
        return kept[.part(part)]
    }

    /// Brings the stand-ins up to what the panel shows, in reading order.
    private func refreshElements() -> [TranscriptElement] {
        guard let snapshot else {
            kept = [:]
            return []
        }
        var now: [ElementKey: TranscriptElement] = [:]
        var order: [TranscriptElement] = []
        func add(_ key: ElementKey, _ part: TranscriptPart?, _ role: NSAccessibility.Role, _ label: String, _ rect: CGRect)
            -> TranscriptElement {
            let element = kept[key] ?? TranscriptElement(part: part, view: self)
            element.setAccessibilityParent(self)
            element.setAccessibilityFrame(screenFrame(of: rect))
            element.setAccessibilityRole(role)
            element.setAccessibilityLabel(label)
            // An element made in code is off until told: VoiceOver would call every line dimmed.
            element.setAccessibilityEnabled(true)
            element.showFocus(part != nil && snapshot.focus == part)
            now[key] = element
            order.append(element)
            return element
        }
        let list = CGRect(snapshot.list)
        for row in snapshot.rows {
            let part = TranscriptPart.line(index: row.index)
            let label = [row.time, row.text, row.translation].compactMap { $0 }.joined(separator: " ")
            // A line out of sight keeps its place at the edge of the list.
            var place = CGRect(row.frame).intersection(list)
            if place.isNull {
                place = CGRect(x: list.minX, y: CGRect(row.frame).minY < list.minY ? list.minY : list.maxY, width: list.width, height: 0)
            }
            let element = add(.part(part), part, .button, label, place)
            element.setAccessibilitySelected(row.current)
        }
        if let note = snapshot.note {
            let text = TranscriptWords.message(note.message)
            let element = add(.message, nil, .staticText, text, CGRect(note.frame))
            element.setAccessibilityValue(text)
        }
        for button in snapshot.buttons {
            let toggle = button.part == .showTranslations
            let element = add(
                .part(button.part), button.part, toggle ? .checkBox : .button,
                TranscriptWords.name(button, spoken: snapshot.spoken), CGRect(button.frame))
            element.setAccessibilityValue(toggle ? NSNumber(value: button.on ? 1 : 0) : nil)
            element.setAccessibilityEnabled(button.enabled)
            element.setAccessibilityHelp(button.whyOff)
        }
        kept = now
        return order
    }
}

/// The stand-in of one thing of the panel: it can be pressed and given the keyboard.
final class TranscriptElement: NSAccessibilityElement {
    private let part: TranscriptPart?
    private weak var view: TranscriptView?

    init(part: TranscriptPart?, view: TranscriptView) {
        self.part = part
        self.view = view
        super.init()
    }

    override func accessibilityPerformPress() -> Bool {
        guard let part else { return false }
        view?.owner?.activate(part)
        return true
    }

    override func setAccessibilityFocused(_ accessibilityFocused: Bool) {
        if accessibilityFocused, let part { view?.owner?.focus(part) }
    }

    /// Says where the panel's keyboard is, past the request above.
    func showFocus(_ focused: Bool) { super.setAccessibilityFocused(focused) }
}
