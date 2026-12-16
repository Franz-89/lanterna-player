import AppKit

/// The geometry of the seek tooltip, free of views so it can be tested.
enum TooltipMath {
    /// Height of the pill shown when there is no thumbnail.
    static let pillH: CGFloat = 30
    /// Height of the row with the time under the thumbnail.
    static let timeRowH: CGFloat = 22
    /// Space between the thumbnail and the time row.
    static let thumbGap: CGFloat = 4
    /// Distance kept between the tooltip and the window edge.
    static let edgeInset: CGFloat = 8

    /// `source` scaled to fit inside `box` with its aspect kept (never enlarged past the box).
    static func aspectFit(source: CGSize, in box: CGSize) -> CGSize {
        guard source.width > 0, source.height > 0, box.width > 0, box.height > 0 else { return .zero }
        let k = min(box.width / source.width, box.height / source.height)
        return CGSize(width: source.width * k, height: source.height * k)
    }

    /// The thumbnail area for a video of the given aspect (width / height): 208 wide, at most 118 high.
    static func thumbSize(aspect: CGFloat) -> CGSize {
        let a = aspect.isFinite && aspect > 0 ? aspect : 16.0 / 9.0
        let w = Theme.tooltipThumbW
        let h = min(w / a, Theme.tooltipThumbMaxH)
        return CGSize(width: min(h * a, w), height: h)
    }

    /// The size of the tooltip for a time label `textWidth` wide.
    static func size(textWidth: CGFloat, withThumb: Bool, aspect: CGFloat) -> CGSize {
        let pad = Theme.tooltipPad
        let textW = textWidth + 2 * pad + 6
        guard withThumb else { return CGSize(width: min(textW, Theme.tooltipMaxW), height: pillH) }
        let thumb = thumbSize(aspect: aspect)
        let width = min(max(thumb.width + 2 * pad, textW), Theme.tooltipMaxW)
        let height = min(pad + thumb.height + thumbGap + timeRowH + pad / 2, Theme.tooltipMaxH)
        return CGSize(width: width, height: height)
    }

    /// Where the tooltip goes (top-left origin): centred on `anchorX`, `Theme.tooltipGap` above `barTop`,
    /// kept `edgeInset` inside the container.
    static func frame(anchorX: CGFloat, size: CGSize, barTop: CGFloat, containerWidth: CGFloat) -> CGRect {
        let maxX = max(containerWidth - size.width - edgeInset, edgeInset)
        let x = min(max(anchorX - size.width / 2, edgeInset), maxX)
        let y = max(barTop - Theme.tooltipGap - size.height, 0)
        return CGRect(origin: CGPoint(x: x.rounded(), y: y.rounded()), size: size)
    }
}

/// The card above the seek bar: the time, and a thumbnail of the frame under the pointer when the file
/// has video. Doesn't take the pointer.
final class SeekTooltipView: NSView {
    private let card = CALayer()
    private let thumbLayer = CALayer()
    private let label = NSTextField(labelWithString: "")
    private var withThumb = false
    private var videoAspect: CGFloat = 16.0 / 9.0
    private var hasImage = false

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        alphaValue = 0
        card.backgroundColor = Theme.tooltipBg.cgColor
        card.cornerRadius = 10
        card.borderColor = Theme.barBorder.cgColor
        thumbLayer.cornerRadius = 6
        thumbLayer.masksToBounds = true
        thumbLayer.contentsGravity = .resizeAspect
        thumbLayer.backgroundColor = Theme.thumbPlaceholder.cgColor
        label.font = .monospacedDigitSystemFont(ofSize: Theme.fontSmall, weight: .regular)
        label.textColor = Theme.text
        label.alignment = .center
        label.lineBreakMode = .byTruncatingTail
        layer?.addSublayer(card)
        card.addSublayer(thumbLayer)
        addSubview(label)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let scale = window?.backingScaleFactor ?? 2
        card.borderWidth = Theme.hairline(scale: scale)
        card.contentsScale = scale
        thumbLayer.contentsScale = scale
    }

    var isShown: Bool { alphaValue > 0 }

    /// Sets what the tooltip says and shows. `anchorX` and `barTop` are in `container`'s coordinates
    /// (the view this one is a subview of). `aspect` is the video's width / height.
    func show(text: String, withThumb: Bool, aspect: CGFloat, anchorX: CGFloat, barTop: CGFloat, containerWidth: CGFloat) {
        self.withThumb = withThumb
        videoAspect = aspect
        label.stringValue = text
        let textWidth = ceil(label.attributedStringValue.size().width)
        let size = TooltipMath.size(textWidth: textWidth, withThumb: withThumb, aspect: aspect)
        frame = TooltipMath.frame(anchorX: anchorX, size: size, barTop: barTop, containerWidth: containerWidth)
        layoutCard()
        if alphaValue < 1 { alphaValue = 1 }
    }

    func hide() {
        guard alphaValue > 0 else { return }
        alphaValue = 0
    }

    /// Shows `image` in the thumbnail area (kept until replaced), or forgets it.
    func setImage(_ image: CGImage?) {
        withoutActions {
            thumbLayer.contents = image
            thumbLayer.backgroundColor = (image == nil ? Theme.thumbPlaceholder : NSColor.clear).cgColor
        }
        hasImage = image != nil
    }

    private func layoutCard() {
        let pad = Theme.tooltipPad
        let b = bounds
        withoutActions {
            card.frame = b
            thumbLayer.isHidden = !withThumb
            if withThumb {
                let thumb = TooltipMath.thumbSize(aspect: videoAspect)
                let top = pad
                thumbLayer.frame = CGRect(x: ((b.width - thumb.width) / 2).rounded(), y: top, width: thumb.width, height: thumb.height)
                label.frame = CGRect(x: 0, y: top + thumb.height + TooltipMath.thumbGap, width: b.width, height: TooltipMath.timeRowH)
            } else {
                let h = ceil(label.intrinsicContentSize.height)
                label.frame = CGRect(x: 0, y: ((b.height - h) / 2).rounded(), width: b.width, height: h)
            }
            if withThumb {
                let h = ceil(label.intrinsicContentSize.height)
                label.frame.origin.y += ((TooltipMath.timeRowH - h) / 2).rounded()
                label.frame.size.height = h
            }
        }
    }
}
