import AppKit
import LanternaCore

/// The glass card above the seek bar: the time, and a thumbnail of the frame under the pointer when the
/// file has video. Doesn't take the pointer.
final class SeekTooltipView: NSView {
    private let card = GlassLayer(tint: Theme.floatingGlass, radius: Theme.tooltipRadius)
    private let thumbLayer = CALayer()
    private let thumbBorder = CAShapeLayer()
    private let label = NSTextField(labelWithString: "")
    private let chapterLabel = NSTextField(labelWithString: "")
    /// Room a text field needs beyond the width of its text, or it ellipsises ("Chapter two" as "Chapter…").
    static let fieldSlack: CGFloat = 4
    /// Where the picture and the texts are in the card.
    private var parts: TooltipLayout?
    private var videoAspect: CGFloat = 16.0 / 9.0
    private var lastShow: (text: String, chapter: String?, withThumb: Bool, anchorX: CGFloat, barTop: CGFloat, containerWidth: CGFloat)?

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        alphaValue = 0
        thumbLayer.masksToBounds = true
        thumbLayer.contentsGravity = .resizeAspect
        thumbLayer.backgroundColor = Theme.thumbPlaceholder.cgColor
        thumbBorder.fillColor = nil
        thumbBorder.strokeColor = Theme.tooltipThumbBorder.cgColor
        label.font = Theme.tooltipFont
        label.textColor = Theme.tooltipText
        label.alignment = .center
        label.lineBreakMode = .byTruncatingTail
        chapterLabel.font = Theme.tooltipFont
        chapterLabel.textColor = Theme.tooltipText
        chapterLabel.alignment = .center
        chapterLabel.lineBreakMode = .byTruncatingTail
        layer?.addSublayer(card)
        for sub in [thumbLayer, thumbBorder] as [CALayer] { card.addSublayer(sub) }
        addSubview(label)
        addSubview(chapterLabel)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func accessibilityChildren() -> [Any]? { [] }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let scale = window?.backingScaleFactor ?? 2
        card.setScale(scale)
        thumbLayer.contentsScale = scale
        thumbBorder.lineWidth = Theme.hairline(scale: scale)
        layoutCard()
    }

    var isShown: Bool { alphaValue > 0 }

    /// Sets what the tooltip says and shows. `anchorX` and `barTop` are in the superview's coordinates;
    /// `aspect` is the video's width / height.
    func show(
        text: String, chapter: String? = nil, withThumb: Bool, aspect: CGFloat, anchorX: CGFloat, barTop: CGFloat,
        containerWidth: CGFloat
    ) {
        lastShow = (text, chapter, withThumb, anchorX, barTop, containerWidth)
        videoAspect = aspect
        label.stringValue = text
        let name = chapter.flatMap { $0.isEmpty ? nil : $0 }
        chapterLabel.stringValue = name ?? ""
        label.textColor = name == nil ? Theme.tooltipText : Theme.textDim
        let width = { (field: NSTextField) in Double(ceil(field.attributedStringValue.size().width) + Self.fieldSlack) }
        let layout = tooltipLayout(content: TooltipContent(
            anchorX: anchorX, aboveY: barTop, freeWidth: containerWidth, textWidth: width(label),
            chapterWidth: name == nil ? nil : width(chapterLabel), picture: withThumb ? aspect : nil))
        parts = layout
        var target = CGRect(layout.body)
        target.origin = CGPoint(x: target.minX.rounded(), y: target.minY.rounded())
        if frame != target { frame = target }
        layoutCard()
        if alphaValue < 1 { alphaValue = 1 }
    }

    func hide() {
        guard alphaValue > 0 else { return }
        alphaValue = 0
    }

    /// Shows `image` in the thumbnail area (kept until replaced), or the placeholder when `nil`.
    func setImage(_ image: CGImage?) {
        // The area takes the picture's own shape: an Insta360 thumbnail is a 16:9 piece of a 2:1 video and
        // must not be stretched to the video's shape.
        if let image, image.height > 0, let last = lastShow, isShown {
            let shape = CGFloat(image.width) / CGFloat(image.height)
            if abs(shape - videoAspect) > 0.01 {
                show(text: last.text, chapter: last.chapter, withThumb: last.withThumb, aspect: shape, anchorX: last.anchorX, barTop: last.barTop, containerWidth: last.containerWidth)
            }
        }
        withoutActions {
            thumbLayer.contents = image
            thumbLayer.backgroundColor = (image == nil ? Theme.thumbPlaceholder : NSColor.clear).cgColor
        }
    }

    private func layoutCard() {
        guard let parts else { return }
        func centred(_ field: NSTextField, in box: CGRect) {
            let height = min(ceil(field.intrinsicContentSize.height), box.height)
            field.frame = CGRect(x: box.minX, y: box.minY + ((box.height - height) / 2).rounded(), width: box.width, height: height)
        }
        withoutActions {
            card.frame = bounds
            thumbLayer.isHidden = parts.picture == nil
            thumbBorder.isHidden = parts.picture == nil
            chapterLabel.isHidden = parts.chapter == nil
            if let picture = parts.picture {
                var area = CGRect(picture)
                area.origin.x.round()
                let corner = min(max(parts.radius - Theme.tooltipPad, 0), area.width / 2, area.height / 2)
                thumbLayer.frame = area
                thumbLayer.cornerRadius = corner
                thumbBorder.frame = .zero
                thumbBorder.path = CGPath(roundedRect: area, cornerWidth: corner, cornerHeight: corner, transform: nil)
            }
            if let chapter = parts.chapter {
                var box = CGRect(chapter)
                box.origin.x.round()
                centred(chapterLabel, in: box)
            }
            centred(label, in: CGRect(parts.text))
        }
    }
}
