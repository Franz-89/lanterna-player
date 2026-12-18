import AppKit
import LanternaCore

/// The dialog of the online translation service, laid out like the Windows one (`translation_dialog.rs`): a dark
/// 460 x 358 window over the player with the service, address, model and key, a status line, and the buttons Test,
/// Save and Cancel at the bottom. The key is kept in the Keychain; the work (test, save) runs off the main thread.
enum TranslationDialogLayout {
    static let width: CGFloat = 460, height: CGFloat = 358, margin: CGFloat = 22
    static let buttonW: CGFloat = 104, buttonH: CGFloat = 40, buttonGap: CGFloat = 8, buttonY: CGFloat = 296
    static let fieldH: CGFloat = 26
    static let background = NSColor(srgbRed: 0x08 / 255, green: 0x09 / 255, blue: 0x0c / 255, alpha: 1)
    static let editBackground = NSColor(srgbRed: 0x24 / 255, green: 0x20 / 255, blue: 0x1d / 255, alpha: 1)
    static let text = NSColor(srgbRed: 0xf2 / 255, green: 0xf2 / 255, blue: 0xf2 / 255, alpha: 1)
    static let good = NSColor(srgbRed: 0x7d / 255, green: 0xd8 / 255, blue: 0x8a / 255, alpha: 1)
    static let bad = NSColor(srgbRed: 0xff / 255, green: 0x8f / 255, blue: 0x8a / 255, alpha: 1)

    /// Test at the left edge; Save left of Cancel at the bottom right (as in the confirmation dialogs).
    static func buttonRects() -> [NSRect] {
        let cancel = NSRect(x: width - margin - buttonW, y: buttonY, width: buttonW, height: buttonH)
        let save = NSRect(x: cancel.minX - buttonGap - buttonW, y: buttonY, width: buttonW, height: buttonH)
        return [NSRect(x: margin, y: buttonY, width: buttonW, height: buttonH), save, cancel]
    }
}

/// A button drawn like the Windows ones: the primary one a honey pill with dark text, the others framed.
final class DialogButton: NSButton {
    var primary = false
    private var hot = false
    private var tracking: NSTrackingArea?

    override func updateTrackingAreas() {
        if let tracking { removeTrackingArea(tracking) }
        tracking = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeAlways], owner: self)
        addTrackingArea(tracking!)
        super.updateTrackingAreas()
    }
    override func mouseEntered(with event: NSEvent) { hot = true; needsDisplay = true }
    override func mouseExited(with event: NSEvent) { hot = false; needsDisplay = true }
    override var isEnabled: Bool { didSet { needsDisplay = true } }
    override var isHighlighted: Bool { didSet { needsDisplay = true } }

    override func draw(_ dirtyRect: NSRect) {
        let r = bounds.insetBy(dx: 0.5, dy: 0.5)
        let radius = primary ? r.height / 2 : Theme.controlRadius
        let path = NSBezierPath(roundedRect: r, xRadius: radius, yRadius: radius)
        if primary {
            (isHighlighted ? Theme.honey.blended(withFraction: 0.2, of: .black) ?? Theme.honey : Theme.honey).setFill()
            path.fill()
        } else {
            Theme.buttonBg.setFill()
            path.fill()
            if isHighlighted { Theme.pressedBg.setFill(); path.fill() } else if hot && isEnabled { Theme.hoverBg.setFill(); path.fill() }
            NSColor(white: 1, alpha: 0.16).setStroke()
            path.lineWidth = 1
            path.stroke()
        }
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        let font = NSFont.systemFont(ofSize: 14, weight: .semibold)
        let attrs: [NSAttributedString.Key: Any] = [
            .font: font, .paragraphStyle: style, .foregroundColor: primary ? Theme.ink : Theme.text,
        ]
        let line = NSAttributedString(string: title, attributes: attrs)
        let h = line.size().height
        line.draw(in: NSRect(x: 0, y: (bounds.height - h) / 2, width: bounds.width, height: h))
        if !isEnabled {
            TranslationDialogLayout.background.withAlphaComponent(0.62).setFill()
            NSBezierPath(roundedRect: bounds, xRadius: radius, yRadius: radius).fill()
        }
        if window?.firstResponder === self, TranslationDialogController.keyboardFocus {
            Theme.focusRing.setStroke()
            let ring = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), xRadius: radius, yRadius: radius)
            ring.lineWidth = 2
            ring.stroke()
        }
    }

    override var acceptsFirstResponder: Bool { isEnabled }
    override func accessibilityRole() -> NSAccessibility.Role? { .button }
    override func accessibilityLabel() -> String? { title }
}

