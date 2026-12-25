import AppKit
import LanternaCore

/// What the window shows while no file is playing: the lantern, the name, a hint and the "Apri file"
/// button, in a 448 × 320 block centred in the window. Same geometry and colours as
/// `windows/src/empty_state/empty.rs`. Only the button takes the pointer.
///
/// The lantern (a 224 × 224 area) shrinks down to .55 in short windows so the error pill always fits
/// above the lens, as on Windows (`windows/src/draw/scene.rs`, `empty_state`).
final class EmptyStateView: NSView {
    private let lantern = LanternView()
    private let block = FlippedView()
    private let name = NSTextField(labelWithString: Strings.appName)
    private let hint = NSTextField(labelWithString: Strings.emptyHint)
    private let button = EmptyButton()
    /// "Convert…", beside the open button where conversion is offered.
    private let convertButton: EmptyButton? = convertAvailable() ? EmptyButton(title: .convert, icon: nil) : nil
    private let rows = RecentRowsView()
    private let thumbnails = RecentThumbnails()
    /// The unfinished files offered under the button, newest first (already limited to five).
    private var recentEntries: [RecentEntry] = []
    /// How many rows fit in the window now.
    private var shownRows = 0

    /// Called when the "Apri file" button is clicked.
    var onOpen: (() -> Void)? {
        get { button.onClick }
        set { button.onClick = newValue }
    }

    /// Called when the "Convert…" button is clicked.
    var onConvert: (() -> Void)? {
        get { convertButton?.onClick }
        set { convertButton?.onClick = newValue }
    }

    /// Gives the "Convert…" button back to assistive technology, after the panel it opened closed.
    func focusConvertButton() {
        guard !isHidden, let convertButton else { return }
        NSAccessibility.post(element: convertButton, notification: .focusedUIElementChanged)
    }

    /// A row of "Continue watching" was chosen.
    var onOpenRecent: ((RecentEntry) -> Void)? {
        get { rows.onOpen }
        set { rows.onOpen = newValue }
    }

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        autoresizingMask = [.width, .height]
        block.frame = CGRect(x: 0, y: 0, width: Theme.emptyW, height: Theme.emptyH)
        for (field, font) in [(name, Theme.emptyNameFont), (hint, Theme.emptyHintFont)] {
            field.font = font
            field.alignment = .center
            field.lineBreakMode = .byTruncatingTail
            block.addSubview(field)
        }
        name.textColor = Theme.text
        hint.textColor = Theme.textDim
        // Windows rects: name (0, 142, W, 48), hint (16, 190, W - 32, 26), text centred in each.
        name.frame = centred(CGRect(x: 0, y: 142, width: Theme.emptyW, height: 48), name)
        hint.frame = centred(CGRect(x: 16, y: 190, width: Theme.emptyW - 32, height: 26), hint)
        placeButtons(blockWidth: Theme.emptyW, y: Theme.emptyH - Theme.emptyButtonH - 40, height: Theme.emptyButtonH)
        block.addSubview(button)
        if let convertButton { block.addSubview(convertButton) }
        block.addSubview(rows)
        addSubview(lantern)
        addSubview(block)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// The interface language changed: the hint and the button take the new text (the name is the same everywhere).
    func refreshLanguage() {
        name.stringValue = Strings.appName
        hint.stringValue = Strings.emptyHint
        rows.refreshLanguage()
        button.refreshLanguage()
        convertButton?.refreshLanguage()
        relayout()
    }

    /// Takes the files to continue (at most five; the window shows the ones that fit).
    func setRecents(_ entries: [RecentEntry]) {
        guard entries != recentEntries else { return }
        recentEntries = entries
        relayout()
    }

    /// The window shows a file: the thumbnail maker is not needed until the start screen is back.
    func stopThumbnails() { thumbnails.stop() }

