import AppKit
import LanternaCore

/// The stand-in of one part or block of the panel for assistive technology.
final class ConvertElement: NSAccessibilityElement {
    let id: String
    weak var view: ConvertContentView?
    private(set) var canPress = false
    private(set) var takesFocus = false

    init(id: String, view: ConvertContentView) {
        self.id = id
        self.view = view
        super.init()
    }

    /// Takes over what `part` says. The setters below are for assistive technology; this goes past them.
    func update(_ part: ConvertScenePart, frame: CGRect) {
        setAccessibilityFrame(frame)
        setAccessibilityEnabled(part.enabled)
        setAccessibilityLabel(part.name)
        takesFocus = true
        canPress = false
        var value: Any?
        switch part.kind {
        case .close, .button:
            setAccessibilityRole(.button)
            canPress = part.enabled
        case .choice:
            setAccessibilityRole(.radioButton)
            value = NSNumber(value: part.selected ? 1 : 0)
            canPress = part.enabled
        case .failure:
            // A text is read by its value.
            setAccessibilityRole(.staticText)
            value = part.name
        }
        super.setAccessibilityValue(value)
        super.setAccessibilityFocused(part.focused)
    }

    func update(_ block: ConvertSceneBlock, frame: CGRect) {
        setAccessibilityFrame(frame)
        setAccessibilityEnabled(true)
        takesFocus = false
        canPress = false
        if case .progress(let share) = block.kind {
            setAccessibilityRole(.progressIndicator)
            setAccessibilityLabel(block.text)
            setAccessibilityMinValue(NSNumber(value: 0))
            setAccessibilityMaxValue(NSNumber(value: 100))
            super.setAccessibilityValue(NSNumber(value: ConvertRules.percent(share)))
        } else {
            setAccessibilityRole(.staticText)
            setAccessibilityLabel(block.text)
            super.setAccessibilityValue(block.text)
        }
    }

    /// The list of the failed files.
    func update(list name: String, frame: CGRect, items: [ConvertElement]) {
        setAccessibilityRole(.list)
        setAccessibilityLabel(name)
        setAccessibilityFrame(frame)
        setAccessibilityChildren(items)
    }

    override func accessibilityPerformPress() -> Bool {
        canPress && (view?.input?.press(part: id) ?? false)
    }

    override func setAccessibilityFocused(_ accessibilityFocused: Bool) {
        if accessibilityFocused, takesFocus { _ = view?.input?.focus(part: id) }
    }
}

extension ConvertContentView {
    override func isAccessibilityElement() -> Bool { false }

    override func accessibilityChildren() -> [Any]? {
        refreshElements()
    }

    /// The elements in reading order, the failed files inside their list.
    @discardableResult
    private func refreshElements() -> [ConvertElement] {
        let parts = Dictionary(uniqueKeysWithValues: shown.parts.map { ($0.id, $0) })
        let blocks = Dictionary(uniqueKeysWithValues: shown.blocks.map { ($0.id, $0) })
        elements = elements.filter { parts[$0.key] != nil || blocks[$0.key] != nil }
        var top: [ConvertElement] = []
        var failed: [ConvertElement] = []
        var listAt: Int?
        var listFrame = CGRect.null
        let viewport = CGRect(shown.viewport)
        for id in shown.order {
            let element: ConvertElement
            if let known = elements[id] {
                element = known
            } else {
                element = ConvertElement(id: id, view: self)
                element.setAccessibilityParent(self)
                elements[id] = element
            }
            if let part = parts[id] {
                // What is scrolled out of sight is not framed outside the panel; the close button does not scroll.
                let rect = CGRect(part.rect)
                let frame = screenFrame(of: part.kind == .close ? rect : ConvertRules.seen(rect, in: viewport))
                element.update(part, frame: frame)
                if part.kind == .failure {
                    if listAt == nil { listAt = top.count }
                    listFrame = listFrame.union(frame)
                    failed.append(element)
                    continue
                }
            } else if let block = blocks[id] {
                let rect = ConvertRules.seen(CGRect(block.rect), in: viewport)
                element.update(block, frame: screenFrame(of: rect))
            }
            element.setAccessibilityParent(self)
            top.append(element)
        }
        if let listAt {
            let list = failures ?? ConvertElement(id: "failures", view: self)
            failures = list
            list.setAccessibilityParent(self)
            for item in failed { item.setAccessibilityParent(list) }
            list.update(list: shown.failuresName, frame: listFrame, items: failed)
            top.insert(list, at: listAt)
        } else {
            failures = nil
        }
        return top
    }

    /// Tells assistive technology what changed since `before`: what came or went, the choices, the focus, and the
    /// progress once for each whole percent. The side a step of the custom size leads to is spoken, as VoiceOver reads
    /// again neither the line nor the button pressed.
    func tellChanges(since before: ConvertScene) {
        for text in convertNewlySaid(before: before.customSides, after: shown.customSides) {
            Announcer.say(text, from: self)
        }
        // Nobody asked for the elements: nobody has to hear about them.
        guard !elements.isEmpty else { return }
        refreshElements()
        if before.order != shown.order || before.scroll != shown.scroll {
            NSAccessibility.post(element: self, notification: .layoutChanged)
        }
        for part in shown.parts where part.kind == .choice {
            guard let was = before.parts.first(where: { $0.id == part.id }), was.selected != part.selected,
                let element = elements[part.id]
            else { continue }
            NSAccessibility.post(element: element, notification: .valueChanged)
        }
        for block in shown.blocks {
            guard case .progress(let share) = block.kind, let element = elements[block.id],
                let was = before.blocks.first(where: { $0.id == block.id }), case .progress(let old) = was.kind,
                ConvertRules.percent(old) != ConvertRules.percent(share)
            else { continue }
            NSAccessibility.post(element: element, notification: .valueChanged)
        }
        if before.focus != shown.focus, let focus = shown.focus, let element = elements[focus] {
            NSAccessibility.post(element: element, notification: .focusedUIElementChanged)
        }
    }
}
