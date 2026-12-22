import AppKit

/// The permanent line over the video while casting: "Casting to <TV> · state", in a capsule of the same glass
/// and type as the message capsule (`OSDView`), centred in the video. It is not an announcement and does not
/// fade: it is there for as long as the cast mode is.
final class CastStatusView: NSView {
    private let glass = GlassLayer(tint: Theme.floatingGlass)
    private let field = NSTextField(labelWithString: "")
    /// Width of the capsule for the current text.
    private(set) var pillWidth: CGFloat = 0
    private(set) var text = ""

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: CGRect(x: 0, y: 0, width: Theme.osdW, height: Theme.osdPillH))
        wantsLayer = true
        isHidden = true
        layer?.addSublayer(glass)
        field.font = Theme.osdFont
        field.textColor = Theme.text
        field.alignment = .center
        field.lineBreakMode = .byTruncatingTail
        addSubview(field)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    /// The line is read from the bar's state by assistive technology, not from here.
    override func accessibilityChildren() -> [Any]? { [] }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        glass.setScale(window?.backingScaleFactor ?? 2)
    }

    /// Sets the line (empty hides it), at most `maxWidth` wide. True when something changed.
    @discardableResult
    func set(_ new: String, maxWidth: CGFloat) -> Bool {
        isHidden = new.isEmpty
        guard !new.isEmpty else {
            let changed = !text.isEmpty
            text = ""
            return changed
        }
        let width = Self.pillWidth(textWidth: { field.stringValue = new; let bare = ceil(field.attributedStringValue.size().width)
                // The label's cell needs more than the bare text: size the capsule for the cell.
                let cell = ceil(field.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: 100_000, height: 100)).width ?? 0)
                return max(bare, cell - NoticeLayout.cellInset) }(), maxWidth: maxWidth)
        guard new != text || width != pillWidth else { return false }
        text = new
        pillWidth = width
        let h = ceil(field.intrinsicContentSize.height)
        withoutActions {
            glass.frame = CGRect(x: (Theme.osdW - width) / 2, y: 0, width: width, height: Theme.osdPillH)
            field.frame = CGRect(x: glass.frame.minX + Theme.osdPadX, y: (Theme.osdPillH - h) / 2, width: max(width - 2 * Theme.osdPadX, 0), height: h)
        }
        return true
    }

    /// The capsule's width for a text `textWidth` wide: the message capsule's, in the same room.
    static func pillWidth(textWidth: CGFloat, maxWidth: CGFloat) -> CGFloat {
        max(min(textWidth + 2 * Theme.osdPadX + Theme.osdPillSlack, Theme.osdW, maxWidth), 1)
    }

    /// Where the capsule's top edge sits in a video area `height` tall: centred, but below the message line where
    /// that is taken (the compact layout, a small window), and below the compact window's own message line.
    static func top(areaHeight: CGFloat, pip: Bool, compact: Bool) -> CGFloat {
        if pip { return Theme.pipOsdTop + Theme.osdPillH + 8 }
        if compact { return Theme.osdTop + Theme.osdPillH + 8 }
        return max((areaHeight - Theme.osdPillH) / 2, Theme.osdTop + Theme.osdPillH + 8)
    }
}
