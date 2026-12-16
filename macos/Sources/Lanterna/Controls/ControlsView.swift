import AppKit

/// Everything Lanterna draws over the video: the top gradient and title, the bottom bar, the OSD pill and
/// the centre glyph. It covers the whole window but only the bottom bar takes the pointer; everywhere
/// else the click goes through to the window. Coordinates have the origin at the top left.
final class ControlsView: NSView {
    let topBar = TopBarView()
    let bottomBar = BottomBarView()
    let osd = OSDView()
    let glyph = GlyphView()
    let tooltip = SeekTooltipView()

    /// Whether the bars are shown (the target of the fade, not its current opacity).
    private(set) var isShown = false

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        autoresizingMask = [.width, .height]
        for sub in [topBar, bottomBar, osd, glyph, tooltip] as [NSView] { addSubview(sub) }
        topBar.alphaValue = 0
        bottomBar.alphaValue = 0
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    // MARK: Layout

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        layoutChildren()
    }

    private func layoutChildren() {
        let w = bounds.width, h = bounds.height
        topBar.frame = CGRect(x: 0, y: 0, width: w, height: Theme.topH)
        bottomBar.frame = barFrame(shown: isShown)
        osd.frame.origin = CGPoint(x: ((w - Theme.osdW) / 2).rounded(), y: Theme.osdTop)
        glyph.frame.origin = CGPoint(x: ((w - Theme.glyphSurface) / 2).rounded(), y: ((h - Theme.glyphSurface) / 2).rounded())
    }

    /// Where the bar sits when shown, or `Theme.barSlide` lower when hidden.
    private func barFrame(shown: Bool) -> CGRect {
        let width = BarLayout.barWidth(clientWidth: bounds.width)
        return CGRect(
            x: ((bounds.width - width) / 2).rounded(),
            y: bounds.height - Theme.barMargin - Theme.barH + (shown ? 0 : Theme.barSlide),
            width: width, height: Theme.barH)
    }

    /// Whether `point` (in this view's coordinates) is on the bar, which is also where the pointer
    /// keeps the controls from hiding.
    func isOverBar(_ point: NSPoint) -> Bool { isShown && barFrame(shown: true).contains(point) }

    // MARK: Showing and hiding

    /// Fades the bars in (150 ms) or out (300 ms); the bottom bar also slides 8 pt.
    func setShown(_ shown: Bool, animated: Bool = true) {
        guard shown != isShown else { return }
        isShown = shown
        let target = barFrame(shown: shown)
        if !shown { tooltip.hide() }
        guard animated else {
            topBar.alphaValue = shown ? 1 : 0
            bottomBar.alphaValue = shown ? 1 : 0
            bottomBar.frame = target
            return
        }
        NSAnimationContext.runAnimationGroup { context in
            context.duration = shown ? Theme.fadeIn : Theme.fadeOut
            context.timingFunction = Theme.easeOut
            context.allowsImplicitAnimation = true
            topBar.animator().alphaValue = shown ? 1 : 0
            bottomBar.animator().alphaValue = shown ? 1 : 0
            bottomBar.animator().setFrameOrigin(target.origin)
        }
    }

    /// Where the seek tooltip anchors for a pointer at `fraction` of the seek bar: the x of that point
    /// and the top of the (shown) bar, in this view's coordinates.
    func seekAnchor(fraction: Double) -> (x: CGFloat, barTop: CGFloat) {
        let seek = bottomBar.seek
        let local = CGPoint(x: seek.frame.minX + Theme.knobR + CGFloat(min(max(fraction, 0), 1)) * (seek.frame.width - 2 * Theme.knobR), y: 0)
        let x = convert(local, from: bottomBar).x
        return (x, barFrame(shown: true).minY)
    }

    // MARK: Hit testing

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard isShown else { return nil }
        let hit = super.hitTest(point)
        return hit === self ? nil : hit
    }
}
