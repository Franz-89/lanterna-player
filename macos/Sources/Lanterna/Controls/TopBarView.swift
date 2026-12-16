import AppKit

/// The dark gradient at the top of the window, with the title. The traffic-light buttons sit on top of
/// it; the title starts after them (`titleInset`) and is centred on their height (`titleCenterY`).
final class TopBarView: NSView {
    private let gradient = CAGradientLayer()
    private let titleField = NSTextField(labelWithString: "")

    /// Distance from the left edge to the title.
    var titleInset: CGFloat = Theme.topPadX { didSet { needsLayout = true } }
    /// Distance from the top edge to the middle of the title line.
    var titleCenterY: CGFloat = Theme.topTitleY + 14 { didSet { needsLayout = true } }

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        gradient.colors = [Theme.topGradientStart.cgColor, Theme.topGradientStart.withAlphaComponent(0).cgColor]
        // Opaque at the top edge, transparent at the bottom (the layer is flipped like the view).
        gradient.startPoint = CGPoint(x: 0.5, y: 0)
        gradient.endPoint = CGPoint(x: 0.5, y: 1)
        layer?.addSublayer(gradient)
        titleField.font = Theme.titleFont
        titleField.textColor = Theme.text
        titleField.lineBreakMode = .byTruncatingTail
        titleField.cell?.truncatesLastVisibleLine = true
        addSubview(titleField)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    var title: String {
        get { titleField.stringValue }
        set { titleField.stringValue = newValue }
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func layout() {
        super.layout()
        withoutActions { gradient.frame = bounds }
        let h = ceil(titleField.intrinsicContentSize.height)
        titleField.frame = CGRect(
            x: titleInset, y: titleCenterY - h / 2, width: max(bounds.width - titleInset - Theme.topPadX, 0), height: h)
    }
}
