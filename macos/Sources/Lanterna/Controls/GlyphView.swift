import AppKit

/// The big play/pause symbol that pops in the middle of the video when playback toggles: a circle of
/// 72 with a 30 pt symbol, scaling from 0.8 to 1.3 while it fades out over 200 ms.
final class GlyphView: NSView {
    private let pop = CALayer()
    private let circle = CALayer()
    private let symbolLayer = CALayer()

    init() {
        super.init(frame: CGRect(x: 0, y: 0, width: Theme.glyphSurface, height: Theme.glyphSurface))
        wantsLayer = true
        pop.opacity = 0
        circle.backgroundColor = Theme.glyphBg.cgColor
        circle.cornerRadius = Theme.glyphDiameter / 2
        pop.addSublayer(circle)
        pop.addSublayer(symbolLayer)
        layer?.addSublayer(pop)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        withoutActions {
            pop.frame = bounds
            let d = Theme.glyphDiameter
            circle.frame = CGRect(x: (bounds.width - d) / 2, y: (bounds.height - d) / 2, width: d, height: d)
            centreSymbol()
        }
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let scale = window?.backingScaleFactor ?? 2
        circle.contentsScale = scale
        symbolLayer.contentsScale = scale
    }

    /// Pops the symbol of the new state: the pause symbol while playing, the play symbol while paused.
    func pop(playing: Bool) {
        let name = playing ? Theme.symbolPause : Theme.symbolPlay
        let config = NSImage.SymbolConfiguration(pointSize: Theme.glyphIconSize, weight: .medium)
            .applying(.init(paletteColors: [Theme.text]))
        if let image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(config) {
            var rect = CGRect(origin: .zero, size: image.size)
            withoutActions {
                symbolLayer.contents = image.cgImage(forProposedRect: &rect, context: nil, hints: nil)
                symbolLayer.bounds = CGRect(origin: .zero, size: image.size)
                centreSymbol()
            }
        }
        let scale = CABasicAnimation(keyPath: "transform.scale")
        scale.fromValue = 0.8
        scale.toValue = 1.3
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 1
        fade.toValue = 0
        for animation in [scale, fade] { animation.timingFunction = Theme.easeOut }
        let group = CAAnimationGroup()
        group.animations = [scale, fade]
        group.duration = Theme.glyphAnim
        pop.add(group, forKey: "pop")
    }

    private func centreSymbol() {
        symbolLayer.position = CGPoint(x: bounds.midX, y: bounds.midY)
    }
}
