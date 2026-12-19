import AppKit

/// A bar button showing one SF Symbol. The play button also carries a medallion: a lit disc with a rim.
final class IconButton: HoverControl {
    private let imageView = NSImageView()
    private let medallion = CALayer()
    private let medallionRim = RimLayer()
    private let dot = CALayer()  // this view is not flipped: its layer runs upward
    private(set) var symbol: String
    private let pointSize: CGFloat
    /// The subtitles button while subtitles are on: amber icon and a dot under it.
    var isActive = false { didSet { if oldValue != isActive { refresh() } } }

    /// - Parameter hasMedallion: draws the lit disc behind the icon (the play button).
    init(symbol: String, pointSize: CGFloat, label: String, hasMedallion: Bool = false) {
        self.symbol = symbol
        self.pointSize = pointSize
        super.init()
        imageView.imageScaling = .scaleNone
        imageView.imageAlignment = .alignCenter
        if hasMedallion {
            medallion.backgroundColor = Theme.medallion.cgColor
            layer?.insertSublayer(medallion, at: 0)
            layer?.insertSublayer(medallionRim, above: medallion)
        }
        dot.backgroundColor = Theme.warm.cgColor
        dot.isHidden = true
        layer?.addSublayer(dot)
        addSubview(imageView)
        setAccessibilityLabel(label)
        setAccessibilityRole(.button)
        refresh()
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func setSymbol(_ name: String) {
        guard name != symbol else { return }
        symbol = name
        refresh()
        layoutContent()
    }

    override func needsContentUpdate() { refresh() }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let scale = window?.backingScaleFactor ?? 2
        medallion.contentsScale = scale
        medallionRim.contentsScale = scale
        dot.contentsScale = scale
        layoutContent()
    }

    override func layoutContent() {
        // The visual centre of the triangular play symbol sits left of its box centre.
        let shift: CGFloat = symbol == Theme.symbolPlay ? 1 : 0
        imageView.frame = bounds.offsetBy(dx: shift, dy: 0)
        withoutActions {
            medallion.frame = bounds
            medallion.cornerRadius = bounds.height / 2
            medallionRim.frame = bounds
            medallionRim.update(radius: bounds.height / 2, scale: window?.backingScaleFactor ?? 2)
            let r = Theme.activeDotRadius
            dot.bounds = CGRect(x: 0, y: 0, width: 2 * r, height: 2 * r)
            dot.cornerRadius = r
            dot.position = CGPoint(x: bounds.midX, y: bounds.midY - Theme.activeDotDrop)
            dot.isHidden = !(isActive && isEnabled)
        }
    }

    private func refresh() {
        imageView.image = SymbolCache.image(symbol, pointSize: pointSize)
        imageView.contentTintColor = !isEnabled ? Theme.iconDisabled : isActive ? Theme.warm : Theme.icon
        withoutActions { dot.isHidden = !(isActive && isEnabled) }
    }
}

/// SF Symbols in the sizes of the bar, medium weight so their stroke matches Segoe Fluent.
enum SymbolCache {
    nonisolated(unsafe) private static var images: [String: NSImage] = [:]

    static func image(_ name: String, pointSize: CGFloat) -> NSImage? {
        let key = "\(name)@\(pointSize)"
        if let cached = images[key] { return cached }
        let config = NSImage.SymbolConfiguration(pointSize: pointSize, weight: .medium)
        guard let image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(config) else {
            return nil
        }
        images[key] = image
        return image
    }
}
