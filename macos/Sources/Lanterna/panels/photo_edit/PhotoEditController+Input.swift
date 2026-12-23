import AppKit
import LanternaCore

/// The pointer and the keys of the photo editor: over the panel, over the picture beside it, and from assistive
/// technology.
extension PhotoEditController: PhotoEditPanelInput {
    // MARK: The panel

    func panelPressed(at point: CGPoint, doubleClick: Bool) {
        guard let editor else { return }
        controls.clearBarFocus()
        editor.pointerDown(x: Double(point.x), y: Double(point.y), doubleClick: doubleClick)
        refresh()
    }

    func panelPointerMoved(to point: CGPoint, inside: Bool) {
        guard let editor else { return }
        if editor.pointerMove(x: Double(point.x), y: Double(point.y), inside: inside) { refresh() }
    }

    func panelReleased(at point: CGPoint) {
        guard let editor else { return }
        editor.pointerUp(x: Double(point.x), y: Double(point.y))
        refresh()
    }

    func panelScrolled(by points: CGFloat) {
        guard let editor else { return }
        editor.wheel(delta: Double(points))
        refresh()
    }

    // MARK: The picture

    /// The button went down on the picture, at `point` in pixels from its top left. Whether the editor takes it.
    func picturePressed(at point: ImagePoint) -> Bool {
        guard let editor else { return false }
        controls.settingsPanel?.photoEditPanel?.content.hideTip()
        holdsPicture = editor.pictureDown(x: point.x, y: point.y)
        refresh()
        return holdsPicture
    }

    func pictureDragged(to point: ImagePoint) {
        guard let editor, holdsPicture else { return }
        editor.pictureMove(x: point.x, y: point.y)
        refresh()
    }

    func pictureReleased() {
        guard holdsPicture else { return }
        holdsPicture = false
        editor?.pointerUp(x: 0, y: 0)
        refresh()
    }

    // MARK: The pointer's shape

    /// The pointer over the picture has the shape of what it would take hold of.
    func syncCursor() {
        let shape = cursorNow()
        if let shape {
            PhotoEditCursors.cursor(shape, held: holdsPicture).set()
        } else if hasCursor {
            NSCursor.arrow.set()
        }
        hasCursor = shape != nil
    }

    private func cursorNow() -> EditorCursor? {
        guard let editor, shown?.needsPicture == true, let content = controls.window.contentView else { return nil }
        let location = controls.window.mouseLocationOutsideOfEventStream
        let point = content.convert(location, from: nil)
        if !holdsPicture {
            guard controls.window.isKeyWindow, content.bounds.contains(point), !isOverPanel(location), !controls.isOverControls(location) else {
                return nil
            }
        }
        let place = ImageRules.physicalPoint(
            point, height: content.bounds.height, flipped: content.isFlipped, backingScale: controls.window.backingScaleFactor)
        return editor.pictureCursor(x: place.x, y: place.y)
    }

    private func isOverPanel(_ location: NSPoint) -> Bool {
        guard let panel = controls.settingsPanel?.photoEditPanel, !panel.isHidden else { return false }
        return panel.bounds.contains(panel.convert(location, from: nil))
    }

    // MARK: The keyboard

    /// A key of the window while the editor is open. False when it keeps its usual meaning.
    func handleKey(_ event: NSEvent) -> Bool {
        guard let editor, controls.window.attachedSheet == nil, !(controls.window.firstResponder is NSText) else { return false }
        controls.settingsPanel?.photoEditPanel?.content.hideTip()
        guard let key = Self.key(of: event) else { return false }
        let taken = editor.key(key: key, mods: KeyMap.mods(event.modifierFlags), repeating: event.isARepeat)
        guard taken else { return false }
        controls.clearBarFocus()
        refresh()
        endKeyRunLater()
        return true
    }

    /// Both keys that delete do the same here.
    private static func key(of event: NSEvent) -> ShortcutKey? {
        let forwardDelete: UInt16 = 117
        if event.keyCode == forwardDelete { return .backspace }
        return KeyMap.key(keyCode: event.keyCode, characters: event.charactersIgnoringModifiers)
    }

    /// A run of key presses on one part is one step to undo: it ends a moment after the last key.
    private func endKeyRunLater() {
        keyRun?.invalidate()
        keyRun = nil
        guard shown?.settles == true else { return }
        let timer = Timer(timeInterval: editKeyRun(), repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.settleKeys() }
        }
        RunLoop.main.add(timer, forMode: .common)
        keyRun = timer
    }

    private func settleKeys() {
        keyRun = nil
        guard let editor, shown?.settles == true else { return }
        editor.settle()
        refresh()
    }

    /// The editor closed: nothing is held, and the pointer has its usual shape.
    func endInput() {
        keyRun?.invalidate()
        keyRun = nil
        holdsPicture = false
        syncCursor()
    }

    // MARK: Assistive technology

    func press(part: Int32) -> Bool {
        guard let editor, editor.press(part: part) else { return false }
        refresh()
        return true
    }

    func setValue(_ value: Double, ofPart part: Int32) -> Bool {
        guard let editor, editor.setValue(part: part, value: value) else { return false }
        refresh()
        return true
    }

    func focus(part: Int32) -> Bool {
        guard let editor, editor.focusPart(part: part) else { return false }
        controls.clearBarFocus()
        refresh()
        return true
    }
}

/// The shapes of the pointer over the picture.
enum PhotoEditCursors {
    static func cursor(_ shape: EditorCursor, held: Bool) -> NSCursor {
        switch shape {
        case .move: held ? .closedHand : .openHand
        case .resizeX: .resizeLeftRight
        case .resizeY: .resizeUpDown
        case .resizeFalling: falling
        case .resizeRising: rising
        case .pick: .crosshair
        }
    }

    /// From the top left to the bottom right, and from the bottom left to the top right: the system offers no such
    /// pointer on every macOS the app runs on.
    private static let falling = diagonal(rising: false)
    private static let rising = diagonal(rising: true)

    private static func diagonal(rising: Bool) -> NSCursor {
        let side: CGFloat = 18
        let image = NSImage(size: NSSize(width: side, height: side), flipped: false) { _ in
            let low: CGFloat = 4, high = side - 4, head: CGFloat = 5
            func at(_ x: CGFloat, _ y: CGFloat) -> NSPoint { NSPoint(x: rising ? x : side - x, y: y) }
            let arrow = NSBezierPath()
            arrow.move(to: at(low, low))
            arrow.line(to: at(high, high))
            arrow.move(to: at(low + head, low))
            arrow.line(to: at(low, low))
            arrow.line(to: at(low, low + head))
            arrow.move(to: at(high - head, high))
            arrow.line(to: at(high, high))
            arrow.line(to: at(high, high - head))
            arrow.lineCapStyle = .round
            arrow.lineJoinStyle = .round
            arrow.lineWidth = 4
            NSColor.white.setStroke()
            arrow.stroke()
            arrow.lineWidth = 2
            NSColor.black.setStroke()
            arrow.stroke()
            return true
        }
        return NSCursor(image: image, hotSpot: NSPoint(x: side / 2, y: side / 2))
    }
}