/// A container whose origin is at the top left, so the layout reads like the Windows one.
private final class FlippedView: NSView {
    override var isFlipped: Bool { true }
}

private final class DialogPanel: NSPanel {
    var onCancel: (() -> Void)?
    override var canBecomeKey: Bool { true }
    override func cancelOperation(_ sender: Any?) { onCancel?() }
    override func sendEvent(_ event: NSEvent) {
        if event.type == .keyDown { TranslationDialogController.keyboardFocus = true }
        if event.type == .leftMouseDown { TranslationDialogController.keyboardFocus = false }
        super.sendEvent(event)
    }
}

final class TranslationDialogController: NSObject, NSTextFieldDelegate {
    nonisolated(unsafe) static var keyboardFocus = false

    private let speech: SpeechUI
    private let services: [OnlineService]
    private let panel: DialogPanel
    private let service = NSPopUpButton(frame: .zero, pullsDown: false)
    private let address = NSTextField(), model = NSTextField(), key = NSSecureTextField()
    private let status = NSTextField(labelWithString: "")
    private var buttons: [DialogButton] = []
    /// What the key field was filled for, the saved pair and its key.
    private var keyPair: String
    private let savedPair: String
    private let initialKey: String
    private var hintShown = false, keyWarning = false, testing = false, saving = false
    private var saved = false

    init(speech: SpeechUI, services: [OnlineService], initial: OnlineForm) {
        self.speech = speech
        self.services = services
        keyPair = speech.pair(initial)
        savedPair = keyPair
        initialKey = initial.key
        let l = TranslationDialogLayout.self
        panel = DialogPanel(
            contentRect: NSRect(x: 0, y: 0, width: l.width, height: l.height),
            styleMask: [.titled, .closable], backing: .buffered, defer: false)
        super.init()
        panel.title = Strings.text(.macTranslationDialogTitle)
        panel.appearance = NSAppearance(named: .darkAqua)
        panel.isReleasedWhenClosed = false
        panel.onCancel = { [weak self] in self?.close(save: false) }
        build(initial)
    }

