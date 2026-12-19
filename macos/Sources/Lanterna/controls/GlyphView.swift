import AppKit

/// The big play/pause symbol that pops in the middle of the video when playback toggles: a glass circle of
/// 80 in a 128 area with a 30 pt symbol. Over 260 ms it grows from 0.78 to 1.10 times (with a small
/// overshoot) while it fades out.
final class GlyphView: NSView {
    private let pop = CALayer()
    private let circle = GlassLayer(tint: Theme.glass)
    private let symbolLayer = CALayer()

    init() {
        super.init(frame: CGRect(x: 0, y: 0, width: Theme.glyphSurface, height: Theme.glyphSurface))
        wantsLayer = true
        pop.opacity = 0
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
        circle.setScale(scale)
        symbolLayer.contentsScale = scale
    }

    private var playing = false

    /// Pops the symbol of the new state: the pause symbol while playing, the play symbol while paused.
    func pop(playing: Bool) {
        self.playing = playing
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
        // p is the eased progress: scale settles (spatial), opacity is 1 - p^2 (monotonic).
        let scale = Motion.curve("transform.scale", duration: Theme.glyphAnim) { u in
            0.78 + 0.32 * Motion.settle(Motion.easeOutCubic(u))
        }
        let fade = Motion.curve("opacity", duration: Theme.glyphAnim) { u in
            let p = Motion.easeOutCubic(u)
            return 1 - p * p
        }
        let group = CAAnimationGroup()
        group.animations = [scale, fade]
        group.duration = Theme.glyphAnim
        pop.add(group, forKey: "pop")
    }

    private func centreSymbol() {
        // The visual centre of the triangular play symbol sits left of its box centre.
        let dx: CGFloat = playing ? 0 : 1.5
        symbolLayer.position = CGPoint(x: bounds.midX + dx, y: bounds.midY)
    }
}
