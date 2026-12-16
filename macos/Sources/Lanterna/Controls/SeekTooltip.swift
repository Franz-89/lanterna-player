import AppKit

/// The geometry of the seek tooltip, free of views so it can be tested.
enum TooltipMath {
    /// Distance kept between the tooltip and the window edge.
    static let edgeInset: CGFloat = 8

    /// `source` scaled to fit inside `box` with its aspect kept (never enlarged past the box).
    static func aspectFit(source: CGSize, in box: CGSize) -> CGSize {
        guard source.width > 0, source.height > 0, box.width > 0, box.height > 0 else { return .zero }
        let k = min(box.width / source.width, box.height / source.height)
        return CGSize(width: source.width * k, height: source.height * k)
    }

    /// The thumbnail area for a video of the given aspect (width / height): 208 wide, at most 118 high,
    /// and no taller than the room above the bar (`barTop` is the bar's top edge, `.infinity` for no limit).
    static func thumbSize(aspect: CGFloat, barTop: CGFloat = .infinity) -> CGSize {
        let a = aspect.isFinite && aspect > 0 ? aspect : 16.0 / 9.0
        let w = Theme.tooltipThumbW
        let room = max(barTop - Theme.tooltipGap - Theme.tooltipCaptionH - Theme.tooltipPad - edgeInset, 0)
        let h = min(w / a, Theme.tooltipThumbMaxH, room)
        return CGSize(width: min(h * a, w), height: h)
    }

