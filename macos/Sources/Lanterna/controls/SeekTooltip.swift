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

    /// Room a text field needs beyond the width of its text, or it ellipsises ("Chapter two" as "Chapter…").
    static let fieldSlack: CGFloat = 4

    /// Height of the text under the thumbnail: the time alone, or the chapter name and the time.
    static func textBlock(hasChapter: Bool) -> CGFloat { hasChapter ? 48 : Theme.tooltipCaptionH }

    /// The thumbnail area for a video of the given aspect (width / height): 208 wide, at most 118 high,
    /// and no taller than the room above the bar (`barTop` is the bar's top edge, `.infinity` for no limit).
    static func thumbSize(aspect: CGFloat, barTop: CGFloat = .infinity, hasChapter: Bool = false) -> CGSize {
        let a = aspect.isFinite && aspect > 0 ? aspect : 16.0 / 9.0
        let w = Theme.tooltipThumbW
        let room = max(barTop - Theme.tooltipGap - textBlock(hasChapter: hasChapter) - Theme.tooltipPad - edgeInset, 0)
        let h = min(w / a, Theme.tooltipThumbMaxH, room)
        return CGSize(width: min(h * a, w), height: h)
    }

    /// The size of the tooltip for a time `textWidth` wide and a chapter name `chapterWidth` wide (0 for none),
    /// and whether it shows a thumbnail (false when there is no room for one). Without a thumbnail a chapter
    /// makes a two-line card; with one the lines go under the picture.
    static func size(
        textWidth: CGFloat, chapterWidth: CGFloat = 0, withThumb: Bool, aspect: CGFloat, barTop: CGFloat = .infinity
    ) -> (size: CGSize, thumb: Bool) {
        let pad = Theme.tooltipPad
        let hasChapter = chapterWidth > 0
        let text = textWidth + 32
        let thumb = thumbSize(aspect: aspect, barTop: barTop, hasChapter: hasChapter)
        guard withThumb, thumb.width > 1, thumb.height > 1 else {
            if hasChapter {
                return (CGSize(width: min(max(chapterWidth + 24, text), Theme.tooltipCaptionMaxW), height: 50), false)
            }
            return (CGSize(width: min(text, Theme.tooltipCaptionMaxW), height: Theme.tooltipCaptionH), false)
        }
        let width = min(max(thumb.width + 2 * pad, text), Theme.tooltipMaxW)
        return (CGSize(width: width, height: pad + thumb.height + textBlock(hasChapter: hasChapter)), true)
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
    private let card = GlassLayer(tint: Theme.floatingGlass, radius: Theme.tooltipRadius)
    private let thumbLayer = CALayer()
    private let thumbBorder = CAShapeLayer()
    private let label = NSTextField(labelWithString: "")
    private let chapterLabel = NSTextField(labelWithString: "")
    private var hasChapter = false
    private var withThumb = false
    private var videoAspect: CGFloat = 16.0 / 9.0
    private var lastShow: (text: String, chapter: String?, withThumb: Bool, anchorX: CGFloat, barTop: CGFloat, containerWidth: CGFloat)?
    private var thumbSize = CGSize.zero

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
        hasChapter = name != nil
        chapterLabel.stringValue = name ?? ""
        label.textColor = hasChapter ? Theme.textDim : Theme.tooltipText
        let textWidth = ceil(label.attributedStringValue.size().width) + TooltipMath.fieldSlack
        let chapterWidth = name == nil ? 0 : ceil(chapterLabel.attributedStringValue.size().width) + TooltipMath.fieldSlack
        let fit = TooltipMath.size(
            textWidth: textWidth, chapterWidth: chapterWidth, withThumb: withThumb, aspect: aspect, barTop: barTop)
        self.withThumb = fit.thumb
        thumbSize = TooltipMath.thumbSize(aspect: aspect, barTop: barTop, hasChapter: hasChapter)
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
        let pad = Theme.tooltipPad
        let b = bounds
        let radius = min(Theme.tooltipRadius, b.height / 2)
        let h = ceil(label.intrinsicContentSize.height)
        // Window text lines are 20 high: the chapter line, then the time line (or the time alone, centred in the caption).
        let line: CGFloat = 20
        func centred(_ field: NSTextField, in box: CGRect) {
            let fh = min(ceil(field.intrinsicContentSize.height), box.height)
            field.frame = CGRect(x: box.minX, y: box.minY + ((box.height - fh) / 2).rounded(), width: box.width, height: fh)
        }
        withoutActions {
            card.frame = b
            thumbLayer.isHidden = !withThumb
            thumbBorder.isHidden = !withThumb
            chapterLabel.isHidden = !hasChapter
            if withThumb {
                let area = CGRect(x: ((b.width - thumbSize.width) / 2).rounded(), y: pad, width: thumbSize.width, height: thumbSize.height)
                let corner = min(max(radius - pad, 0), area.width / 2, area.height / 2)
                thumbLayer.frame = area
                thumbLayer.cornerRadius = corner
                thumbBorder.frame = .zero
                thumbBorder.path = CGPath(roundedRect: area, cornerWidth: corner, cornerHeight: corner, transform: nil)
                if hasChapter {
                    centred(chapterLabel, in: CGRect(x: area.minX, y: area.maxY + 4, width: area.width, height: line))
                    centred(label, in: CGRect(x: 12, y: area.maxY + 24, width: b.width - 24, height: line))
                } else {
                    label.frame = CGRect(
                        x: 12, y: b.height - Theme.tooltipCaptionH + ((Theme.tooltipCaptionH - h) / 2).rounded(),
                        width: b.width - 24, height: h)
                }
            } else if hasChapter {
                centred(chapterLabel, in: CGRect(x: 12, y: 5, width: b.width - 24, height: line))
                centred(label, in: CGRect(x: 12, y: 25, width: b.width - 24, height: line))
            } else {
                label.frame = CGRect(x: 12, y: ((b.height - h) / 2).rounded(), width: b.width - 24, height: h)
            }
        }
    }
}
