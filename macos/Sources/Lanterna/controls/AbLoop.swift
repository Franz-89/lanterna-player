import CoreGraphics
import LanternaCore

/// The A-B repeat: nothing, a first point waiting for its end, or a stretch that loops. Seconds. Port of `AbLoop`
/// in `windows/src/panels/settings/preferences.rs`.
enum AbLoop: Equatable {
    case off
    case point(Double)
    case range(Double, Double)

    /// The text of the menu item: what the next press does.
    var menuKey: Key {
        switch self {
        case .off: .menuRepeatAb
        case .point: .menuSetPointB
        case .range: .menuClearAb
        }
    }

    /// The state after the key is pressed at `position`: the first press sets A, the second sets B (the two may come in
    /// either order), the third clears. A second point at the same place, or one that is not a time, changes nothing.
    func advance(at position: Double) -> AbLoop {
        if case .range = self { return .off }
        guard position.isFinite, position >= 0 else { return self }
        switch self {
        case .off: return .point(position)
        case .point(let a) where abs(position - a) >= 0.001: return .range(min(a, position), max(a, position))
        default: return self
        }
    }

    /// The OSD line for the state: "A: 1:23", "A-B: 1:23 – 2:10" or "A-B repeat cleared".
    var message: String {
        switch self {
        case .off: Strings.text(.abCleared)
        case .point(let a): Strings.format(.abPoint, ["a": TimeFormat.clock(a)])
        case .range(let a, let b): Strings.format(.abRange, ["a": TimeFormat.clock(a), "b": TimeFormat.clock(b)])
        }
    }

    /// The stretch that loops, once both points are set.
    var range: (Double, Double)? {
        if case .range(let a, let b) = self { return (a, b) }
        return nil
    }

    /// The marks on the seek bar, as fractions of the duration: A, and B once it is set.
    func barPoints(duration: Double) -> (a: Double, b: Double?)? {
        guard duration > 0 else { return nil }
        func fraction(_ t: Double) -> Double { min(max(t / duration, 0), 1) }
        switch self {
        case .off: return nil
        case .point(let a): return (fraction(a), nil)
        case .range(let a, let b): return (fraction(a), fraction(b))
        }
    }
}

extension MediaInfo {
    /// The size the picture has on screen: the file's size, swapped when it is shown turned a quarter.
    var displaySize: CGSize {
        let size = CGSize(width: CGFloat(videoWidth), height: CGFloat(videoHeight))
        return videoRotation == 90 || videoRotation == 270 ? CGSize(width: size.height, height: size.width) : size
    }
}