    private func build(_ initial: OnlineForm) {
        let l = TranslationDialogLayout.self
        let content = FlippedView(frame: NSRect(x: 0, y: 0, width: l.width, height: l.height))
        content.wantsLayer = true
        content.layer?.backgroundColor = l.background.cgColor
        panel.contentView = content
        let inner = l.width - 2 * l.margin
        func label(_ key: Key, _ y: CGFloat) {
            let field = NSTextField(labelWithString: Strings.text(key))
            field.font = .systemFont(ofSize: 14)
            field.textColor = l.text
            field.frame = NSRect(x: l.margin, y: y, width: inner, height: 18)
            content.addSubview(field)
        }
        label(.macTranslationServiceLabel, 16)
        service.frame = NSRect(x: l.margin, y: 36, width: inner, height: l.fieldH)
        for s in services { service.addItem(withTitle: s.name) }
        if let i = services.firstIndex(where: { $0.id == initial.service }) { service.selectItem(at: i) }
        service.target = self
        service.action = #selector(serviceChosen)
        service.setAccessibilityLabel(Strings.text(.macTranslationServiceLabel))
        content.addSubview(service)
        label(.macTranslationAddressLabel, 74)
        label(.macTranslationModelLabel, 128)
        label(.macTranslationKeyLabel, 182)
        for (field, y, value, name) in [
            (address, CGFloat(94), initial.address, Key.macTranslationAddressLabel),
            (model, 148, initial.model, .macTranslationModelLabel),
            (key, 202, initial.key, .macTranslationKeyLabel),
        ] as [(NSTextField, CGFloat, String, Key)] {
            field.frame = NSRect(x: l.margin, y: y, width: inner, height: l.fieldH)
            field.stringValue = value
            field.font = .systemFont(ofSize: 14)
            field.textColor = l.text
            field.backgroundColor = l.editBackground
            field.drawsBackground = true
            field.isBezeled = true
            field.bezelStyle = .squareBezel
            field.focusRingType = .default
            field.cell?.usesSingleLineMode = true
            field.cell?.isScrollable = true
            field.delegate = self
            field.setAccessibilityLabel(Strings.text(name))
            content.addSubview(field)
        }
        status.frame = NSRect(x: l.margin, y: 240, width: inner, height: 40)
        status.font = .systemFont(ofSize: 14)
        status.textColor = l.text
        status.maximumNumberOfLines = 2
        status.lineBreakMode = .byWordWrapping
        status.cell?.wraps = true
        content.addSubview(status)
        let labels = [Strings.text(.macTranslationTest), Strings.text(.macTranslationSave), Strings.text(.setupCancel)]
        let actions = [#selector(testPressed), #selector(savePressed), #selector(cancelPressed)]
        for (i, rect) in l.buttonRects().enumerated() {
            let b = DialogButton(frame: rect)
            b.title = labels[i]
            b.primary = i == 1
            b.target = self
            b.action = actions[i]
            b.isBordered = false
            if i == 1 { b.keyEquivalent = "\r" }
            content.addSubview(b)
            buttons.append(b)
        }
        // Tab goes through the fields and the buttons in reading order.
        let order: [NSView] = [service, address, model, key] + buttons
        for (a, b) in zip(order, order.dropFirst()) { a.nextKeyView = b }
        order.last?.nextKeyView = order.first
        panel.initialFirstResponder = address
        refreshButtons()
    }

    // MARK: State

    private func form() -> OnlineForm {
        let id = services.indices.contains(service.indexOfSelectedItem) ? services[service.indexOfSelectedItem].id : ""
        return OnlineForm(service: id, address: address.stringValue, model: model.stringValue, key: key.stringValue)
    }

    private func show(_ text: String, good: Bool?) {
        status.stringValue = text
        status.textColor = good == nil ? TranslationDialogLayout.text : (good! ? TranslationDialogLayout.good : TranslationDialogLayout.bad)
        hintShown = false
    }

    private func refreshButtons() {
        let check = speech.check(form())
        let ok = (check?.usable ?? false) && !testing && !saving
        buttons[0].isEnabled = ok
        buttons[1].isEnabled = ok
        let warn = check?.keyInClear ?? false
        if warn != keyWarning {
            keyWarning = warn
            if warn { show(Strings.text(.macTranslationErrorHttpKey), good: false) } else { show("", good: nil) }
        }
    }

    @objc private func serviceChosen() {
        let f = form()
        if let s = services.first(where: { $0.id == f.service }) {
            address.stringValue = s.address
            model.stringValue = s.model
        }
        show("", good: nil)
        pairChanged()
        refreshButtons()
    }

    /// A key belongs to one service and address: when either changes the field is emptied (it comes back with the
    /// saved pair) and the status says why.
    private func pairChanged() {
        let pair = speech.pair(form())
        if pair == keyPair { return }
        let back = pair == savedPair
        keyPair = pair
        let value = back ? initialKey : ""
        if key.stringValue != value { key.stringValue = value }
        if !back, !initialKey.isEmpty, !testing {
            show(Strings.text(.macTranslationKeyElsewhere), good: nil)
            hintShown = true
        } else if back, hintShown {
            show("", good: nil)
        }
    }

    func controlTextDidChange(_ obj: Notification) {
        if obj.object as AnyObject === address { pairChanged() }
        refreshButtons()
    }

    // MARK: Buttons

    @objc private func testPressed() {
        let f = form()
        guard buttons[0].isEnabled else { return }
        testing = true
        show(Strings.text(.macTranslationTestRunning), good: nil)
        refreshButtons()
        DispatchQueue.global(qos: .userInitiated).async { [speech] in
            let failure = speech.test(f)
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                testing = false
                if let failure {
                    show(Strings.format(.macTranslationTestFailed, ["reason": failure]), good: false)
                } else {
                    show(Strings.text(.macTranslationTestOk), good: true)
                }
                refreshButtons()
            }
        }
    }

    @objc private func savePressed() {
        guard buttons[1].isEnabled else { return }
        saving = true
        refreshButtons()
        let f = form()
        DispatchQueue.global(qos: .userInitiated).async { [speech] in
            let failure = speech.save(f)
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                saving = false
                if let failure {
                    show(Strings.format(.macTranslationTestFailed, ["reason": failure]), good: false)
                    refreshButtons()
                } else {
                    saved = true
                    close(save: true)
                }
            }
        }
    }

    @objc private func cancelPressed() { close(save: false) }

    private func close(save: Bool) {
        NSApp.stopModal(withCode: save ? .OK : .cancel)
        panel.orderOut(nil)
    }

    /// Shows the dialog over `owner`, modal, and returns whether the service was saved.
    @discardableResult
    func run(over owner: NSWindow?) -> Bool {
        if let owner {
            let f = owner.frame
            panel.setFrameOrigin(NSPoint(x: f.midX - panel.frame.width / 2, y: f.midY - panel.frame.height / 2))
        } else {
            panel.center()
        }
        panel.makeKeyAndOrderFront(nil)
        panel.makeFirstResponder(address)
        NSApp.runModal(for: panel)
        panel.orderOut(nil)
        if !saved { speech.dialogClosed() }
        return saved
    }

    /// The panel as an image, for the debug capture.
    var windowNumber: Int { panel.windowNumber }
}
