import AppKit

/// Counters used by `--input-test` to show which views received events.
enum InputLog {
    static var rootMouse = 0, windowKeys = 0, buttonClicks = 0
}

/// Container that receives every mouse event the video does not take.
final class RootView: NSView {
    override var acceptsFirstResponder: Bool { true }
    override func mouseDown(with event: NSEvent) { InputLog.rootMouse += 1; log("INPUT root view mouseDown") }
}

final class PlayerWindow: NSWindow {
    override func keyDown(with event: NSEvent) {
        InputLog.windowKeys += 1
        log("INPUT window keyDown chars=\(event.characters ?? "")")
    }
    override var canBecomeKey: Bool { true }
}

/// Video surface in `wid` mode: mpv draws into (and may add subviews/sublayers to) this view.
/// It returns nil from hitTest so neither it nor anything mpv adds under it sees mouse events.
final class WidVideoView: NSView {
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.backgroundColor = NSColor.black.cgColor
        autoresizingMask = [.width, .height]
    }
    required init?(coder: NSCoder) { fatalError() }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override var acceptsFirstResponder: Bool { false }
}

/// Video surface in `render` mode: backed by a `CAOpenGLLayer` that mpv renders into.
final class GLVideoView: NSView {
    let glLayer = GLVideoLayer()
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        autoresizingMask = [.width, .height]
    }
    required init?(coder: NSCoder) { fatalError() }
    override func makeBackingLayer() -> CALayer { glLayer }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override var acceptsFirstResponder: Bool { false }
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        glLayer.contentsScale = window?.backingScaleFactor ?? 2
    }
}

/// Bottom bar: a blurred HUD material with a few buttons, above the video in both modes.
final class ControlBar: NSVisualEffectView {
    init() {
        super.init(frame: .zero)
        material = .hudWindow
        blendingMode = .withinWindow
        state = .active
        wantsLayer = true
        layer?.cornerRadius = 12
        layer?.masksToBounds = true
        let stack = NSStackView()
        stack.orientation = .horizontal
        stack.spacing = 20
        stack.translatesAutoresizingMaskIntoConstraints = false
        for (symbol, name) in [("gobackward.10", "back"), ("pause.fill", "pause"), ("goforward.10", "forward"), ("speaker.wave.2.fill", "volume")] {
            let img = NSImage(systemSymbolName: symbol, accessibilityDescription: name)!
            let b = NSButton(image: img, target: self, action: #selector(clicked(_:)))
            b.isBordered = false
            b.contentTintColor = .white
            b.identifier = NSUserInterfaceItemIdentifier(name)
            b.symbolConfiguration = NSImage.SymbolConfiguration(pointSize: 20, weight: .regular)
            stack.addArrangedSubview(b)
        }
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }
    required init?(coder: NSCoder) { fatalError() }
    @objc private func clicked(_ b: NSButton) {
        InputLog.buttonClicks += 1
        log("INPUT button clicked: \(b.identifier?.rawValue ?? "?")")
    }
}
