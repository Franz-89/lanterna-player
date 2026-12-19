import Foundation

/// Playback times for the controls: `m:ss` under an hour, `h:mm:ss` from one hour.
enum TimeFormat {
    static func clock(_ seconds: Double) -> String {
        guard seconds.isFinite, seconds > 0 else { return "0:00" }
        let total = Int(seconds.rounded(.down))
        let h = total / 3600, m = (total % 3600) / 60, s = total % 60
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%d:%02d", m, s)
    }
}

extension TimeFormat {
    /// Time left, with a true minus sign (U+2212): "−1:30".
    static func remaining(duration: Double, position: Double) -> String {
        "\u{2212}" + clock(duration - position)
    }
}
