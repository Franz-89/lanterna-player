import AppKit

/// Where the "Translating subtitles…" indicator goes and how wide it is. Same numbers as `Ui::working_area`
/// in `windows/src/draw.rs`.
enum WorkingGeometry {
    /// The strip the capsule is centred in: just above the subtitles (and above the bar while it is shown),
    /// clear of the message line and the title. `nil` where the indicator does not show: no media, the
    /// Picture-in-Picture window, the compact layout, or a window too small for the strip.
    static func area(contentWidth: CGFloat, height: CGFloat, controlsShown: Bool, pip: Bool, compact: Bool, hasMedia: Bool) -> CGRect? {
        guard hasMedia, !pip, !compact else { return nil }
        let gap = SubtitleLift.gap
        let width = contentWidth - 2 * gap
        let inset = controlsShown ? SubtitleLift.fullInset(pip: false) : gap
        let y = height - inset - Theme.workingSubtitleClearance - Theme.workingH
        // Even with a lowered message over a long title, this strip stays below the message line.
        let top = Theme.osdTopBelowTitle + Theme.osdPillH + gap
        guard width >= Theme.workingMinW, y >= top else { return nil }
        return CGRect(x: gap, y: y, width: width, height: Theme.workingH)
    }

    /// The capsule's width for a text `textWidth` wide in a strip `areaWidth` wide.
    static func pillWidth(textWidth: CGFloat, areaWidth: CGFloat) -> CGFloat {
        let textX = Theme.workingPadX + Theme.workingSpinner + Theme.workingSpinnerGap
        return min(textX + ceil(textWidth) + Theme.workingPadX + 4, areaWidth)
    }

    /// How long the capsule still stays after it was asked to go, so that it never flickers.
    static func hideDelay(shownFor: TimeInterval) -> TimeInterval {
        max(Theme.workingMinShow - shownFor, 0)
    }
}

/// The spinner: an arc of 4.4 radians on a circle, going round once a second.
private final class SpinnerView: NSView {
    private let arc = CAShapeLayer()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        arc.fillColor = nil
        arc.strokeColor = Theme.text.cgColor
        arc.lineWidth = Theme.workingArcWidth
        arc.lineCap = .butt
        layer?.addSublayer(arc)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func layout() {
        super.layout()
        let d = Theme.workingSpinner
        arc.frame = bounds
        // From the top, clockwise (this view is not flipped: the angles are the usual ones).
        let path = CGMutablePath()
        path.addArc(
            center: CGPoint(x: d / 2, y: d / 2), radius: d / 2 - 2, startAngle: .pi / 2,
            endAngle: .pi / 2 - Theme.workingArcSweep, clockwise: true)
        arc.path = path
    }

    func setSpinning(_ on: Bool) {
        let key = "spin"
        guard on else { arc.removeAnimation(forKey: key); return }
        guard arc.animation(forKey: key) == nil else { return }
        // The layer's angles run the other way round: a negative turn is a clockwise one.
        let spin = CABasicAnimation(keyPath: "transform.rotation.z")
        spin.fromValue = 0
        spin.toValue = -2 * Double.pi
        spin.duration = Theme.workingTurn
        spin.repeatCount = .infinity
        arc.add(spin, forKey: key)
    }
}

/// "Translating subtitles…" over the subtitle area: a glass capsule with a spinner, shown while an automatic
/// translation has not reached the position being watched (right after the start, and after a jump forward).
/// Port of the `WorkingLayer` of `windows/src/draw/scene.rs`. It fades in and out (`Theme.workingFade`) and stays
/// at least `Theme.workingMinShow` once shown. It takes no clicks.
final class WorkingView: NSView {
    private let glass = GlassLayer(tint: Theme.floatingGlass)
    private let spinner = SpinnerView(frame: CGRect(x: 0, y: 0, width: Theme.workingSpinner, height: Theme.workingSpinner))
    private let field = NSTextField(labelWithString: "")
    /// What the core asked for last (before the minimum time and the room of the window are taken into account).
    private(set) var wanted = false
    private var shownAt = Date.distantPast
    private var hiding: DispatchWorkItem?
    /// The strip the capsule goes in; `nil` where it does not show.
    private var area: CGRect?
    /// The indicator has room in the window now (it can show).
    var hasRoom: Bool { area != nil }

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        alphaValue = 0
        isHidden = true
        layer?.addSublayer(glass)
        addSubview(spinner)
        field.font = Theme.osdFont
        field.textColor = Theme.text
        field.lineBreakMode = .byTruncatingTail
        addSubview(field)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        glass.setScale(window?.backingScaleFactor ?? 2)
    }

    /// Whether the capsule is on screen (or on its way in).
    var isShowing: Bool { wanted && area != nil }

    /// The core says the indicator is needed or not.
    func setWanted(_ on: Bool) {
        if on {
            hiding?.cancel()
            hiding = nil
            guard !wanted else { return }
            wanted = true
            shownAt = Date()
            refresh()
        } else {
            guard wanted else { return }
            wanted = false
            let delay = WorkingGeometry.hideDelay(shownFor: Date().timeIntervalSince(shownAt))
            let item = DispatchWorkItem { [weak self] in self?.refresh() }
            hiding = item
            if delay > 0 { DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: item) } else { item.perform() }
        }
    }

    /// The strip the capsule goes in now (see `WorkingGeometry.area`); `nil` hides it at once.
    func place(area new: CGRect?) {
        area = new
        if let new {
            frame = new
            layoutBody(in: new)
        }
        refresh()
    }

    func setText(_ text: String) {
        guard field.stringValue != text else { return }
        field.stringValue = text
        if let area { layoutBody(in: area) }
    }

    /// The capsule, centred in its strip.
    private func layoutBody(in area: CGRect) {
        let textWidth = ceil(field.attributedStringValue.size().width)
        let width = WorkingGeometry.pillWidth(textWidth: textWidth, areaWidth: area.width)
        let h = Theme.workingH
        let left = (area.width - width) / 2
        let textX = left + Theme.workingPadX + Theme.workingSpinner + Theme.workingSpinnerGap
        let textH = ceil(field.intrinsicContentSize.height)
        withoutActions {
            glass.frame = CGRect(x: left, y: 0, width: width, height: h)
            spinner.frame = CGRect(
                x: left + Theme.workingPadX, y: (h - Theme.workingSpinner) / 2, width: Theme.workingSpinner, height: Theme.workingSpinner)
            field.frame = CGRect(x: textX, y: (h - textH) / 2, width: max(left + width - Theme.workingPadX - textX, 0), height: textH)
        }
    }

    /// Shows or hides the capsule for what is wanted and where it fits.
    private func refresh() {
        let visible = wanted && area != nil
        if visible {
            isHidden = false
            spinner.setSpinning(true)
            NSAnimationContext.runAnimationGroup { context in
                context.duration = Theme.workingFade
                animator().alphaValue = 1
            }
        } else if area == nil {
            // No room: gone at once.
            alphaValue = 0
            isHidden = true
            spinner.setSpinning(false)
        } else {
            NSAnimationContext.runAnimationGroup({ context in
                context.duration = Theme.workingFade
                animator().alphaValue = 0
            }, completionHandler: { [weak self] in
                guard let self, !self.wanted else { return }
                self.isHidden = true
                self.spinner.setSpinning(false)
            })
        }
    }
}
