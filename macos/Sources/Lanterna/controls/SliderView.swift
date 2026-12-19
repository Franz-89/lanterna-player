import AppKit

/// Draws a slider: the track (rest, buffered, played; split at chapter ticks), and the knob.
/// `grow` (0...1) is the hover/press growth and is animated by Core Animation, so the track is only
/// redrawn while it moves. Same drawing as `draw_slider` in `windows/src/controls/bottom_bar.rs`.
final class SliderLayer: CALayer {
    @NSManaged var grow: CGFloat
    var value: Double = 0
    var buffered: Double = 0
    var ticks: [Double] = []
    /// The A marker and the B end of the A-B repeat, as fractions of the track (seek bar only).
    var loopPoints: (a: Double, b: Double?)?
    var isEnabled = true
    var trackHeight: CGFloat = Theme.seekTrackH
    var trackHoverHeight: CGFloat = Theme.seekTrackHoverH

    override init() { super.init() }

    /// Core Animation draws a copy (the presentation layer) while an animation runs: carry everything over.
    override init(layer: Any) {
        super.init(layer: layer)
        guard let other = layer as? SliderLayer else { return }
        value = other.value
        buffered = other.buffered
        ticks = other.ticks
        loopPoints = other.loopPoints
        isEnabled = other.isEnabled
        trackHeight = other.trackHeight
        trackHoverHeight = other.trackHoverHeight
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override class func needsDisplay(forKey key: String) -> Bool {
        key == "grow" || super.needsDisplay(forKey: key)
    }

    override func draw(in ctx: CGContext) {
        let h = trackHeight + (trackHoverHeight - trackHeight) * grow
        let cy = bounds.midY
        let track = CGRect(x: Theme.knobR, y: cy - h / 2, width: bounds.width - 2 * Theme.knobR, height: h)
        let dim: CGFloat = isEnabled ? 1 : 0.5
        let playedX = track.minX + track.width * CGFloat(value)
        let bufferedX = track.minX + track.width * CGFloat(buffered)

        func fill(_ rect: CGRect, _ color: NSColor) {
            ctx.setFillColor(color.faded(dim).cgColor)
            let r = min(h / 2, rect.width / 2)
            ctx.addPath(CGPath(roundedRect: rect, cornerWidth: r, cornerHeight: r, transform: nil))
            ctx.fillPath()
        }
        for span in SliderMath.segmentSpans(ticks: ticks, width: track.width) {
            let x0 = track.minX + span.x0, x1 = track.minX + span.x1
            ctx.saveGState()
            ctx.clip(to: CGRect(x: x0, y: track.minY, width: x1 - x0, height: h))
            fill(track, Theme.sliderRest)
            if bufferedX > x0 { fill(CGRect(x: track.minX, y: track.minY, width: bufferedX - track.minX, height: h), Theme.sliderBuffered) }
            if playedX > x0 { fill(CGRect(x: track.minX, y: track.minY, width: playedX - track.minX, height: h), Theme.sliderPlayed) }
            ctx.restoreGState()
        }
        if isEnabled, let loop = loopPoints {
            // The A-B stretch in the accent colour; before B is set, a tick marks A.
            let ax = track.minX + track.width * CGFloat(loop.a)
            if let b = loop.b {
                let width = track.width * CGFloat(b - loop.a)
                fill(CGRect(x: ax, y: track.minY, width: max(width, 1), height: h), Theme.warm)
            } else {
                fill(CGRect(x: ax - 1, y: track.minY - 4, width: 2, height: h + 8), Theme.warm)
            }
        }
        if isEnabled {
            // The knob is always there: small at rest, full size on hover; a soft shadow sits under it.
            let knob = Theme.knobRestR + (Theme.knobR - Theme.knobRestR) * grow
            ctx.setFillColor(Theme.knobShadow.cgColor)
            let sy = cy + Theme.knobShadowDrop * (contentsAreFlipped() ? 1 : -1)
            ctx.fillEllipse(in: CGRect(x: playedX - knob - 1, y: sy - knob - 1, width: 2 * knob + 2, height: 2 * knob + 2))
            ctx.setFillColor(Theme.sliderPlayed.cgColor)
            ctx.fillEllipse(in: CGRect(x: playedX - knob, y: cy - knob, width: 2 * knob, height: 2 * knob))
        }
    }
}

/// A horizontal slider over `SliderLayer`. Its frame is the hit area (`BarLayout.sliderHitFrame`); the
/// track sits inside it with `Theme.knobR` of room on each side for the knob.
final class SliderView: NSView {
    /// A press or a drag: the position under the pointer as a fraction of the track (0...1).
    var onBegin: ((Double) -> Void)?
    var onChange: ((Double) -> Void)?
    var onEnd: ((Double) -> Void)?
    /// The pointer moves over the slider without a button down (fraction), or leaves it (`nil`). The seek
    /// tooltip and the thumbnails hang on this.
    var onHover: ((Double?) -> Void)?