    /// Asks for the thumbnails of the rows shown that are not on hand yet.
    func loadThumbnails() {
        guard !isHidden, shownRows > 0 else { return }
        // An address has no thumbnail: reading it would use the network just to show the start screen.
        let missing = recentEntries.prefix(shownRows).filter { !SourceName.isAddress($0.path) && rows.images[rows.thumbKey($0)] == nil }
        guard !missing.isEmpty else { return }
        thumbnails.request(missing.map { ($0.path, RecentRules.resumePosition($0) ?? 0) }) { [weak self] path, position, image in
            self?.rows.images[RecentRowsView.ThumbKey(path: path, position: position)] = image
        }
    }

    override var isHidden: Bool {
        didSet { if !isHidden, oldValue { loadThumbnails() } }
    }

    private func centred(_ rect: CGRect, _ field: NSTextField) -> CGRect {
        let h = ceil(field.intrinsicContentSize.height)
        return CGRect(x: rect.minX, y: rect.midY - h / 2, width: rect.width, height: h)
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        relayout()
    }

    /// Places the block: the lantern, the name, the hint and the button, or, when files can be continued and at
    /// least one row fits, a small lantern, the name, the button, the heading and the rows (as on Windows).
    private func relayout() {
        let size = bounds.size
        shownRows = RecentRules.visibleRows(client: size, entries: recentEntries.count)
        let rowsShown = shownRows > 0
        let blockSize = RecentRules.size(client: size, rows: shownRows)
        let y = ((size.height - blockSize.height) / 2).rounded()
        block.frame = CGRect(x: ((size.width - blockSize.width) / 2).rounded(), y: y, width: blockSize.width, height: blockSize.height)
        hint.isHidden = rowsShown
        rows.isHidden = !rowsShown
        if rowsShown {
            let top = RecentRules.lanternSlot
            name.frame = centred(CGRect(x: 0, y: top, width: blockSize.width, height: RecentRules.titleH), name)
            placeButtons(blockWidth: blockSize.width, y: top + RecentRules.buttonY, height: RecentRules.buttonH)
            // The small lantern's art starts at the top of the block, centred above the name.
            let g = Theme.lanternSize, k = Theme.lanternCompact
            lantern.scale = k
            lantern.frame = CGRect(
                x: ((size.width - g) / 2).rounded(), y: (y - g / 2 - (Theme.lanternTop - g / 2) * k).rounded(), width: g, height: g)
            rows.frame = block.bounds
            rows.setEntries(Array(recentEntries.prefix(shownRows)))
            loadThumbnails()
            return
        }
        rows.setEntries([])
        name.frame = centred(CGRect(x: 0, y: 142, width: Theme.emptyW, height: 48), name)
        hint.frame = centred(CGRect(x: 16, y: 190, width: Theme.emptyW - 32, height: 26), hint)
        placeButtons(blockWidth: Theme.emptyW, y: Theme.emptyH - Theme.emptyButtonH - 40, height: Theme.emptyButtonH)
        let g = Theme.lanternSize
        let k = Self.lanternScale(blockTop: y)
        lantern.scale = k
        lantern.frame = CGRect(
            x: ((size.width - g) / 2).rounded(), y: (y + (Theme.lanternBase - g / 2) * (1 - k)).rounded(), width: g, height: g)
    }

    /// The open button, and the convert button beside it, in the middle of the block (where the core puts them).
    private func placeButtons(blockWidth: CGFloat, y: CGFloat, height: CGFloat) {
        let buttons = [button] + [convertButton].compactMap { $0 }
        let places = startScreenButtons(blockW: Float(blockWidth), buttonW: Float(Theme.emptyButtonW), count: UInt32(buttons.count))
        for (view, place) in zip(buttons, places) {
            view.frame = CGRect(x: CGFloat(place.x), y: y, width: CGFloat(place.width), height: height)
        }
    }

    /// Scale of the lantern for a block whose top is at `blockTop`: 1 when there is room, down to .55 so
    /// the lens stays below the error pill.
    static func lanternScale(blockTop: CGFloat) -> CGFloat {
        let k = (blockTop + Theme.lanternBase - Theme.osdPillH - 16) / (Theme.lanternBase - Theme.lanternTop)
        return min(max(k, 0.55), 1)
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = super.hitTest(point)
        return hit === button || hit === rows || (hit != nil && hit === convertButton) ? hit : nil
    }
}

