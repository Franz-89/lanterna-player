import AppKit
import LanternaCore
import OpenGL.GL3

/// Hosts the video layer. It never draws controls and lets every mouse event through.
final class VideoView: NSView {
    private var videoLayer: (any VideoLayer)?
    private var renderer: (any VideoRenderer)?
    private var screenObservers: [Any] = []
    /// Redraws the model while it moves by itself (inertia, the turntable); exists only then.
    private var modelLink: CADisplayLink?

    private var pendingOnDraw: ((Bool) -> Void)?
    /// Called on the main thread after the renderer was told that the screen or its settings changed.
    var onScreenChange: (() -> Void)?

    var onDraw: ((Bool) -> Void)? {
        get { pendingOnDraw }
        set { pendingOnDraw = newValue; videoLayer?.onDraw = newValue }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        autoresizingMask = [.width, .height]
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func makeBackingLayer() -> CALayer {
        let container = CALayer()
        container.backgroundColor = Theme.background.cgColor
        return container
    }

    override func layout() {
        super.layout()
        // The video layer is a sublayer (the view manages only the container), so it follows the bounds by hand.
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        videoLayer?.frame = bounds
        CATransaction.commit()
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override var acceptsFirstResponder: Bool { false }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        videoLayer?.contentsScale = window?.backingScaleFactor ?? 2
    }

    /// How far above SDR white the window's screen can show (1 = no EDR). The potential value, not the current
    /// one: macOS raises the current headroom only once EDR content is on screen.
    var edrHeadroom: CGFloat {
        window?.screen?.maximumPotentialExtendedDynamicRangeColorComponentValue ?? 1
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        screenObservers.forEach(NotificationCenter.default.removeObserver)
        screenObservers = []
        guard let window else { return }
        // Moving to another screen, or the screen's settings changing (HDR switched on or off), changes the
        // headroom; full screen stays on the same screen, so the output stays.
        let update: (Notification) -> Void = { [weak self] _ in
            guard let self else { return }
            renderer?.screenChanged(headroom: edrHeadroom)
            onScreenChange?()
        }
        screenObservers = [
            NotificationCenter.default.addObserver(forName: NSWindow.didChangeScreenNotification, object: window, queue: .main, using: update),
            NotificationCenter.default.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main, using: update),
            // A moving model waits while the window is hidden and goes on when it shows again.
            NotificationCenter.default.addObserver(
                forName: NSWindow.didChangeOcclusionStateNotification, object: window, queue: .main
            ) { [weak self] _ in
                guard let self, let link = modelLink, window.occlusionState.contains(.visible) else { return }
                link.isPaused = false
                videoLayer?.setNeedsDisplay()
            },
        ]
    }

    deinit {
        screenObservers.forEach(NotificationCenter.default.removeObserver)
        modelLink?.invalidate()
    }

    /// Starts showing the renderer's frames. Until then the view is just black.
    func show(renderer: any VideoRenderer) {
        guard videoLayer == nil, let container = layer else { return }
        self.renderer = renderer
        renderer.onLayerChange = { [weak self] in self?.replaceLayer() }
        renderer.onModelAnimating = { [weak self] on in self?.setModelAnimating(on) }
        renderer.screenChanged(headroom: edrHeadroom)
        let video = renderer.makeLayer()
        video.contentsScale = window?.backingScaleFactor ?? 2
        video.frame = container.bounds
        video.onDraw = pendingOnDraw
        container.addSublayer(video)
        videoLayer = video
        video.setNeedsDisplay()
    }

    /// Starts or stops the display link that redraws a moving model. Nothing runs while the model is still.
    private func setModelAnimating(_ on: Bool) {
        guard on else {
            modelLink?.invalidate()
            modelLink = nil
            return
        }
        guard modelLink == nil, window != nil else { return }
        let link = displayLink(target: self, selector: #selector(modelTick(_:)))
        link.add(to: .main, forMode: .common)
        modelLink = link
    }

    @objc private func modelTick(_ link: CADisplayLink) {
        // A hidden window draws nothing, and the link sleeps until it shows again (see `viewDidMoveToWindow`).
        guard window?.occlusionState.contains(.visible) ?? false else {
            link.isPaused = true
            return
        }
        videoLayer?.setNeedsDisplay()
    }

    /// Swaps in a new layer from the renderer (its pixel format follows the SDR or EDR output) in one
    /// transaction, so the old picture stays until the new layer has drawn.
    private func replaceLayer() {
        guard let old = videoLayer, let renderer, let container = layer else { return }
        let video = renderer.makeLayer()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        video.contentsScale = old.contentsScale
        video.frame = old.frame
        video.onDraw = pendingOnDraw
        old.onDraw = nil
        container.replaceSublayer(old, with: video)
        videoLayer = video
        video.setNeedsDisplay()
        CATransaction.commit()
    }
}