    /// The size of the tooltip for a caption `textWidth` wide, and whether it shows a thumbnail
    /// (false when there is no room for one).
    static func size(textWidth: CGFloat, withThumb: Bool, aspect: CGFloat, barTop: CGFloat = .infinity) -> (size: CGSize, thumb: Bool) {
        let pad = Theme.tooltipPad
        let text = textWidth + 32
        let thumb = thumbSize(aspect: aspect, barTop: barTop)
        guard withThumb, thumb.width > 1, thumb.height > 1 else {
            return (CGSize(width: min(text, Theme.tooltipMaxW), height: Theme.tooltipCaptionH), false)
        }
        let width = min(max(thumb.width + 2 * pad, text), Theme.tooltipMaxW)
        return (CGSize(width: width, height: pad + thumb.height + Theme.tooltipCaptionH), true)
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

/// The glass card above the seek bar: the time, and a thumbnail of the frame under the pointer when the
/// file has video. Doesn't take the pointer.
final class SeekTooltipView: NSView {
    private let card = CALayer()
    private let wash = CAGradientLayer()
    private let inner = CAShapeLayer()
    private let rim = CAGradientLayer()
    private let rimMask = CAShapeLayer()
    private let thumbLayer = CALayer()
    private let thumbBorder = CAShapeLayer()
    private let label = NSTextField(labelWithString: "")
    private var withThumb = false
    private var videoAspect: CGFloat = 16.0 / 9.0
    private var thumbSize = CGSize.zero

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        alphaValue = 0
        card.backgroundColor = Theme.tooltipBg.cgColor
        card.shadowColor = NSColor.black.cgColor
        card.shadowOpacity = 0.35
        // The view is flipped, so the layer's y runs downward: a positive height is a drop.
        card.shadowOffset = CGSize(width: 0, height: Theme.tooltipShadowDrop)
        card.shadowRadius = Theme.tooltipShadowReach / 2
        for (layer, alphas) in [(wash, Theme.glassWash), (rim, Theme.glassRim)] {
            layer.colors = alphas.map { NSColor.white.withAlphaComponent($0).cgColor }
            layer.locations = Theme.glassStops
            layer.startPoint = CGPoint(x: 0.5, y: 0)
            layer.endPoint = CGPoint(x: 0.5, y: 1)
        }
        inner.fillColor = nil
        inner.strokeColor = Theme.glassInnerStroke.cgColor
        inner.lineWidth = 1
        rimMask.fillColor = nil
        rimMask.strokeColor = NSColor.white.cgColor
        rim.mask = rimMask
        thumbLayer.masksToBounds = true
        thumbLayer.contentsGravity = .resizeAspect
        thumbLayer.backgroundColor = Theme.thumbPlaceholder.cgColor
        thumbBorder.fillColor = nil
        thumbBorder.strokeColor = Theme.tooltipThumbBorder.cgColor
        label.font = Theme.tooltipFont
        label.textColor = Theme.tooltipText
        label.alignment = .center
        label.lineBreakMode = .byTruncatingTail
        layer?.addSublayer(card)
        for sub in [wash, inner, rim, thumbLayer, thumbBorder] as [CALayer] { card.addSublayer(sub) }
        addSubview(label)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let scale = window?.backingScaleFactor ?? 2
        for layer in [card, wash, rim, thumbLayer] as [CALayer] { layer.contentsScale = scale }
        rimMask.lineWidth = Theme.hairline(scale: scale)
        thumbBorder.lineWidth = Theme.hairline(scale: scale)
        layoutCard()
    }

    var isShown: Bool { alphaValue > 0 }

    /// Sets what the tooltip says and shows. `anchorX` and `barTop` are in the superview's coordinates;
    /// `aspect` is the video's width / height.
    func show(text: String, withThumb: Bool, aspect: CGFloat, anchorX: CGFloat, barTop: CGFloat, containerWidth: CGFloat) {
        videoAspect = aspect
        label.stringValue = text
        let textWidth = ceil(label.attributedStringValue.size().width)
        let fit = TooltipMath.size(textWidth: textWidth, withThumb: withThumb, aspect: aspect, barTop: barTop)
        self.withThumb = fit.thumb
        thumbSize = TooltipMath.thumbSize(aspect: aspect, barTop: barTop)
        let target = TooltipMath.frame(anchorX: anchorX, size: fit.size, barTop: barTop, containerWidth: containerWidth)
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
        withoutActions {
            thumbLayer.contents = image
            thumbLayer.backgroundColor = (image == nil ? Theme.thumbPlaceholder : NSColor.clear).cgColor
        }
    }

    private func layoutCard() {
        let pad = Theme.tooltipPad
        let b = bounds
        let radius = min(Theme.tooltipRadius, b.height / 2)
        let h = ceil(label.intrinsicContentSize.height)
        withoutActions {
            card.frame = b
            card.cornerRadius = radius
            card.shadowPath = CGPath(roundedRect: b, cornerWidth: radius, cornerHeight: radius, transform: nil)
            wash.frame = b
            wash.cornerRadius = radius
            let innerRect = b.insetBy(dx: 0.5, dy: 0.5)
            inner.path = CGPath(roundedRect: innerRect, cornerWidth: radius - 0.5, cornerHeight: radius - 0.5, transform: nil)
            rim.frame = b
            let half = rimMask.lineWidth / 2
            rimMask.path = CGPath(
                roundedRect: b.insetBy(dx: half, dy: half), cornerWidth: radius - half, cornerHeight: radius - half, transform: nil)
            thumbLayer.isHidden = !withThumb
            thumbBorder.isHidden = !withThumb
            if withThumb {
                let area = CGRect(x: ((b.width - thumbSize.width) / 2).rounded(), y: pad, width: thumbSize.width, height: thumbSize.height)
                let corner = min(max(radius - pad, 0), area.width / 2, area.height / 2)
                thumbLayer.frame = area
                thumbLayer.cornerRadius = corner
                thumbBorder.frame = .zero
                thumbBorder.path = CGPath(roundedRect: area, cornerWidth: corner, cornerHeight: corner, transform: nil)
                label.frame = CGRect(
                    x: 12, y: b.height - Theme.tooltipCaptionH + ((Theme.tooltipCaptionH - h) / 2).rounded(),
                    width: b.width - 24, height: h)
            } else {
                label.frame = CGRect(x: 12, y: ((b.height - h) / 2).rounded(), width: b.width - 24, height: h)
            }
        }
    }
}
