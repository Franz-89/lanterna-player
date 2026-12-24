import AppKit
import LanternaCore

/// The stand-in of one part of the panel for assistive technology. It can be pressed, set, stepped and given the
/// keyboard as far as its part can.
final class PhotoEditElement: NSAccessibilityElement {
    let part: Int32
    weak var view: PhotoEditContentView?
    private(set) var canPress = false
    private(set) var range: EditorRange?

    init(part: Int32, view: PhotoEditContentView) {
        self.part = part
        self.view = view
        super.init()
    }

    /// Takes over what `now` says. The setters below are for assistive technology; these go past them.
    func update(_ now: EditorPart, frame: CGRect) {
        setAccessibilityLabel(now.name)
        setAccessibilityFrame(frame)
        setAccessibilityEnabled(now.enabled)
        super.setAccessibilityFocused(now.focused)
        canPress = false
        range = nil
        var value: Any?
        switch now.kind {
        case .title, .label, .note:
            setAccessibilityRole(.staticText)
            // A text is read by its value.
            value = now.name
        case .close, .button:
            setAccessibilityRole(.button)
            canPress = now.enabled
        case .tab(let selected, _), .segment(let selected):
            setAccessibilityRole(.radioButton)
            value = NSNumber(value: selected ? 1 : 0)
            canPress = now.enabled
        case .toggle(let on, _):
            setAccessibilityRole(.checkBox)
            value = NSNumber(value: on ? 1 : 0)
            canPress = now.enabled
        case .slider(_, _, _, let limits):
            setAccessibilityRole(.slider)
            range = now.enabled ? limits : nil
            value = NSNumber(value: limits.value)
            setAccessibilityMinValue(NSNumber(value: limits.min))
            setAccessibilityMaxValue(NSNumber(value: limits.max))
            setAccessibilityValueDescription(now.value)
        case .graph:
            setAccessibilityRole(.group)
            value = now.value.isEmpty ? nil : now.value
        }
        super.setAccessibilityValue(value)
    }

    override func accessibilityPerformPress() -> Bool {
        canPress && (view?.input?.press(part: part) ?? false)
    }

    override func accessibilityPerformIncrement() -> Bool { step(1) }
    override func accessibilityPerformDecrement() -> Bool { step(-1) }

    private func step(_ direction: Double) -> Bool {
        guard let range else { return false }
        return change(to: range.value + direction * range.step)
    }

    private func change(to value: Double) -> Bool {
        guard let range else { return false }
        return view?.input?.setValue(min(max(value, range.min), range.max), ofPart: part) ?? false
    }

    override func setAccessibilityValue(_ accessibilityValue: Any?) {
        guard let number = accessibilityValue as? NSNumber else { return }
        _ = change(to: number.doubleValue)
    }

    override func setAccessibilityFocused(_ accessibilityFocused: Bool) {
        if accessibilityFocused { _ = view?.input?.focus(part: part) }
    }
}

extension PhotoEditContentView {
    override func isAccessibilityElement() -> Bool { false }

    override func accessibilityChildren() -> [Any]? {
        refreshElements()
        return shown.parts.compactMap { elements[$0.id] }
    }

    private func refreshElements() {
        let there = Set(shown.parts.map(\.id))
        elements = elements.filter { there.contains($0.key) }
        for part in shown.parts {
            let element: PhotoEditElement
            if let known = elements[part.id] {
                element = known
            } else {
                element = PhotoEditElement(part: part.id, view: self)
                element.setAccessibilityParent(self)
                elements[part.id] = element
            }
            element.update(part, frame: screenFrame(of: CGRect(part.visible ?? part.rect)))
        }
    }

    /// The texts of `now` to read aloud although the user is not on them: the ones that were not there in `before`.
    static func toSay(before: EditorView, now: EditorView) -> [String] {
        now.parts.filter { part in
            part.spoken && !before.parts.contains { $0.id == part.id && $0.name == part.name }
        }.map(\.name)
    }

    /// Tells assistive technology what changed since `before`.
    func tellChanges(since before: EditorView) {
        for text in Self.toSay(before: before, now: shown) { Announcer.say(text, from: self) }
        // Nobody asked for the parts: nobody has to hear about them.
        guard !elements.isEmpty else { return }
        refreshElements()
        if before.parts.map(\.id) != shown.parts.map(\.id) || before.scroll != shown.scroll {
            NSAccessibility.post(element: self, notification: .layoutChanged)
        }
        for part in shown.parts {
            guard let was = before.parts.first(where: { $0.id == part.id }), let element = elements[part.id] else { continue }
            if was.value != part.value || was.kind.isOn != part.kind.isOn {
                NSAccessibility.post(element: element, notification: .valueChanged)
            }
        }
        if before.focus != shown.focus, let element = elements[shown.focus] {
            NSAccessibility.post(element: element, notification: .focusedUIElementChanged)
        }
    }
}

extension EditorPartKind {
    /// The part is the chosen one, or is switched on.
    var isOn: Bool {
        switch self {
        case .tab(let selected, _), .segment(let selected): selected
        case .toggle(let on, _): on
        case .title, .label, .note, .button, .close, .slider, .graph: false
        }
    }
}
