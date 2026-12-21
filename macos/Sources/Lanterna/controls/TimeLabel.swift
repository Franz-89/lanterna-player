import AppKit

/// A time shown in the bar. Both the elapsed time and the total are buttons: a click on either toggles the
/// total between the duration and the time remaining.
final class TimeLabel: HoverControl {
    private let field = NSTextField(labelWithString: "")

    init(clickable: Bool, label: String) {
        super.init()
        isClickable = clickable
        field.font = Theme.bodyFont
        field.alignment = .center
        field.lineBreakMode = .byClipping
        field.textColor = Theme.text
        addSubview(field)
        field.setAccessibilityElement(false)  // the label itself speaks for it
        setAccessibilityLabel(label)
        setAccessibilityRole(.button)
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

    /// Bright while there is media, dimmer without.
    override func needsContentUpdate() { field.textColor = isEnabled ? Theme.text : Theme.textDim }

    override func layoutContent() {
        let h = ceil(field.intrinsicContentSize.height)
        field.frame = CGRect(x: 0, y: (bounds.height - h) / 2, width: bounds.width, height: h)
    }
}
