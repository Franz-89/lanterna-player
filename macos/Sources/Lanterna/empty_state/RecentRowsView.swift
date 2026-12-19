import AppKit
import ImageIO
import LanternaCore

/// The "Continue watching" part of the start screen: the heading and up to five rows, each with a thumbnail, the
/// file name and a progress line. Same geometry and colours as `draw_recent` in `windows/src/empty_state/empty.rs`; the view
/// covers the whole start-screen block and only the rows take the pointer.
final class RecentRowsView: NSView {
    /// A thumbnail is identified by the file and the position it shows.
    struct ThumbKey: Hashable {
        var path: String
        var position: Double
    }

    private(set) var entries: [RecentEntry] = []
    var images: [ThumbKey: CGImage] = [:] { didSet { needsDisplay = true } }
    /// A row was clicked (or pressed with VoiceOver).
    var onOpen: ((RecentEntry) -> Void)?
    private var hot: Int?
    private var pressed: Int?
    private var tracking: NSTrackingArea?
    private var elements: [RowElement] = []

    /// One row for assistive technology: a button that opens the file.
    private final class RowElement: NSAccessibilityElement {
        var press: (() -> Void)?
        override func accessibilityPerformPress() -> Bool {
            press?()
            return true
        }
    }

    override var isFlipped: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    init() {
        super.init(frame: .zero)
        setAccessibilityRole(.group)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func thumbKey(_ entry: RecentEntry) -> ThumbKey {
        ThumbKey(path: entry.path, position: RecentRules.resumePosition(entry) ?? 0)
    }

    /// Takes the rows to show.
    func setEntries(_ new: [RecentEntry]) {
        guard new != entries else { return }
        entries = new
        hot = nil
        pressed = nil
        let wanted = Set(new.map(thumbKey))
        images = images.filter { wanted.contains($0.key) }
        rebuildAccessibility()
        needsDisplay = true
    }

    /// Texts changed language: the heading is drawn from `Strings`, so only a redraw is needed.
    func refreshLanguage() {
        needsDisplay = true
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        rebuildAccessibility()
    }

    func rowRect(_ i: Int) -> CGRect {
        CGRect(x: 8, y: RecentRules.rowsY + CGFloat(i) * RecentRules.rowPitch, width: max(bounds.width - 16, 1), height: RecentRules.rowPitch - 4)
    }

    private func row(at point: NSPoint) -> Int? {
        entries.indices.first { rowRect($0).contains(point) }
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        row(at: convert(point, from: superview)) == nil ? nil : self
    }

    // MARK: Drawing

    override func draw(_ dirtyRect: NSRect) {
        guard !entries.isEmpty, let ctx = NSGraphicsContext.current?.cgContext else { return }
        PanelPaint.text(
            Strings.text(.continueWatching),
            in: CGRect(x: 12, y: RecentRules.headingY, width: max(bounds.width - 24, 1), height: RecentRules.headingH),
            font: .systemFont(ofSize: Theme.fontBody, weight: .regular), color: Theme.textDim, alignment: .left)
        for (i, entry) in entries.enumerated() { drawRow(ctx, i, entry) }
    }

    private func drawRow(_ ctx: CGContext, _ i: Int, _ entry: RecentEntry) {
        let r = rowRect(i)
        let background = pressed == i ? Theme.pressedBg : (hot == i ? Theme.hoverBg : Theme.buttonBg)
        PanelPaint.fill(ctx, r, radius: 6, background)
        let thumbH = max(r.height - 6, 1)
        let thumb = CGRect(x: r.minX + 4, y: r.minY + 3, width: thumbH * 16 / 9, height: thumbH)
        PanelPaint.fill(ctx, thumb, radius: 4, Theme.thumbPlaceholder)
        if let image = images[thumbKey(entry)] { drawThumbnail(ctx, image, in: thumb) }
        let x = thumb.maxX + 10
        let width = max(r.maxX - x - 10, 1)
        PanelPaint.text(
            RecentRules.name(entry), in: CGRect(x: x, y: r.minY, width: width, height: max(r.height - 4, 1)),
            font: .systemFont(ofSize: Theme.fontBody, weight: .regular), color: Theme.text, alignment: .left)
        let bar = CGRect(x: x, y: r.maxY - 5, width: width, height: 2)
        PanelPaint.fill(ctx, bar, radius: 1, Theme.sliderRest)
        let fraction = RecentRules.progress(entry)
        if fraction > 0 { PanelPaint.fill(ctx, CGRect(x: bar.minX, y: bar.minY, width: bar.width * fraction, height: bar.height), radius: 1, Theme.warm) }
    }

    /// The picture fills the rounded rectangle (cropped, not stretched).
    private func drawThumbnail(_ ctx: CGContext, _ image: CGImage, in rect: CGRect) {
        let scale = max(rect.width / CGFloat(image.width), rect.height / CGFloat(image.height))
        let size = CGSize(width: CGFloat(image.width) * scale, height: CGFloat(image.height) * scale)
        let target = CGRect(x: rect.midX - size.width / 2, y: rect.midY - size.height / 2, width: size.width, height: size.height)
        ctx.saveGState()
        ctx.addPath(CGPath(roundedRect: rect, cornerWidth: 4, cornerHeight: 4, transform: nil))
        ctx.clip()
        // The context is flipped: draw the image upright.
        ctx.translateBy(x: 0, y: target.minY + target.maxY)
        ctx.scaleBy(x: 1, y: -1)
        ctx.draw(image, in: target)
        ctx.restoreGState()
    }

    // MARK: Pointer

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: bounds, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area)
        tracking = area
    }

    override func mouseMoved(with event: NSEvent) { setHot(row(at: convert(event.locationInWindow, from: nil))) }
    override func mouseExited(with event: NSEvent) { setHot(nil) }

    private func setHot(_ index: Int?) {
        guard index != hot else { return }
        hot = index
        needsDisplay = true
    }

    override func mouseDown(with event: NSEvent) {
        pressed = row(at: convert(event.locationInWindow, from: nil))
        needsDisplay = true
    }

    override func mouseDragged(with event: NSEvent) {
        let over = row(at: convert(event.locationInWindow, from: nil))
        if let pressed, over != pressed {
            self.pressed = nil
            needsDisplay = true
        }
    }

    override func mouseUp(with event: NSEvent) {
        let over = row(at: convert(event.locationInWindow, from: nil))
        let was = pressed
        pressed = nil
        needsDisplay = true
        if let was, was == over { onOpen?(entries[was]) }
    }

    // MARK: Accessibility

    private func rebuildAccessibility() {
        elements = entries.enumerated().map { i, entry in
            let element = RowElement()
            element.setAccessibilityRole(.button)
            element.setAccessibilityLabel(RecentRules.name(entry))
            element.setAccessibilityParent(self)
            element.setAccessibilityFrameInParentSpace(rowRect(i))
            element.press = { [weak self] in self?.onOpen?(entry) }
            return element
        }
        setAccessibilityChildren(elements)
        setAccessibilityLabel(Strings.text(.continueWatching))
    }
}
