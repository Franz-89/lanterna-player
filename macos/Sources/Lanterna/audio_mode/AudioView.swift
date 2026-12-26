import AppKit

/// What the audio window shows besides the bar: the cover (the lantern when the file has none), the title and
/// the "Artista · Album" line (`windows/src/audio_mode/layout.rs`). Compact it fills the left of the window; in
/// fullscreen it is a large cover in the middle with the text below. It takes no pointer: clicks and drags
/// reach the window.
final class AudioView: NSView {
    /// The cover image; `nil` draws the lantern.
    var cover: CGImage? { didSet { needsDisplay = true } }
    var title = "" { didSet { if title != oldValue { contentChanged() } } }
    var details = "" { didSet { if details != oldValue { contentChanged() } } }
    private(set) var layoutInfo = AudioGeometry.Layout(
        bounds: .zero, cover: .zero, title: .zero, details: nil, centered: false)

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    private var placement: (client: CGSize, inset: CGFloat, compact: Bool)?

    /// Places the view in `client` (the layout area of the window, `inset` below the window's top edge).
    func place(client: CGSize, inset: CGFloat, compact: Bool) {
        placement = (client, inset, compact)
        let layout = AudioGeometry.layout(client: client, compact: compact, hasDetails: !details.isEmpty)
        layoutInfo = layout
        let frame = layout.bounds.offsetBy(dx: 0, dy: inset)
        if self.frame != frame { self.frame = frame }
        needsDisplay = true
    }

    /// The text changed: the details line may appear or go, which changes the block.
    private func contentChanged() {
        if let placement { place(client: placement.client, inset: placement.inset, compact: placement.compact) }
        needsDisplay = true
        NSAccessibility.post(element: self, notification: .layoutChanged)
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        needsDisplay = true
    }

    // MARK: Drawing

    override func draw(_ dirtyRect: NSRect) {
        guard let g = NSGraphicsContext.current?.cgContext else { return }
        let coverRect = layoutInfo.cover
        let radius = min(Theme.audioCoverRadius, coverRect.width / 2)
        let scale = window?.backingScaleFactor ?? 2
        if let cover {
            g.saveGState()
            g.addPath(CGPath(roundedRect: coverRect, cornerWidth: radius, cornerHeight: radius, transform: nil))
            g.clip()
            // The context is flipped: draw the image upright, filling the square and cropping the excess.
            let w = CGFloat(cover.width), h = CGFloat(cover.height)
            let k = max(coverRect.width / w, coverRect.height / h)
            let drawn = CGRect(
                x: coverRect.midX - w * k / 2, y: coverRect.midY - h * k / 2, width: w * k, height: h * k)
            g.translateBy(x: 0, y: drawn.minY + drawn.maxY)
            g.scaleBy(x: 1, y: -1)
            g.interpolationQuality = .high
            g.draw(cover, in: drawn)
            g.restoreGState()
        } else {
            PanelPaint.fill(g, coverRect, radius: radius, Theme.floatingGlass)
            Draw.wash(g, coverRect, radius, Theme.glassWash.map { NSColor.white.withAlphaComponent($0) })
            g.saveGState()
            g.addPath(CGPath(roundedRect: coverRect.insetBy(dx: 2, dy: 2), cornerWidth: radius, cornerHeight: radius, transform: nil))
            g.clip()
            let k = min(coverRect.width / 180, 1.7)
            g.translateBy(x: coverRect.midX, y: coverRect.midY)
            g.scaleBy(x: k, y: k)
            g.translateBy(x: -Theme.lanternSize / 2, y: -Theme.lanternSize / 2)
            LanternArt.draw(g)
            g.restoreGState()
        }
        PanelPaint.stroke(g, coverRect, radius: radius, width: Theme.hairline(scale: scale), Theme.buttonBorder)

        PanelPaint.text(title, in: textRect(title, layoutInfo.title, Theme.titleFont), font: Theme.titleFont, color: Theme.text, alignment: .left)
        if let line = layoutInfo.details {
            let font = NSFont.systemFont(ofSize: Theme.fontSmall)
            PanelPaint.text(details, in: textRect(details, line, font), font: font, color: Theme.textDim, alignment: .left)
        }
    }

    /// Centred text is drawn in a box as wide as the text, so it sits in the middle of the block.
    private func textRect(_ text: String, _ rect: CGRect, _ font: NSFont) -> CGRect {
        guard layoutInfo.centered else { return rect }
        let width = min(ceil((text as NSString).size(withAttributes: [.font: font]).width) + 2, rect.width)
        return CGRect(x: rect.minX + (rect.width - width) / 2, y: rect.minY, width: width, height: rect.height)
    }

    // MARK: Accessibility

    override func isAccessibilityElement() -> Bool { false }

    /// The title and the details line, as two text elements.
    override func accessibilityChildren() -> [Any]? {
        var lines: [(String, CGRect)] = [(title, layoutInfo.title)]
        if let details = layoutInfo.details { lines.append((self.details, details)) }
        return lines.filter { !$0.0.isEmpty }.map { text, rect in
            let element = NSAccessibilityElement()
            element.setAccessibilityRole(.staticText)
            element.setAccessibilityLabel(text)
            element.setAccessibilityValue(text)
            element.setAccessibilityEnabled(true)
            element.setAccessibilityParent(self)
            element.setAccessibilityFrameInParentSpace(rect)
            return element
        }
    }
}
