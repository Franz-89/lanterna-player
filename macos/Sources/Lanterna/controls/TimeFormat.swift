import Foundation
import LanternaCore

/// Playback times for the controls: `m:ss` under an hour, `h:mm:ss` from one hour (the core's rule).
enum TimeFormat {
    static func clock(_ seconds: Double) -> String { clockText(seconds: seconds) }
}

extension TimeFormat {
    /// Time left, with a true minus sign (U+2212): "−1:30".
    static func remaining(duration: Double, position: Double) -> String {
        Strings.handOverTexts()
        return remainingTimeText(secs: duration - position)
    }
}