    /// Assistive technology moves the slider one step up (+1) or down (-1), or sets it to a fraction (0...1).
    var onAccessibilityStep: ((Int) -> Void)?
    var onAccessibilitySet: ((Double) -> Void)?
    /// Called when assistive technology puts its focus here, so the owner can show the controls.
    var onAccessibilityFocus: (() -> Void)?
    /// What the full track stands for in the value assistive technology sees: seconds for the seek bar,
    /// a percentage for the volume. The slider itself works in fractions.
    var accessibilityMaximum: Double = 1
    /// Spoken form of the value ("1:23 di 4:56"); the number is used when `nil`.
    var accessibilityValueText: String?

    private let sliderLayer = SliderLayer()
    private(set) var isDragging = false
    private var hovered = false

    var isEnabled: Bool {
        get { sliderLayer.isEnabled }
        set {
            guard newValue != sliderLayer.isEnabled else { return }
            sliderLayer.isEnabled = newValue
            if !newValue { hovered = false; animateGrow(to: 0) }
            sliderLayer.setNeedsDisplay()
        }
    }

    var value: Double { get { sliderLayer.value } set { update(\.value, newValue) } }
    var buffered: Double { get { sliderLayer.buffered } set { update(\.buffered, newValue) } }
    var ticks: [Double] { get { sliderLayer.ticks } set { update(\.ticks, newValue) } }
    var loopPoints: (a: Double, b: Double?)? {
        get { sliderLayer.loopPoints }
        set {
            guard newValue?.a != sliderLayer.loopPoints?.a || newValue?.b != sliderLayer.loopPoints?.b else { return }
            sliderLayer.loopPoints = newValue
            sliderLayer.setNeedsDisplay()
        }
    }

    init(trackHeight: CGFloat, trackHoverHeight: CGFloat, label: String) {
        super.init(frame: .zero)
        wantsLayer = true
        sliderLayer.trackHeight = trackHeight
        sliderLayer.trackHoverHeight = trackHoverHeight
        sliderLayer.needsDisplayOnBoundsChange = true
        sliderLayer.drawsAsynchronously = false
        layer?.addSublayer(sliderLayer)
        setAccessibilityLabel(label)
        setAccessibilityRole(.slider)
    }

    // MARK: Accessibility

    override func isAccessibilityElement() -> Bool { true }
    override func isAccessibilityEnabled() -> Bool { isEnabled }
    override func accessibilityValue() -> Any? { NSNumber(value: value * accessibilityMaximum) }
    override func accessibilityMinValue() -> Any? { NSNumber(value: 0) }
    override func accessibilityMaxValue() -> Any? { NSNumber(value: accessibilityMaximum) }
    override func accessibilityValueDescription() -> String? { accessibilityValueText }

    override func setAccessibilityValue(_ accessibilityValue: Any?) {
        guard isEnabled, accessibilityMaximum > 0, let number = (accessibilityValue as? NSNumber)?.doubleValue else { return }
        onAccessibilitySet?(min(max(number / accessibilityMaximum, 0), 1))
    }

