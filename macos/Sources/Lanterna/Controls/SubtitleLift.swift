import AppKit

/// Keeps the subtitles above the control bar: tells the core how much of the bottom of the video the bar
/// covers (`Player.setSubtitleBottomReserve`), following the bar's fade so the subtitles glide up as it
/// appears and back down as it goes. The core raises only bottom-aligned lines; ASS signs stay put.
///
/// Runs a display link only during the fade (`Theme.fadeIn` / `Theme.fadeOut`, on the same ease-out
/// curve as the bar's opacity); nothing runs while the bar is still, and nothing is sent while the
/// reserve stays 0, so a file that opens with the bar hidden costs nothing.
final class SubtitleLift: NSObject {
    /// Room between the top of the bar and the lowest subtitle line.
    static let gap: CGFloat = 8

    /// What a fully shown bar covers at the bottom of the view, in points: its height, its margin and the gap.
    static func fullReserve(pip: Bool) -> CGFloat {
        pip ? Theme.pipBarH + Theme.pipBarMargin + gap : Theme.barH + Theme.barMargin + gap
    }

    /// The reserve when the bar is `progress` shown (0 to 1).
    static func reserve(progress: Double, pip: Bool) -> Double {
        Double(fullReserve(pip: pip)) * min(max(progress, 0), 1)
    }

    /// Sends a reserve and the view height, both in points.
    private let send: (Double, Double) -> Void
    private let viewHeight: () -> CGFloat
    private let makeLink: (Any, Selector) -> CADisplayLink?
    private let now: () -> CFTimeInterval

    /// How far the bar is shown, as far as the subtitles are concerned.
    private(set) var progress: Double = 0
    private var pip = false
    private var animation: (from: Double, to: Double, start: CFTimeInterval, duration: TimeInterval)?
    private var link: CADisplayLink?
    private var sent: (reserve: Double, height: Double) = (0, 0)

    init(
        send: @escaping (Double, Double) -> Void, viewHeight: @escaping () -> CGFloat,
        link: @escaping (Any, Selector) -> CADisplayLink?, now: @escaping () -> CFTimeInterval = CACurrentMediaTime
    ) {
        self.send = send
        self.viewHeight = viewHeight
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

    /// The view changed size: the same reserve is a different share of it.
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

    /// Sends the current reserve if it differs from the last one sent. A view with no height yet only
    /// matters once something is to be reserved.
    private func push() {
        let reserve = Self.reserve(progress: progress, pip: pip)
        let height = Double(viewHeight())
        guard height > 0, reserve != sent.reserve || (reserve > 0 && height != sent.height) else { return }
        sent = (reserve, height)
        send(reserve, height)
    }
}
