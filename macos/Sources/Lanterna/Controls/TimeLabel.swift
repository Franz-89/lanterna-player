import AppKit

/// A time shown in the bar. The elapsed time is a plain label; the total is clickable and toggles
/// between the duration and the time remaining.
final class TimeLabel: HoverControl {
    private let field = NSTextField(labelWithString: "")
    private let rightAligned: Bool

    init(rightAligned: Bool, clickable: Bool, label: String) {
        self.rightAligned = rightAligned
        super.init()
        isClickable = clickable
        field.font = Theme.bodyFont
        field.alignment = rightAligned ? .right : .left
        field.lineBreakMode = .byClipping
        field.textColor = rightAligned ? Theme.text : Theme.textDim
        addSubview(field)
        field.setAccessibilityElement(false)  // the label itself speaks for it
        setAccessibilityLabel(label)
        setAccessibilityRole(clickable ? .button : .staticText)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    var text: String {
        get { field.stringValue }
        set {
            guard newValue != field.stringValue else { return }
            field.stringValue = newValue
            setAccessibilityValue(newValue)
        }
    }

    /// The elapsed time is bright while there is media; the total is always the dimmer colour.
    override func needsContentUpdate() { field.textColor = isEnabled && rightAligned ? Theme.text : Theme.textDim }

    override func layoutContent() {
        let h = ceil(field.intrinsicContentSize.height)
        field.frame = CGRect(x: 0, y: (bounds.height - h) / 2, width: bounds.width, height: h)
    }
}
