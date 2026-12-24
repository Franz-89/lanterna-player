import CoreGraphics
import Foundation
import LanternaCore

/// The small rules of model mode that need AppKit units: the clock the core is given, how a scroll becomes a zoom or a
/// pan, and the size of the viewport in pixels. The core owns the camera, the limits and the inertia; the app only
/// says how much and where.
enum ModelRules {
    /// The clock of every model call (orbit, release, the draw): seconds since the machine started, which never
    /// jumps and is the same on the main thread and in the layer's draw.
    static func now() -> Double { ProcessInfo.processInfo.systemUptime }

    /// Points of a smooth (trackpad) scroll that count as one wheel step: the same as for a picture.
    static let pointsPerStep = ImageRules.pointsPerNotch

    /// What a scroll does to a model.
    enum Scroll: Equatable {
        /// Zoom by this many wheel steps towards the pointer (positive: in).
        case zoom(steps: Double)
        /// Move the model by this many physical pixels (right and down positive), as the content follows the fingers.
        case pan(dx: Double, dy: Double)
    }

    /// The effect of one scroll event: the wheel and the two-finger scroll zoom (a wheel notch is one step, a smooth scroll
    /// in proportion to how far it goes); with Shift they pan. `up` is the vertical travel with the direction
    /// the user's device setting gives it (positive: the wheel was turned up), `deltaX` and `deltaY` the raw
    /// `scrollingDeltaX` and `scrollingDeltaY`. `nil` when nothing moved.
    static func scroll(up: CGFloat, deltaX: CGFloat, deltaY: CGFloat, precise: Bool, shift: Bool, backingScale: CGFloat) -> Scroll? {
        if shift {
            let unit = (precise ? 1 : pointsPerStep) * backingScale
            let dx = Double(deltaX * unit), dy = Double(deltaY * unit)
            return dx == 0 && dy == 0 ? nil : .pan(dx: dx, dy: dy)
        }
        guard up != 0 else { return nil }
        return .zoom(steps: precise ? Double(up / pointsPerStep) : (up > 0 ? 1 : -1))
    }

    /// The viewport of the model in physical pixels: the content view's size times the backing scale.
    static func viewport(_ size: CGSize, backingScale: CGFloat) -> (width: Double, height: Double) {
        (Double(size.width * backingScale), Double(size.height * backingScale))
    }

    /// What a press on the video does to a model: the left button turns it, Shift with the left button or the middle
    /// button moves it.
    enum Drag: Equatable { case orbit, pan }

    static func drag(button: Int, shift: Bool) -> Drag? {
        switch button {
        case 0: shift ? .pan : .orbit
        case 2: .pan
        default: nil
        }
    }

    /// Why the modifiers of a Blender file are not applied.
    enum ModifierReason: Equatable { case noBlender, blenderFailed, networkPaths }

    /// How many modifier names the notice lists.
    static let modifierNamesShown = 5

    /// What the notice of a Blender file shown without its modifiers says: at most five distinct modifier names, and why they are
    /// not applied. `nil` when nothing of the file is left out. The same rule as `modifier_notice` in the core.
    static func modifierNotice(_ info: MediaInfo) -> (names: String, reason: ModifierReason)? {
        var modifiers: [String]?
        var failed = false
        var network = false
        for warning in info.model?.warnings ?? [] {
            switch warning {
            case .missingModifiers(_, let names): if modifiers == nil { modifiers = names }
            case .blenderFailed: failed = true
            case .blendNetworkPaths: network = true
            default: break
            }
        }
        guard let modifiers else { return nil }
        var shown: [String] = []
        for name in modifiers where !shown.contains(name) { shown.append(name) }
        let more = shown.count > modifierNamesShown
        var text = shown.prefix(modifierNamesShown).joined(separator: ", ")
        if more || text.isEmpty { text += "…" }
        return (text, network ? .networkPaths : failed ? .blenderFailed : .noBlender)
    }

    /// The text key of the notice for `reason`.
    static func modifierNoticeKey(_ reason: ModifierReason) -> Key {
        switch reason {
        case .noBlender: .modelBlendNoBlender
        case .blenderFailed: .modelBlendFailed
        case .networkPaths: .modelBlendNetwork
        }
    }

    /// Whether the model that opened was missing files it refers to (a texture, a `.bin`).
    static func hasMissingFiles(_ info: MediaInfo) -> Bool {
        for warning in info.model?.warnings ?? [] {
            if case .missingFile = warning { return true }
        }
        return false
    }
}
