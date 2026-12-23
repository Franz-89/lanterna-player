import AppKit
import LanternaCore

/// Draws a slider: the track (rest, buffered, played; split at chapter ticks), and the knob.
/// `grow` (0...1) is the hover/press growth and is animated by Core Animation, so the track is only
/// redrawn while it moves. Same drawing as `draw_slider` in `windows/src/controls/bottom_bar.rs`.
final class SliderLayer: CALayer {
    @NSManaged var grow: CGFloat
    var value: Double = 0
    var buffered: Double = 0
    /// The pieces of the track between the chapters.
    var segments = [TrackSegment(start: 0, end: 1)]
    /// The A marker and the B end of the A-B repeat, as fractions of the track (seek bar only).
    var loopPoints: (a: Double, b: Double?)?
    var isEnabled = true
    var trackHeight: CGFloat = Theme.seekTrackH
    var trackHoverHeight: CGFloat = Theme.seekTrackHoverH
    /// The knob grows from `knobRestRadius` to `knobHoverRadius` on hover; the seek bar's knob is amber.
    var knobRestRadius = Theme.barKnobRestR
    var knobHoverRadius = Theme.barKnobRestR
    var knobColor = Theme.sliderPlayed
    /// The local volume slider: 0...130 % in two segments with a gap at 100 % and amber above it. `value` is
    /// then the fraction of the whole 130 % range.
    var marks: VolumeMarks?

    override init() { super.init() }

    /// Core Animation draws a copy (the presentation layer) while an animation runs: carry everything over.
    override init(layer: Any) {
        super.init(layer: layer)
        guard let other = layer as? SliderLayer else { return }
        value = other.value
        buffered = other.buffered
        segments = other.segments
        loopPoints = other.loopPoints
        isEnabled = other.isEnabled
        trackHeight = other.trackHeight
        trackHoverHeight = other.trackHoverHeight
        knobRestRadius = other.knobRestRadius
        knobHoverRadius = other.knobHoverRadius
        knobColor = other.knobColor
        marks = other.marks
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override class func needsDisplay(forKey key: String) -> Bool {
        key == "grow" || super.needsDisplay(forKey: key)
    }

    override func draw(in ctx: CGContext) {
        let h = trackHeight + (trackHoverHeight - trackHeight) * grow
        let cy = bounds.midY
        let edge = SliderGeometry.edge
        let track = CGRect(x: edge, y: cy - h / 2, width: bounds.width - 2 * edge, height: h)
        let dim: CGFloat = isEnabled ? 1 : 0.5
        let playedX = track.minX + track.width * CGFloat(marks?.knob ?? value)
        let bufferedX = track.minX + track.width * CGFloat(buffered)

        func fill(_ rect: CGRect, _ color: NSColor) {
            ctx.setFillColor(color.faded(dim).cgColor)
            let r = min(h / 2, rect.width / 2)
            ctx.addPath(CGPath(roundedRect: rect, cornerWidth: r, cornerHeight: r, transform: nil))
            ctx.fillPath()
        }
        var spans = SliderGeometry.spans(segments, width: track.width)
        if let marks {
            spans = [(0, track.width * CGFloat(marks.normalEnd)), (track.width * CGFloat(marks.boostStart), track.width)]
        }
        for (index, span) in spans.enumerated() {
            let x0 = track.minX + span.x0, x1 = track.minX + span.x1
            let playedColor = marks != nil && index > 0 ? Theme.warm : Theme.sliderPlayed
            ctx.saveGState()
            ctx.clip(to: CGRect(x: x0, y: track.minY, width: x1 - x0, height: h))
            fill(track, Theme.sliderRest)
            if bufferedX > x0 { fill(CGRect(x: track.minX, y: track.minY, width: bufferedX - track.minX, height: h), Theme.sliderBuffered) }
            if playedX > x0 { fill(CGRect(x: track.minX, y: track.minY, width: playedX - track.minX, height: h), playedColor) }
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
            let knob = knobRestRadius + (knobHoverRadius - knobRestRadius) * grow
            ctx.setFillColor(Theme.knobShadow.cgColor)
            let sy = cy + Theme.knobShadowDrop * (contentsAreFlipped() ? 1 : -1)
            ctx.fillEllipse(in: CGRect(x: playedX - knob - 1, y: sy - knob - 1, width: 2 * knob + 2, height: 2 * knob + 2))
            ctx.setFillColor(knobColor.cgColor)
            ctx.fillEllipse(in: CGRect(x: playedX - knob, y: cy - knob, width: 2 * knob, height: 2 * knob))
            if let marks, marks.notch {
                let from = track.minX + track.width * CGFloat(marks.normalEnd), to = track.minX + track.width * CGFloat(marks.boostStart)
                let notch = CGRect(x: from, y: cy - knob, width: to - from, height: knob * 2)
                // Keeps the 100 % boundary visible while the knob sits over it.
                ctx.setFillColor(Theme.glass.cgColor)
                ctx.addPath(CGPath(roundedRect: notch, cornerWidth: 0.5, cornerHeight: 0.5, transform: nil))
                ctx.fillPath()
            }
        }
    }
}

/// A horizontal slider over `SliderLayer`. Its frame is the hit area (`SliderGeometry.frame`); the
/// track sits inside it with `SliderGeometry.edge` of room on each side for the knob.
final class SliderView: NSView {
    /// A press or a drag: the position under the pointer as a fraction of the track (0...1).
    var onBegin: ((Double) -> Void)?
    var onChange: ((Double) -> Void)?
    var onEnd: ((Double) -> Void)?
    /// The pointer moves over the slider without a button down (fraction), or leaves it (`nil`). The seek
    /// tooltip and the thumbnails hang on this.
    var onHover: ((Double?) -> Void)?