/// A plain view with the origin at the top left, like the Windows coordinates the layout is written in.
private final class FlippedView: NSView {
    override var isFlipped: Bool { true }
}

/// The lantern: bow, amber lens with a hot core, two caps and two radial glows (`empty::lantern`).
private final class LanternView: NSView {
    var scale: CGFloat = 1 { didSet { needsDisplay = true } }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func draw(_ dirtyRect: NSRect) {
        guard let g = NSGraphicsContext.current?.cgContext else { return }
        // Scale about the centre of the 224 area.
        g.translateBy(x: bounds.midX, y: bounds.midY)
        g.scaleBy(x: scale, y: scale)
        g.translateBy(x: -bounds.midX, y: -bounds.midY)
        LanternArt.draw(g)
    }
}

/// The lantern in the 224 × 224 area of the empty state, drawn in a flipped context at the origin. The empty
/// state and the About panel share it.
enum LanternArt {
    static func draw(_ g: CGContext) {
        let cx = Theme.lanternSize / 2
        let warm = Theme.warm, honey = Theme.honey, cream = Theme.cream
        Draw.glow(g, cx, 111, 110, Theme.warmGlow)
        Draw.glow(g, cx, 99, 50, warm.withAlphaComponent(0.26))

        Draw.stroke(CGRect(x: cx - 11, y: Theme.lanternTop, width: 22, height: 26), 11, 2.6, warm)
        let lens = CGRect(x: cx - 21, y: 73, width: 42, height: 53)
        Draw.wash(g, lens, 10, [honey.faded(0.50), warm.faded(0.15), warm.faded(0.40), honey.faded(0.80)])
        Draw.stroke(lens, 10, 2, warm)
        Draw.fill(CGRect(x: cx - 16, y: 82, width: 2, height: 23), 1, cream.faded(0.60))
        Draw.glow(g, cx, 101, 31, warm.faded(0.85))
        Draw.fill(CGRect(x: cx - 5.5, y: 87, width: 11, height: 25), 5.5, cream)
        Draw.fill(CGRect(x: cx - 2.5, y: 92, width: 5, height: 18), 2.5, Theme.text)
        for y in [67, Theme.lanternBase - 9] {
            let cap = CGRect(x: cx - 25, y: y, width: 50, height: 9)
            Draw.wash(g, cap, 4.5, [cream, warm, warm, honey])
            Draw.rim(g, cap, 4.5)
        }
    }
}

/// A button of the start screen ("Apri file", "Convert…"): 154 × 44 amber capsule with a 1 px rim, the label in ink
/// colour with a symbol before it on the first; pressed, it shrinks by 2 × 1.
final class EmptyButton: NSView {
    var onClick: (() -> Void)?
    private let icon = NSImageView()
    private let label: NSTextField
    private let title: Key
    private var pressed = false { didSet { needsDisplay = true } }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    /// The icon and label are drawn parts of the button: a click on them belongs to the button.
    override func hitTest(_ point: NSPoint) -> NSView? { frame.contains(point) ? self : nil }

    init(title: Key = .openFile, icon symbol: MaterialIcon? = .folder) {
        self.title = title
        label = NSTextField(labelWithString: Strings.text(title))
        super.init(frame: .zero)
        label.font = .systemFont(ofSize: Theme.fontBody, weight: .semibold)
        label.textColor = Theme.ink
        if let symbol {
            icon.image = IconArt.image(symbol, size: Theme.panelIconSize)
            icon.contentTintColor = Theme.ink
            addSubview(icon)
        }
        addSubview(label)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(Strings.text(title))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        layoutContent()
    }

    /// The label takes the new language; the icon and the label stay centred as a pair.
    func refreshLanguage() {
        label.stringValue = Strings.text(title)
        setAccessibilityLabel(Strings.text(title))
        layoutContent()
    }

