import AppKit

/// Everything Lanterna draws over the video: the top gradient and title, the bottom bar, the OSD capsule and
/// the centre glyph. It covers the whole window but only the bottom bar takes the pointer; everywhere
/// else the click goes through to the window. Coordinates have the origin at the top left.
final class ControlsView: NSView {
    /// What assistive technology sees of the picture; the first subview, so it comes first in reading order.
    let videoArea = VideoAreaView()
    let topBar = TopBarView()
    let bottomBar = BottomBarView()
    let osd = OSDView()
    let glyph = GlyphView()
    let tooltip = SeekTooltipView()
    /// The 360 compass (hidden for flat video), top right.
    let compass = CompassView()

    /// Whether the bars are shown (the target of the fade, not its current opacity).
    private(set) var isShown = false
    /// How far the settings panel is shown (0 to 1): the bar, messages, tooltip and compass lay out in what
    /// it leaves of the width, and the bar dims.
    private(set) var settingsProgress: CGFloat = 0

    /// Whether the compact Picture-in-Picture layout is on: the compact bar, no title, no compass.
    private(set) var isPip = false

    /// Width of the area left of the settings panel.
    var contentWidth: CGFloat { SettingsLayout.contentWidth(client: bounds.width, progress: settingsProgress) }

    private var shownAlpha: CGFloat { isShown ? SettingsLayout.barDim(progress: settingsProgress) : 0 }

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        autoresizingMask = [.width, .height]
        for sub in [videoArea, topBar, bottomBar, compass, osd, glyph, tooltip] as [NSView] { addSubview(sub) }
        topBar.alphaValue = 0
        bottomBar.alphaValue = 0
        compass.alphaValue = 0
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
        videoArea.frame = bounds
        bottomBar.frame = barFrame()
        compass.frame.origin = CompassGeometry.origin(containerWidth: contentWidth)
        placeOSD()
        glyph.frame.origin = CGPoint(x: ((contentWidth - Theme.glyphSurface) / 2).rounded(), y: ((h - Theme.glyphSurface) / 2).rounded())
    }

    func setPip(_ on: Bool) {
        guard on != isPip else { return }
        isPip = on
        topBar.isHidden = on
        bottomBar.setMode(on ? .pip : .full)
        if on { compass.alphaValue = 0 } else if isShown { compass.alphaValue = 1 }
        layoutChildren()
    }

    /// The settings panel is `progress` shown: lays out in the remaining width and dims the bar.
    func setSettingsProgress(_ progress: CGFloat) {
        settingsProgress = progress
        layoutChildren()
        if isShown { bottomBar.alphaValue = shownAlpha }
    }

    /// Where the bar sits. It stays here while hidden: the slide is an animation of the layer, and a hidden bar
    /// takes no pointer.
    private func barFrame() -> CGRect {
        if isPip {
            let width = BarLayout.pipBarWidth(clientWidth: bounds.width)
            return CGRect(
                x: ((bounds.width - width) / 2).rounded(), y: bounds.height - Theme.pipBarMargin - Theme.pipBarH,
                width: width, height: Theme.pipBarH)
        }
        let width = SettingsLayout.barWidth(client: bounds.width, progress: settingsProgress)
        return CGRect(
            x: max(((contentWidth - width) / 2).rounded(), 0), y: bounds.height - Theme.barMargin - Theme.barH,
            width: width, height: Theme.barH)
    }

    /// Shows a message in the OSD capsule, placed clear of the title.
    func showOSD(_ text: String, hold: TimeInterval) {
        osd.show(text, hold: hold, maxWidth: contentWidth - 16)
        placeOSD()
    }

    /// The capsule sits 20 pt from the top, or 54 when the title (visible with the controls) would run
    /// into it.
    private func placeOSD() {
        let x = ((contentWidth - Theme.osdW) / 2).rounded()
        let pillLeft = (contentWidth - osd.pillWidth) / 2
        let collides = isShown && !isPip && topBar.titleEnd + 12 > pillLeft
        osd.frame.origin = CGPoint(x: x, y: isPip ? Theme.pipOsdTop : collides ? Theme.osdTopBelowTitle : Theme.osdTop)
    }

    /// Whether `point` (in this view's coordinates) is on the bar, which is also where the pointer
    /// keeps the controls from hiding.
    func isOverBar(_ point: NSPoint) -> Bool { isShown && barFrame().contains(point) }

    /// Whether `point` is on the compass (which also keeps the controls from hiding).
    func isOverCompass(_ point: NSPoint) -> Bool { isShown && !isPip && !compass.isHidden && compass.frame.contains(point) }

    // MARK: Showing and hiding

    /// Fades the bars in (220 ms) or out (240 ms); the bottom bar also slides 11 pt, on the settling curve
    /// (a short overshoot on the way in).
    func setShown(_ shown: Bool, animated: Bool = true) {
        guard shown != isShown else { return }
        isShown = shown
        if !shown { tooltip.hide() }
        compass.setControlsShown(shown)
        if osd.isActive { placeOSD() }
        guard animated else {
            topBar.alphaValue = shown ? 1 : 0
            bottomBar.alphaValue = shownAlpha
            compass.alphaValue = shown && !isPip ? 1 : 0
            return
        }
        let duration = shown ? Theme.fadeIn : Theme.fadeOut
        NSAnimationContext.runAnimationGroup { context in
            context.duration = duration
            context.timingFunction = Theme.easeOut
            context.allowsImplicitAnimation = true
            topBar.animator().alphaValue = shown ? 1 : 0
            bottomBar.animator().alphaValue = shownAlpha
            compass.animator().alphaValue = shown && !isPip ? 1 : 0
        }
        // t is the opacity, easing 0 to 1 (in) or 1 to 0 (out); the bar is `barSlide` lower while t is 0.
        let slide = Motion.curve("transform.translation.y", duration: duration, additive: true) { u in
            let eased = Motion.easeOutCubic(u)
            return Double(Theme.barSlide) * (1 - Motion.settle(shown ? eased : 1 - eased))
        }
        bottomBar.layer?.add(slide, forKey: "slide")
        // The compass slides the other way: it sits at the top, so it rises while it is out.
        let rise = Motion.curve("transform.translation.y", duration: duration, additive: true) { u in
            let eased = Motion.easeOutCubic(u)
            return -Double(Theme.barSlide) * (1 - Motion.settle(shown ? eased : 1 - eased))
        }
        compass.layer?.add(rise, forKey: "slide")
    }

    /// Where the seek tooltip anchors for a pointer at `fraction` of the seek bar: the x of that point
    /// and the top of the (shown) bar, in this view's coordinates.
    func seekAnchor(fraction: Double) -> (x: CGFloat, barTop: CGFloat) {
        let seek = bottomBar.seek
        let local = CGPoint(x: seek.frame.minX + Theme.knobR + CGFloat(min(max(fraction, 0), 1)) * (seek.frame.width - 2 * Theme.knobR), y: 0)
        let x = convert(local, from: bottomBar).x
        return (x, barFrame().minY)
    }

    // MARK: Hit testing

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard isShown else { return nil }
        let hit = super.hitTest(point)
        if isPip, let hit, hit.isDescendant(of: compass) { return nil }
        return hit === self ? nil : hit
    }
}
