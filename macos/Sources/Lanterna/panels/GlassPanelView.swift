import AppKit

/// The container of a side panel: the glass layer (shared recipe, painted once per size) with the painted content
/// view on top and a group accessibility element named after the panel. The subclasses add the typed model, outcome
/// and key forwarding of their panel.
class GlassPanelView: NSView {
    private let glass: GlassLayer
    private let hostedContent: NSView

    override var isFlipped: Bool { true }

    init(content: NSView, accessibilityLabel: String, radius: CGFloat = Theme.settingsRadius) {
        glass = GlassLayer(tint: Theme.settingsBg, radius: radius)
        hostedContent = content
        super.init(frame: .zero)
        wantsLayer = true
        layer?.addSublayer(glass)
        addSubview(content)
        content.autoresizingMask = [.width, .height]
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(accessibilityLabel)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        glass.setScale(window?.backingScaleFactor ?? 2)
    }

    override func layout() {
        super.layout()
        withoutActions { glass.frame = bounds }
        hostedContent.frame = bounds
    }
}
