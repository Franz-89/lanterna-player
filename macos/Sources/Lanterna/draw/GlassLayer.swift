import AppKit

/// The thin bright edge of glass and of the play button's medallion: white at `Theme.glassRim` alphas
/// along the height, one hairline wide, kept inside the shape.
final class RimLayer: CAGradientLayer {
    private let edge = CAShapeLayer()

    override init() {
        super.init()
        colors = Theme.glassRim.map { NSColor.white.withAlphaComponent($0).cgColor }
        locations = Theme.glassStops
        edge.fillColor = nil
        edge.strokeColor = NSColor.white.cgColor
        mask = edge
    }

    override init(layer: Any) { super.init(layer: layer) }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Redraws the edge for the current bounds, a corner `radius` and a backing `scale`.
    func update(radius: CGFloat, scale: CGFloat) {
        let w = max(Theme.hairline(scale: scale), 0.75)
        edge.lineWidth = w
        edge.frame = bounds
        let inner = bounds.insetBy(dx: w / 2, dy: w / 2)
        let r = max(min(radius - w / 2, inner.width / 2, inner.height / 2), 0)
        edge.path = CGPath(roundedRect: inner, cornerWidth: r, cornerHeight: r, transform: nil)
        // Opaque at the top whichever way the host flips its layers.
        let top = contentsAreFlipped() ? 0.0 : 1.0
        startPoint = CGPoint(x: 0.5, y: top)
        endPoint = CGPoint(x: 0.5, y: 1 - top)
    }
}

/// The glass of every surface that floats over the video (bar, message, centre symbol, seek tooltip):
/// a smoke tint, a white wash from the top, a black inner line, the rim, and a soft shadow. The video is
/// not blurred (the tint alone keeps text readable). Everything is retained layers: it is painted once
/// per size change and costs nothing while playback runs.
///
/// Same recipe as `Canvas::glass` in `windows/kit/src/draw/gfx.rs`. The corner radius is half the height (a
/// capsule or a circle) unless `radius` is set.
final class GlassLayer: CALayer {
    private let wash = CAGradientLayer()
    private let inner = CAShapeLayer()
    private let rim = RimLayer()
    private var scale: CGFloat = 2
    /// The corner radius; `nil` for a capsule.
    var radius: CGFloat? { didSet { setNeedsLayout() } }

    init(tint: NSColor, radius: CGFloat? = nil) {
        self.radius = radius
        super.init()
        backgroundColor = tint.cgColor
        shadowColor = NSColor.black.cgColor
        shadowOpacity = 0.35
        shadowRadius = Theme.glassShadowReach / 2
        wash.colors = Theme.glassWash.map { NSColor.white.withAlphaComponent($0).cgColor }
        wash.locations = Theme.glassStops
        inner.fillColor = nil
        inner.strokeColor = Theme.glassInnerStroke.cgColor
        inner.lineWidth = 1
        for sub in [wash, inner, rim] as [CALayer] { addSublayer(sub) }
        needsDisplayOnBoundsChange = false
    }

    override init(layer: Any) { super.init(layer: layer) }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Sets the backing scale (call when the window's scale is known or changes).
    func setScale(_ newScale: CGFloat) {
        guard newScale != scale else { return }
        scale = newScale
        contentsScale = newScale
        for sub in [wash, rim] as [CALayer] { sub.contentsScale = newScale }
        setNeedsLayout()
    }

    override func layoutSublayers() {
        super.layoutSublayers()
        let b = bounds
        guard b.width > 0, b.height > 0 else { return }
        let r = min(radius ?? b.height / 2, b.width / 2, b.height / 2)
        withoutActions {
            cornerRadius = r
            shadowPath = CGPath(roundedRect: b, cornerWidth: r, cornerHeight: r, transform: nil)
            wash.frame = b
            wash.cornerRadius = r
            let flipped = contentsAreFlipped()
            // The shadow falls downward whichever way the host flips its layers.
            shadowOffset = CGSize(width: 0, height: flipped ? Theme.glassShadowDrop : -Theme.glassShadowDrop)
            let top = flipped ? 0.0 : 1.0
            wash.startPoint = CGPoint(x: 0.5, y: top)
            wash.endPoint = CGPoint(x: 0.5, y: 1 - top)
            let line = b.insetBy(dx: 1, dy: 1)
            let lr = max(r - 1, 0)
            inner.path = CGPath(roundedRect: line, cornerWidth: lr, cornerHeight: lr, transform: nil)
            rim.frame = b
            rim.update(radius: r, scale: scale)
        }
    }
}