    override func accessibilityPerformIncrement() -> Bool { accessibilityStep(1) }
    override func accessibilityPerformDecrement() -> Bool { accessibilityStep(-1) }

    private func accessibilityStep(_ direction: Int) -> Bool {
        guard isEnabled, let onAccessibilityStep else { return false }
        onAccessibilityStep(direction)
        return true
    }

    override func setAccessibilityFocused(_ focused: Bool) {
        super.setAccessibilityFocused(focused)
        if focused { onAccessibilityFocus?() }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    private func update<T: Equatable>(_ key: ReferenceWritableKeyPath<SliderLayer, T>, _ new: T) {
        guard sliderLayer[keyPath: key] != new else { return }
        sliderLayer[keyPath: key] = new
        sliderLayer.setNeedsDisplay()
    }

    override var acceptsFirstResponder: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        withoutActions { sliderLayer.frame = bounds }
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        sliderLayer.contentsScale = window?.backingScaleFactor ?? 2
        sliderLayer.setNeedsDisplay()
    }

    // MARK: Pointer

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeAlways, .inVisibleRect], owner: self))
    }

    private func fraction(_ event: NSEvent) -> Double {
        let x = convert(event.locationInWindow, from: nil).x
        return SliderMath.fraction(x: x, trackX: Theme.knobR, trackWidth: bounds.width - 2 * Theme.knobR)
    }

    override func mouseEntered(with event: NSEvent) {
        guard isEnabled else { return }
        hovered = true
        if !isDragging { animateGrow(to: 1) }
    }

    override func mouseMoved(with event: NSEvent) {
        guard isEnabled, !isDragging else { return }
        onHover?(fraction(event))
    }

    override func mouseExited(with event: NSEvent) {
        hovered = false
        if !isDragging {
            animateGrow(to: 0)
            onHover?(nil)
        }
    }

    override func mouseDown(with event: NSEvent) {
        guard isEnabled else { return }
        begin(at: fraction(event))
    }

    override func mouseDragged(with event: NSEvent) {
        guard isDragging else { return }
        move(to: fraction(event))
    }

    override func mouseUp(with event: NSEvent) {
        guard isDragging else { return }
        hovered = bounds.contains(convert(event.locationInWindow, from: nil))
        end(at: fraction(event))
    }

    // MARK: Interaction steps (the mouse handlers call these; tests call them directly)

    /// A press: the slider follows the pointer by itself. While it is dragged the owner does not push
    /// the player's value back (that would make the knob lag behind), so the drawn value has to come
    /// from here; it is also what stays drawn once the drag ends.
    func begin(at fraction: Double) {
        guard isEnabled else { return }
        isDragging = true
        animateGrow(to: 1)
        value = fraction
        onBegin?(fraction)
    }

    func move(to fraction: Double) {
        guard isDragging else { return }
        value = fraction
        onChange?(fraction)
    }

    func end(at fraction: Double) {
        guard isDragging else { return }
        isDragging = false
        if !hovered { animateGrow(to: 0) }
        value = fraction
        onEnd?(fraction)
        // The scrub is over: the tooltip stays only while the pointer is still on the slider.
        if !hovered { onHover?(nil) }
    }

    /// Eases the hover growth of the track and the knob over `Theme.hoverAnim`.
    private func animateGrow(to target: CGFloat) {
        let current = sliderLayer.presentation()?.grow ?? sliderLayer.grow
        guard current != target || sliderLayer.animation(forKey: "grow") != nil else { return }
        let animation = CABasicAnimation(keyPath: "grow")
        animation.fromValue = current
        animation.toValue = target
        animation.duration = Theme.hoverAnim
        animation.timingFunction = Theme.easeOut
        withoutActions { sliderLayer.grow = target }
        sliderLayer.add(animation, forKey: "grow")
    }
}
