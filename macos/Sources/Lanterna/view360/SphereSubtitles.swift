import AppKit
import LanternaCore

/// The subtitles of a 360 video. mpv renders them into the flat picture the sphere pass projects, so they would
/// be bent and sit under the viewer: while a video is a sphere mpv draws none and the window reads the text of both
/// tracks (which follows the user's choice) and draws it flat over the view. The core keeps mpv's own off, also for
/// the files opened later. A picture subtitle has no text and so shows nothing there. Main thread only.
final class SphereSubtitles {
    /// How often the text is read while the subtitles are hidden.
    static let interval: TimeInterval = 0.12

    private let player: () -> PlayerController?
    private let hasMedia: () -> Bool
    private let show: (HostSubtitles?) -> Void
    /// mpv's own subtitles are off because the video is a sphere.
    private(set) var hidden = false
    private var timer: Timer?
    private var reading = false

    init(player: @escaping () -> PlayerController?, hasMedia: @escaping () -> Bool, show: @escaping (HostSubtitles?) -> Void) {
        self.player = player
        self.hasMedia = hasMedia
        self.show = show
    }

    deinit { timer?.invalidate() }

    /// Brings mpv's subtitles in line with the projection: off for a sphere, back on otherwise.
    func sync(is360: Bool) {
        guard is360 != hidden else { return }
        hidden = is360
        // A read that found no player never answers.
        reading = false
        player()?.setSubtitlesOnHost(is360)
        if is360 {
            guard timer == nil else { return }
            timer = Timer.scheduledTimer(withTimeInterval: Self.interval, repeats: true) { [weak self] _ in self?.read() }
        } else {
            timer?.invalidate()
            timer = nil
            show(nil)
        }
    }

    /// One read at a time; the answer is dropped when the video stopped being a sphere meanwhile.
    private func read() {
        guard hidden, hasMedia() else { return }
        guard !reading, let controller = player() else { return }
        reading = true
        controller.readHostSubtitles { [weak self] text in
            guard let self else { return }
            reading = false
            if hidden { show(text) }
        }
    }
}

/// Draws the subtitles of a 360 video flat, at the bottom of the video, above the bar like mpv's own.
final class SphereSubtitleView: NSView {
    var subtitles: HostSubtitles? { didSet { if subtitles != oldValue { needsDisplay = true } } }
    /// How far the bar is shown (0 to 1): the text rises as it appears.
    var progress: Double = 0 { didSet { if progress != oldValue { needsDisplay = true } } }
    var pip = false { didSet { if pip != oldValue { needsDisplay = true } } }

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func draw(_ dirtyRect: NSRect) {
        guard let subtitles else { return }
        // Size and place of the lines are the core's, the same on the platforms that draw them.
        let lines = hostSubtitleLines(
            subtitles: subtitles, height: bounds.height, strip: SubtitleLift.fullInset(pip: pip), shown: progress)
        let width = bounds.width * 0.9
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        style.lineBreakMode = .byTruncatingTail
        for line in lines {
            func attributes(_ color: NSColor) -> [NSAttributedString.Key: Any] {
                [.font: NSFont.systemFont(ofSize: line.size, weight: .regular), .foregroundColor: color, .paragraphStyle: style]
            }
            let rect = { (dx: CGFloat, dy: CGFloat) in
                CGRect(x: (self.bounds.width - width) / 2 + dx, y: line.top + dy, width: width, height: line.height)
            }
            for (dx, dy) in [(-1.5, 0.0), (1.5, 0.0), (0.0, -1.5), (0.0, 1.5)] {
                (line.text as NSString).draw(in: rect(dx, dy), withAttributes: attributes(NSColor.black.withAlphaComponent(0.9)))
            }
            (line.text as NSString).draw(in: rect(0, 0), withAttributes: attributes(Theme.text))
        }
    }
}
