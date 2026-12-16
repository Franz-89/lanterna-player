import AppKit

/// A time shown in the bar. The elapsed time is a plain label; the total is clickable and toggles
/// between the duration and the time remaining.
final class TimeLabel: HoverControl {
    private let field = NSTextField(labelWithString: "")
    private let rightAligned: Bool

    init(rightAligned: Bool, clickable: Bool, label: String) {
        self.rightAligned = rightAligned
        super.init(cornerRadius: Theme.labelRadius)
        isClickable = clickable
        field.font = Theme.bodyFont
        field.alignment = rightAligned ? .right : .left
        field.lineBreakMode = .byClipping
        field.textColor = Theme.text
        addSubview(field)
        setAccessibilityLabel(label)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    var text: String {
        get { field.stringValue }
        set { if newValue != field.stringValue { field.stringValue = newValue } }
    }

    override func needsContentUpdate() { field.textColor = isEnabled ? Theme.text : Theme.textDim }

    override func layoutContent() {
        let h = ceil(field.intrinsicContentSize.height)
        field.frame = CGRect(x: 0, y: (bounds.height - h) / 2, width: bounds.width, height: h)
    }
}
