import AppKit

/// A bar button showing one SF Symbol.
final class IconButton: HoverControl {
    private let imageView = NSImageView()
    private(set) var symbol: String
    private let pointSize: CGFloat
    /// Dimmed to `Theme.subtitlesOffAlpha`: the subtitles button while subtitles are off.
    var isDimmed = false { didSet { if oldValue != isDimmed { refresh() } } }

    init(symbol: String, pointSize: CGFloat, label: String) {
        self.symbol = symbol
        self.pointSize = pointSize
        super.init(cornerRadius: Theme.buttonRadius)
        imageView.imageScaling = .scaleNone
        imageView.imageAlignment = .alignCenter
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
    }

    override func needsContentUpdate() { refresh() }

    override func layoutContent() {
        imageView.frame = bounds
    }

    private func refresh() {
        imageView.image = SymbolCache.image(symbol, pointSize: pointSize)
        imageView.contentTintColor = !isEnabled ? Theme.iconDisabled : isDimmed ? Theme.icon.faded(Theme.subtitlesOffAlpha) : Theme.icon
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
