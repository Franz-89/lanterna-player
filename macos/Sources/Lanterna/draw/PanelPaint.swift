import AppKit

/// Drawing helpers of the side panels (settings and About): rounded fills and strokes, the focus ring, the
/// symbols and the text boxes, all in a flipped view with the origin at the top left.
enum PanelPaint {
    private static var symbols: [String: NSImage] = [:]

    static func fill(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat, _ color: NSColor) {
        ctx.setFillColor(color.cgColor)
        ctx.addPath(CGPath(roundedRect: rect, cornerWidth: min(radius, rect.width / 2), cornerHeight: min(radius, rect.height / 2), transform: nil))
        ctx.fillPath()
    }

    static func stroke(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat, width: CGFloat, _ color: NSColor) {
        let inner = rect.insetBy(dx: width / 2, dy: width / 2)
        let r = max(radius - width / 2, 0)
        ctx.setStrokeColor(color.cgColor)
        ctx.setLineWidth(width)
        ctx.addPath(CGPath(roundedRect: inner, cornerWidth: min(r, inner.width / 2), cornerHeight: min(r, inner.height / 2), transform: nil))
        ctx.strokePath()
    }

    static func focus(_ ctx: CGContext, _ rect: CGRect, radius: CGFloat) {
        let outer = rect.insetBy(dx: -3, dy: -3)
        stroke(ctx, outer, radius: radius + 3, width: 3, NSColor.black.withAlphaComponent(0.65))
        stroke(ctx, outer, radius: radius + 3, width: 2, Theme.focusRing)
    }

    static func symbol(_ name: String, in rect: CGRect) {
        let image: NSImage
        if let cached = symbols[name] {
            image = cached
        } else {
            let config = NSImage.SymbolConfiguration(pointSize: Theme.chevronSize, weight: .medium)
                .applying(NSImage.SymbolConfiguration(paletteColors: [Theme.icon]))
            guard let made = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(config) else { return }
            symbols[name] = made
            image = made
        }
        let size = image.size
        let target = CGRect(x: rect.midX - size.width / 2, y: rect.midY - size.height / 2, width: size.width, height: size.height)
        image.draw(in: target, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
    }

    static func text(_ text: String, in rect: CGRect, font: NSFont, color: NSColor, alignment: NSTextAlignment, wrap: Bool = false) {
        let style = NSMutableParagraphStyle()
        style.alignment = alignment
        style.lineBreakMode = wrap ? .byWordWrapping : .byTruncatingTail
        let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color, .paragraphStyle: style]
        let string = NSAttributedString(string: text, attributes: attributes)
        var box = rect
        if !wrap {
            // Centred on the rectangle's height, like the Windows text boxes.
            let height = ceil(string.size().height)
            box = CGRect(x: rect.minX, y: rect.minY + (rect.height - height) / 2, width: rect.width, height: height)
        }
        string.draw(with: box, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
    }

    /// The tint of a part under the pointer: pressed wins over hovered.
    static func highlight(pressed: Bool, hovered: Bool) -> NSColor? {
        if pressed { return Theme.pressedBg }
        if hovered { return Theme.hoverBg }
        return nil
    }

    /// The round close button in a side panel's header.
    static func closeButton(_ ctx: CGContext, _ rect: CGRect, highlight: NSColor?, focused: Bool, hairline: CGFloat) {
        fill(ctx, rect, radius: rect.height / 2, highlight ?? Theme.buttonBg)
        stroke(ctx, rect, radius: rect.height / 2, width: hairline, Theme.buttonBorder)
        symbol(Theme.symbolClose, in: rect)
        if focused { focus(ctx, rect, radius: rect.height / 2) }
    }

    /// The thin scroll bar of a side panel: its length is the share of the content the viewport shows (at least
    /// `minimumHeight`), its position the share scrolled away. `top` is where the viewport starts.
    static func scrollThumb(
        _ ctx: CGContext, x: CGFloat, top: CGFloat, viewport: CGFloat, offset: CGFloat, maximum: CGFloat, minimumHeight: CGFloat = 0
    ) {
        let h = min(max(viewport * viewport / (viewport + maximum), minimumHeight), viewport)
        let y = top + (viewport - h) * offset / maximum
        fill(ctx, CGRect(x: x, y: y, width: 3, height: h), radius: 1.5, Theme.sliderBuffered)
    }
}