    /// Turns a pointer position on the track (0...1) into the slider's value; the volume slider uses it for its
    /// boost segment and the snap at 100 %. `dragging` is false for the press itself. The value, not the pointer
    /// position, goes to `onBegin`/`onChange`/`onEnd`.
    var pointerMapping: ((Double, _ dragging: Bool) -> Double)?
    /// The drag started or ended (the volume slider stays open while it is dragged).
    var onDraggingChanged: ((Bool) -> Void)?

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

    /// Width of the track inside the hit frame.
    var trackWidth: CGFloat { max(bounds.width - 2 * SliderGeometry.edge, 0) }

    /// Seek bar: amber knob growing on hover. Volume: `boost` adds the 100 %-130 % segment.
    func configureKnob(rest: CGFloat, hover: CGFloat, color: NSColor, boost: Bool = false) {
        sliderLayer.knobRestRadius = rest
        sliderLayer.knobHoverRadius = hover
        sliderLayer.knobColor = color
        hasBoost = boost
        refreshMarks()
        sliderLayer.setNeedsDisplay()
    }

    /// Whether this is the volume slider with the boost segment.
    private(set) var hasBoost = false

    /// Where the knob and the gap at 100 % are: they follow the volume and the width of the track.
    private func refreshMarks() {
        let marks = hasBoost
            ? volumeMarks(width: trackWidth, volume: value * volumeLimit(casting: false), radius: sliderLayer.knobRestRadius) : nil
        update(\.marks, marks)
    }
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

    var value: Double {
        get { sliderLayer.value }
        set {
            guard newValue != sliderLayer.value else { return }
            update(\.value, newValue)
            if hasBoost { refreshMarks() }
        }
    }
    var buffered: Double { get { sliderLayer.buffered } set { update(\.buffered, newValue) } }
    /// Chapter boundaries as fractions of the track.
    var ticks: [Double] = [] {
        didSet { if oldValue != ticks { update(\.segments, trackSegments(ticks: ticks)) } }
    }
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
    /// The slider works for the pointer but not for a screen reader (the volume while a receiver has it).
    var accessibilityUnavailable = false
    override func isAccessibilityEnabled() -> Bool { isEnabled && !accessibilityUnavailable }
    override func accessibilityValue() -> Any? { NSNumber(value: value * accessibilityMaximum) }
    override func accessibilityMinValue() -> Any? { NSNumber(value: 0) }
    override func accessibilityMaxValue() -> Any? { NSNumber(value: accessibilityMaximum) }
    override func accessibilityValueDescription() -> String? { accessibilityValueText }

    override func setAccessibilityValue(_ accessibilityValue: Any?) {
        guard isEnabled, !accessibilityUnavailable, accessibilityMaximum > 0, let number = (accessibilityValue as? NSNumber)?.doubleValue else { return }
        onAccessibilitySet?(min(max(number / accessibilityMaximum, 0), 1))
    }

    override func accessibilityPerformIncrement() -> Bool { accessibilityStep(1) }
    override func accessibilityPerformDecrement() -> Bool { accessibilityStep(-1) }

    private func accessibilityStep(_ direction: Int) -> Bool {
        guard isEnabled, !accessibilityUnavailable, let onAccessibilityStep else { return false }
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
        if hasBoost { refreshMarks() }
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
        return SliderGeometry.fraction(x: x, trackX: SliderGeometry.edge, trackWidth: trackWidth)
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
    func begin(at pointer: Double) {
        guard isEnabled else { return }
        let fraction = pointerMapping?(pointer, false) ?? pointer
        isDragging = true
        onDraggingChanged?(true)
        animateGrow(to: 1)
        value = fraction
        onBegin?(fraction)
    }

    func move(to pointer: Double) {
        guard isDragging else { return }
        let fraction = pointerMapping?(pointer, true) ?? pointer
        value = fraction
        onChange?(fraction)
    }

    func end(at pointer: Double) {
        guard isDragging else { return }
        let fraction = pointerMapping?(pointer, true) ?? pointer
        isDragging = false
        onDraggingChanged?(false)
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