    private func layoutContent() {
        let newSize = bounds.size
        let textW = ceil(label.intrinsicContentSize.width), h = ceil(label.intrinsicContentSize.height)
        // The symbol takes 18 points and 6 more to the text.
        let lead: CGFloat = icon.superview == nil ? 0 : 24
        let x = (newSize.width - (textW + lead + (lead > 0 ? 2 : 4))) / 2
        icon.frame = CGRect(x: x, y: 0, width: 18, height: newSize.height)
        label.frame = CGRect(x: x + lead, y: (newSize.height - h) / 2, width: textW + 4, height: h)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let g = NSGraphicsContext.current?.cgContext else { return }
        let face = pressed ? bounds.insetBy(dx: 2, dy: 1) : bounds
        Draw.wash(g, face, face.height / 2, [Theme.cream, Theme.warm, Theme.warm, Theme.honey])
        Draw.rim(g, face, face.height / 2)
    }

    override func mouseDown(with event: NSEvent) { pressed = true }

    override func mouseDragged(with event: NSEvent) {
        pressed = bounds.contains(convert(event.locationInWindow, from: nil))
    }

    override func mouseUp(with event: NSEvent) {
        guard pressed else { return }
        pressed = false
        if bounds.contains(convert(event.locationInWindow, from: nil)) { onClick?() }
    }

    override func accessibilityPerformPress() -> Bool {
        onClick?()
        return true
    }
}

/// Drawing helpers shared by the lantern and the button (Windows `Canvas`).
enum Draw {
    /// The gradient stops of every wash and rim (`ui/gfx.rs`, `gradient`).
    private static let locations: [CGFloat] = [0, 0.24, 0.68, 1]

    static func fill(_ rect: CGRect, _ radius: CGFloat, _ color: NSColor) {
        color.setFill()
        NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius).fill()
    }

    static func stroke(_ rect: CGRect, _ radius: CGFloat, _ width: CGFloat, _ color: NSColor) {
        let path = NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius)
        path.lineWidth = width
        color.setStroke()
        path.stroke()
    }

    /// A radial glow: `inner` at the centre fading linearly to transparent at `radius`.
    static func glow(_ g: CGContext, _ x: CGFloat, _ y: CGFloat, _ radius: CGFloat, _ inner: NSColor) {
        let space = CGColorSpace(name: CGColorSpace.sRGB)!
        let colors = [inner.cgColor, inner.withAlphaComponent(0).cgColor] as CFArray
        guard let gradient = CGGradient(colorsSpace: space, colors: colors, locations: [0, 1]) else { return }
        g.drawRadialGradient(
            gradient, startCenter: CGPoint(x: x, y: y), startRadius: 0, endCenter: CGPoint(x: x, y: y), endRadius: radius, options: [])
    }

    private static func vertical(_ g: CGContext, _ rect: CGRect, _ colors: [NSColor]) {
        let space = CGColorSpace(name: CGColorSpace.sRGB)!
        guard let gradient = CGGradient(colorsSpace: space, colors: colors.map(\.cgColor) as CFArray, locations: locations) else { return }
        g.drawLinearGradient(
            gradient, start: CGPoint(x: rect.minX, y: rect.minY), end: CGPoint(x: rect.minX, y: rect.maxY), options: [])
    }

    /// A rounded rectangle filled with a top-to-bottom gradient.
    static func wash(_ g: CGContext, _ rect: CGRect, _ radius: CGFloat, _ colors: [NSColor]) {
        g.saveGState()
        g.addPath(CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil))
        g.clip()
        vertical(g, rect, colors)
        g.restoreGState()
    }

    /// A thin bright edge, brighter at the top, drawn just inside the rectangle.
    static func rim(_ g: CGContext, _ rect: CGRect, _ radius: CGFloat) {
        let w: CGFloat = 0.75
        let inner = rect.insetBy(dx: w / 2, dy: w / 2)
        let r = max(radius - w / 2, 0)
        g.saveGState()
        g.addPath(CGPath(roundedRect: inner, cornerWidth: r, cornerHeight: r, transform: nil))
        g.setLineWidth(w)
        g.replacePathWithStrokedPath()
        g.clip()
        vertical(g, rect, Theme.rim)
        g.restoreGState()
    }
}
