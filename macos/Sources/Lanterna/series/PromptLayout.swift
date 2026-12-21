import CoreGraphics
import LanternaCore

/// Where the two buttons over the video sit and how wide they are. Coordinates are those of the controls view
/// (origin top left); the sizes are the Windows ones.
enum PromptLayout {
    /// Space between the top of the bar and the bottom of a button.
    static let gapAboveBar: CGFloat = 14
    static let height = Theme.settingsControlH
    static let padX: CGFloat = 16
    static let minWidth: CGFloat = 112
    /// Space kept between the skip button and the next-episode button.
    static let between: CGFloat = 10
    /// How far the focus ring reaches outside a button.
    static let ringReach = FocusRingView.reach

    /// A rough width of `text` at `size`: a wide character counts a whole size, any other 0.6 of it.
    static func textWidth(_ text: String, size: CGFloat) -> CGFloat {
        text.reduce(0) { $0 + ($1.utf8.count >= 3 ? size : size * 0.60) }
    }

    /// The width of a button: the label or the message under it, with a margin each side, within the bar.
    static func width(label: String, message: String?, barWidth: CGFloat) -> CGFloat {
        let text = max(
            textWidth(label, size: Theme.fontBody), message.map { textWidth($0, size: Theme.fontSmall) } ?? 0)
        return min(max(text + 2 * padX, minWidth), barWidth)
    }

    struct Content: Equatable {
        var label: String
        var message: String?
        /// Sits at the right end of the bar (credits, preview, next episode) rather than the left.
        var end: Bool
    }

    struct Placed: Equatable {
        var rect: CGRect
        var visible: Bool
    }

    private static func place(_ content: Content, bar: CGRect, available: Bool) -> Placed {
        let w = width(label: content.label, message: content.message, barWidth: bar.width)
        let x = content.end ? bar.maxX - w : bar.minX
        let y = bar.minY - gapAboveBar - height
        return Placed(rect: CGRect(x: x, y: y, width: w, height: height), visible: available && w > 2 * padX && y >= 0)
    }

    /// Both buttons above `bar`. The start buttons (intro, recap) sit at the left, the end buttons (credits,
    /// preview, next episode) at the right. The next-episode button wins an end skip, and a start skip that would
    /// touch it is hidden. Nothing shows while a panel is open (`available` false).
    static func layout(skip: Content?, next: Content?, bar: CGRect, available: Bool) -> (skip: Placed?, next: Placed?) {
        let placedNext = next.map { place($0, bar: bar, available: available) }
        var placedSkip = skip.map { place($0, bar: bar, available: available) }
        if let content = skip, var placed = placedSkip, let nextPlaced = placedNext {
            placed.visible = placed.visible && !content.end && placed.rect.maxX + between <= nextPlaced.rect.minX
            placedSkip = placed
        }
        return (placedSkip, placedNext)
    }
}

/// The countdown anchored on a monotonic clock, so the fill can be worked out at draw time: the progress goes
/// from 0 to 1 over the countdown and stops while playback is paused or a panel holds it.
struct CountdownClock: Equatable {
    var remainingMs: UInt64
    /// A monotonic reading (seconds) taken when `remainingMs` was current.
    var capturedAt: Double
    var running: Bool

    static func progress(remainingMs: UInt64, total: UInt64) -> Double {
        guard total > 0 else { return 1 }
        return 1 - Double(min(remainingMs, total)) / Double(total)
    }

    func progress(at now: Double, total: UInt64 = nextEpisodeCountdownMs()) -> Double {
        let elapsed = running ? max(now - capturedAt, 0) * 1000 : 0
        let left = remainingMs > UInt64(elapsed) ? remainingMs - UInt64(elapsed) : 0
        return Self.progress(remainingMs: left, total: total)
    }
}
