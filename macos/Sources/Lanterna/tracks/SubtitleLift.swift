import AppKit

/// Keeps the subtitles above the control bar: tells the core how tall the strip the bar covers at the bottom
/// of the video is (`Player.setSubtitleBottomInset`, the same core function the Windows app uses), following
/// the bar's fade so the subtitles glide up as it appears and back down as it goes. The core raises text
/// subtitles and ASS lines placed by their style; ASS lines with an explicit `\pos` stay put.
///
/// The bar counts as shown from the moment it starts to appear until its fade-out has ended, as on Windows.
/// The inset is in the video view's backing pixels (points times the backing scale), with the view height in
/// the same pixels, and the core turns it into an integer `sub-pos`. Runs a display link only during the fade
/// (`Theme.fadeIn` / `Theme.fadeOut`, on the same ease-out curve as the bar's opacity); nothing runs while the
/// bar is still, and a value that rounds to the one already sent is skipped, so a file that opens with the
/// bar hidden costs nothing.
final class SubtitleLift: NSObject {
    /// Room between the top of the bar and the lowest subtitle line (Windows' `SUBTITLE_BAR_GAP`).
    static let gap: CGFloat = 8

    /// What a fully shown bar covers at the bottom of the view, in points: its height, its margin and the gap.
    static func fullInset(pip: Bool) -> CGFloat {
        pip ? Theme.pipBarH + Theme.pipBarMargin + gap : Theme.barH + Theme.barMargin + gap
    }

    /// The inset in backing pixels when the bar is `progress` shown (0 to 1); `nil` when it is 0.
    static func inset(progress: Double, pip: Bool, scale: CGFloat) -> UInt32? {
        let pixels = (Double(fullInset(pip: pip)) * min(max(progress, 0), 1) * Double(scale)).rounded()
        return pixels > 0 ? UInt32(pixels) : nil
    }

    /// Sends the inset and the view height, both in backing pixels.
    private let send: (UInt32?, UInt32) -> Void
    /// The video view's height in points and its backing scale factor.
    private let viewMetrics: () -> (height: CGFloat, scale: CGFloat)
    private let makeLink: (Any, Selector) -> CADisplayLink?
    private let now: () -> CFTimeInterval

    /// Called with the progress each time it changes (the subtitles a 360 video draws follow the bar).
    var onProgress: ((Double) -> Void)?

    /// How far the bar is shown, as far as the subtitles are concerned.
    private(set) var progress: Double = 0
    private var pip = false
    private var animation: (from: Double, to: Double, start: CFTimeInterval, duration: TimeInterval)?
    private var link: CADisplayLink?
    private var sent: (inset: UInt32?, height: UInt32)?

    init(
        send: @escaping (UInt32?, UInt32) -> Void, viewMetrics: @escaping () -> (height: CGFloat, scale: CGFloat),
        link: @escaping (Any, Selector) -> CADisplayLink?, now: @escaping () -> CFTimeInterval = CACurrentMediaTime
    ) {
        self.send = send
        self.viewMetrics = viewMetrics
        self.makeLink = link
        self.now = now
    }

    deinit { link?.invalidate() }

    /// The bar starts showing or hiding; `animated: false` jumps to the end.
    func setShown(_ shown: Bool, animated: Bool = true) {
        let target: Double = shown ? 1 : 0
        guard animated else {
            stop()
            progress = target
            push()
            return
        }
        guard target != (animation?.to ?? progress) else { return }
        animation = (progress, target, now(), shown ? Theme.fadeIn : Theme.fadeOut)
        if link == nil, let created = makeLink(self, #selector(tick(_:))) {
            created.add(to: .main, forMode: .common)
            link = created
        }
        if link == nil { finish() }
    }

    /// The compact Picture-in-Picture bar replaces the full one (or the other way round).
    func setPip(_ on: Bool) {
        guard on != pip else { return }
        pip = on
        push()
    }

    /// The view changed size or moved to a screen with another scale.
    func viewResized() { push() }

    @objc private func tick(_ link: CADisplayLink) { step() }

    /// Moves the animation to the current time (the display link's work; also called by tests).
    func step() {
        guard let animation else { return stop() }
        let linear = animation.duration > 0 ? min((now() - animation.start) / animation.duration, 1) : 1
        progress = animation.from + (animation.to - animation.from) * Motion.easeOutCubic(linear)
        push()
        if linear >= 1 { finish() }
    }

    private func finish() {
        if let animation { progress = animation.to }
        animation = nil
        stop()
        push()
    }

    private func stop() {
        link?.invalidate()
        link = nil
    }

    /// Sends the current inset if it differs from the last one sent. A view with no height yet only matters
    /// once something is to be lifted; while the inset is `nil` the height does not matter either.
    private func push() {
        onProgress?(progress)
        let metrics = viewMetrics()
        let inset = Self.inset(progress: progress, pip: pip, scale: metrics.scale)
        let height = UInt32((metrics.height * metrics.scale).rounded())
        guard height > 0 else { return }
        if let sent {
            guard inset != sent.inset || (inset != nil && height != sent.height) else { return }
        } else if inset == nil {
            return
        }
        sent = (inset, height)
        send(inset, height)
    }
}
