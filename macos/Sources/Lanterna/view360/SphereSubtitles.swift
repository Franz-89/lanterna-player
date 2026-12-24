import AppKit

/// The subtitles of a 360 video. mpv renders them into the flat picture the sphere pass projects, so they would
/// be bent and sit under the viewer: while a video is a sphere mpv draws none (`sub-visibility` off) and the host
/// reads the current text (`sub-text`, which follows the user's subtitle choice) and draws it flat over the view.
/// A picture subtitle has no text and so shows nothing there. Main thread only.
final class SphereSubtitles {
    /// How often the text is read while the subtitles are hidden.
    static let interval: TimeInterval = 0.12

    private let player: () -> PlayerController?
    private let hasMedia: () -> Bool
    private let show: (String) -> Void
    /// mpv's own subtitles are off because the video is a sphere.
    private(set) var hidden = false
    private var timer: Timer?
    private var reading = false

    init(player: @escaping () -> PlayerController?, hasMedia: @escaping () -> Bool, show: @escaping (String) -> Void) {
        self.player = player
        self.hasMedia = hasMedia
        self.show = show
    }

    deinit { timer?.invalidate() }

    /// Brings mpv's subtitles in line with the projection: off for a sphere, back on otherwise. `force` repeats the
    /// switch for a new file of the same kind (opening a file turns mpv's subtitles on again).
    func sync(is360: Bool, force: Bool = false) {
        guard is360 != hidden || (force && is360) else { return }
        hidden = is360
        // A read that found no player never answers.
        reading = false
        player()?.setSubtitlesDrawn(!is360)
        if is360 {
            guard timer == nil else { return }
            timer = Timer.scheduledTimer(withTimeInterval: Self.interval, repeats: true) { [weak self] _ in self?.read() }
        } else {
            timer?.invalidate()
            timer = nil
            show("")
        }
    }

    /// One read at a time; the answer is dropped when the video stopped being a sphere meanwhile.
    private func read() {
        guard hidden, hasMedia() else { return }
        guard !reading, let controller = player() else { return }
        reading = true
        controller.readSubtitleText { [weak self] text in
            guard let self else { return }
            reading = false
            if hidden { show(text) }
        }
    }
}

/// Draws the subtitle text of a 360 video flat, at the bottom of the video, above the bar like mpv's own.
final class SphereSubtitleView: NSView {
    var text = "" { didSet { if text != oldValue { needsDisplay = true } } }
    /// How far the bar is shown (0 to 1): the text rises as it appears.
    var progress: Double = 0 { didSet { if progress != oldValue { needsDisplay = true } } }
    var pip = false { didSet { if pip != oldValue { needsDisplay = true } } }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    /// The text size for a view `height` tall.
    static func fontSize(height: CGFloat) -> CGFloat { min(max(height / 22, 16), 42) }

    /// Where the lowest line ends, from the top: the bottom margin of mpv's subtitles while the bar is hidden, the
    /// bar's strip while it is shown.
    static func bottom(height: CGFloat, progress: Double, pip: Bool) -> CGFloat {
        let rest = height * 0.05
        let strip = SubtitleLift.fullInset(pip: pip)
        return height - (rest + max(strip - rest, 0) * CGFloat(min(max(progress, 0), 1)))
    }

    /// The lines to draw: the empty ones of the text are left out.
    static func lines(_ text: String) -> [String] {
        text.split(whereSeparator: \.isNewline).map(String.init).filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty }
    }

    override func draw(_ dirtyRect: NSRect) {
        let lines = Self.lines(text)
        guard !lines.isEmpty else { return }
        let size = Self.fontSize(height: bounds.height)
        let lineHeight = (size * 1.3).rounded()
        let bottom = Self.bottom(height: bounds.height, progress: progress, pip: pip)
        let width = bounds.width * 0.9
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        style.lineBreakMode = .byTruncatingTail
        func attributes(_ color: NSColor) -> [NSAttributedString.Key: Any] {
            [.font: NSFont.systemFont(ofSize: size, weight: .regular), .foregroundColor: color, .paragraphStyle: style]
        }
        for (i, line) in lines.reversed().enumerated() {
            let y = bottom - lineHeight * CGFloat(i + 1)
            let rect = { (dx: CGFloat, dy: CGFloat) in CGRect(x: (self.bounds.width - width) / 2 + dx, y: y + dy, width: width, height: lineHeight) }
            for (dx, dy) in [(-1.5, 0.0), (1.5, 0.0), (0.0, -1.5), (0.0, 1.5)] {
                (line as NSString).draw(in: rect(dx, dy), withAttributes: attributes(NSColor.black.withAlphaComponent(0.9)))
            }
            (line as NSString).draw(in: rect(0, 0), withAttributes: attributes(Theme.text))
        }
    }
}
