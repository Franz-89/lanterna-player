import AppKit

/// A bar button showing one Material icon (`windows/src/controls/bottom_bar.rs`, `Kind::IconButton`).
final class IconButton: HoverControl {
    /// What `isActive` looks like.
    enum ActiveStyle {
        /// The icon turns amber (the cast button while casting).
        case tint
        /// A short amber bar sits under the icon (the subtitles button while subtitles are on).
        case underline
        /// The icon is turned by 30° (the settings button while its panel is open).
        case turned
        /// Amber icon with the short bar under it (the slideshow button while it runs).
        case tintAndUnderline
    }

    private let imageView = NSImageView()
    private let underline = CALayer()
    private(set) var icon: MaterialIcon
    private(set) var iconSize: CGFloat
    var activeStyle = ActiveStyle.tint
    var isActive = false { didSet { if oldValue != isActive { refresh() } } }

    init(icon: MaterialIcon, size: CGFloat, label: String) {
        self.icon = icon
        self.iconSize = size
        super.init()
        imageView.imageScaling = .scaleNone
        imageView.imageAlignment = .alignCenter
        underline.backgroundColor = Theme.warm.cgColor
        underline.isHidden = true
        layer?.addSublayer(underline)
        addSubview(imageView)
        setAccessibilityLabel(label)
        setAccessibilityRole(.button)
        refresh()
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func setIcon(_ new: MaterialIcon, size: CGFloat? = nil) {
        let newSize = size ?? iconSize
        guard new != icon || newSize != iconSize else { return }
        icon = new
        iconSize = newSize
        refresh()
        layoutContent()
    }

    override func needsContentUpdate() { refresh() }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        underline.contentsScale = window?.backingScaleFactor ?? 2
        layoutContent()
    }

    override func layoutContent() {
        imageView.frame = bounds
        withoutActions {
            underline.bounds = CGRect(x: 0, y: 0, width: Theme.ccUnderlineW, height: Theme.ccUnderlineH)
            underline.cornerRadius = Theme.ccUnderlineH / 2
            // This view is not flipped: its layer runs upward.
            underline.position = CGPoint(x: bounds.midX, y: bounds.midY - Theme.ccUnderlineOffset - Theme.ccUnderlineH / 2)
            underline.isHidden = !(isActive && isEnabled && (activeStyle == .underline || activeStyle == .tintAndUnderline))
        }
    }

    private func refresh() {
        let turned = isActive && activeStyle == .turned
        imageView.image = IconArt.image(icon, size: iconSize, rotation: turned ? .pi / 6 : 0)
        imageView.contentTintColor = !isEnabled ? Theme.iconDisabled : (isActive && (activeStyle == .tint || activeStyle == .tintAndUnderline)) ? Theme.warm : Theme.icon
        withoutActions { underline.isHidden = !(isActive && isEnabled && (activeStyle == .underline || activeStyle == .tintAndUnderline)) }
    }
}
