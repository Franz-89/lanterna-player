import AppKit

/// The dark gradient at the top of the window, with the title. The traffic-light buttons sit on top of
/// it; the title starts after them (`titleInset`) and is centred on their height (`titleCenterY`).
/// The title has a soft black drop shadow, drawn as a second copy 1 pt lower.
final class TopBarView: NSView {
    private let gradient = CAGradientLayer()
    private let titleField = NSTextField(labelWithString: "")
    private let shadowField = NSTextField(labelWithString: "")

    /// Distance from the left edge to the title.
    var titleInset: CGFloat = Theme.topPadX { didSet { needsLayout = true } }
    /// Distance from the top edge to the middle of the title line.
    var titleCenterY: CGFloat = Theme.topTitleY + Theme.topTitleH / 2 { didSet { needsLayout = true } }

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        gradient.colors = Theme.topShade.map { NSColor.black.withAlphaComponent($0).cgColor }
        gradient.locations = Theme.glassStops
        // Darkest at the top edge, transparent at the bottom (the layer is flipped like the view).
        gradient.startPoint = CGPoint(x: 0.5, y: 0)
        gradient.endPoint = CGPoint(x: 0.5, y: 1)
        layer?.addSublayer(gradient)
        for (field, color) in [(shadowField, Theme.titleShadow), (titleField, Theme.text)] {
            field.font = Theme.titleFont
            field.textColor = color
            field.lineBreakMode = .byTruncatingTail
            field.cell?.truncatesLastVisibleLine = true
            field.setAccessibilityElement(false)  // the video area carries the title
            addSubview(field)
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// The title is spoken once, as the label of the video area; neither it nor its drop shadow is read here.
    override func accessibilityChildren() -> [Any]? { [] }

    var title: String {
        get { titleField.stringValue }
        set {
            titleField.stringValue = newValue
            shadowField.stringValue = newValue
        }
    }

    /// Where the title ends, from the left edge of the bar (0 without a title). The message capsule moves
    /// down when it would run into it.
    var titleEnd: CGFloat {
        title.isEmpty ? 0 : titleInset + min(ceil(titleField.attributedStringValue.size().width), max(bounds.width - titleInset - Theme.topPadX, 0))
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        gradient.contentsScale = window?.backingScaleFactor ?? 2
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func layout() {
        super.layout()
        withoutActions { gradient.frame = bounds }
        let h = ceil(titleField.intrinsicContentSize.height)
        let frame = CGRect(
            x: titleInset, y: titleCenterY - h / 2, width: max(bounds.width - titleInset - Theme.topPadX, 0), height: h)
        titleField.frame = frame
        shadowField.frame = frame.offsetBy(dx: 0, dy: Theme.titleShadowDrop)
    }
}
