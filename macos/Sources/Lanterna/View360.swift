import Foundation
import LanternaCore

/// The pure maths of the 360 degree interaction: drag to angles, release velocity, inertia decay, the
/// animated return to the initial view and the numbers the compass shows. Same formulas and constants
/// as `windows/src/look360.rs`. Nothing here touches AppKit, so all of it is unit tested.
enum Look360 {
    /// The inertia's speed falls to 1/e of its value every 0.35 s.
    static let inertiaTau = 0.35
    /// The inertia stops below this angular speed (degrees per second).
    static let inertiaStop = 3.0
    /// Fastest release speed that is turned into inertia (degrees per second).
    static let inertiaMax = 600.0
    /// Pointer samples older than this do not count towards the release speed.
    static let velocityWindow = 0.10
    /// A pointer that rested longer than this before the release leaves no inertia.
    static let velocityRest = 0.06
    /// Samples older than this are dropped from a drag.
    static let sampleKeep = 0.25
    /// The arrow keys turn the view by this many degrees.
    static let keyStepDeg = 15.0
    /// Zoom factor of one wheel notch and of one ⌘+ / ⌘− press.
    static let zoomStep = 1.1
    /// Limits of the horizontal field of view (the core's `FOV_MIN` and `FOV_MAX`).
    static let fovMin = 30.0, fovMax = 120.0
    /// Length of the animated return to the initial view.
    static let resetDuration: TimeInterval = 0.250

    /// Vertical field of view implied by the horizontal one on a `w` x `h` picture (square pixels).
    static func verticalFov(fovH: Double, width: Double, height: Double) -> Double {
        guard width > 0, height > 0 else { return fovH }
        return 2 * atan(tan(fovH * .pi / 360) * height / width) * 180 / .pi
    }

    /// View change `(dyaw, dpitch)` for a pointer move of `(dx, dy)` points (`dy` positive downward), so
    /// that the scene follows the cursor: degrees per point are the horizontal field of view over the
    /// width, and the vertical one over the height. Dragging right turns the view left; dragging down
    /// turns it up.
    static func dragToAngles(dx: Double, dy: Double, fovH: Double, width: Double, height: Double) -> (dyaw: Double, dpitch: Double) {
        guard width > 0, height > 0 else { return (0, 0) }
        let fovV = verticalFov(fovH: fovH, width: width, height: height)
        return (-dx * fovH / width, dy * fovV / height)
    }

    /// One pointer movement of a drag, as angles.
    struct Sample: Equatable {
        /// Seconds since a fixed origin.
        var t: Double
        var dyaw: Double
        var dpitch: Double
    }

    /// Angular velocity of the view (degrees per second) that keeps turning after the release.
    struct Inertia: Equatable {
        var vyaw: Double
        var vpitch: Double

        /// Velocity at release from the recent samples (oldest first), or `nil` when the pointer had
        /// stopped or moved too little to coast.
        static func fromRelease(_ samples: [Sample], now: Double) -> Inertia? {
            guard let newest = samples.last, now - newest.t <= velocityRest else { return nil }
            let recent = samples.filter { newest.t - $0.t <= velocityWindow }
            guard let first = recent.first, recent.count >= 2 else { return nil }
            let span = newest.t - first.t
            guard span >= 0.008 else { return nil }
            // The first sample only marks the start of the interval: its own movement happened before it.
            let yaw = recent.dropFirst().reduce(0) { $0 + $1.dyaw }
            let pitch = recent.dropFirst().reduce(0) { $0 + $1.dpitch }
            var v = Inertia(vyaw: yaw / span, vpitch: pitch / span)
            let speed = v.speed
            if speed > inertiaMax {
                v.vyaw *= inertiaMax / speed
                v.vpitch *= inertiaMax / speed
            }
            return v.isMoving ? v : nil
        }

        var speed: Double { hypot(vyaw, vpitch) }

        /// True while the speed is above the stopping threshold.
        var isMoving: Bool { speed >= inertiaStop }

        /// Advances by `dt` seconds and returns the angles travelled. The speed decays exponentially; the
        /// distance is the exact integral over the step, so it does not depend on the frame rate.
        mutating func step(_ dt: Double) -> (dyaw: Double, dpitch: Double) {
            let dt = min(max(dt, 0), 0.1)
            let k = exp(-dt / inertiaTau)
            let travel = inertiaTau * (1 - k)
            let out = (vyaw * travel, vpitch * travel)
            vyaw *= k
            vpitch *= k
            return out
        }
    }

    /// Wraps a heading into (-180, 180].
    static func wrapYaw(_ yaw: Double) -> Double {
        var y = yaw.truncatingRemainder(dividingBy: 360)
        if y > 180 { y -= 360 }
        if y <= -180 { y += 360 }
        return y
    }

    /// The view `t` (0...1) of the way from `from` to `to`; yaw takes the short way round.
    static func lerp(_ from: ViewState, _ to: ViewState, _ t: Double) -> ViewState {
        let dyaw = wrapYaw(to.yaw - from.yaw)
        return ViewState(
            yaw: wrapYaw(from.yaw + dyaw * t), pitch: from.pitch + (to.pitch - from.pitch) * t, roll: to.roll,
            fov: from.fov + (to.fov - from.fov) * t)
    }

    /// Heading shown to the user: the yaw as a compass bearing, 0...359 (0 straight ahead, 90 to the right).
    static func headingDegrees(_ yaw: Double) -> Int {
        let wrapped = yaw.truncatingRemainder(dividingBy: 360)
        let positive = wrapped < 0 ? wrapped + 360 : wrapped
        return Int(positive.rounded()) % 360
    }

    /// The field of view as shown in the message, in whole degrees.
    static func fovDegrees(_ fov: Double) -> Int { Int(min(max(fov, fovMin), fovMax).rounded()) }

    /// Zoom factor for a vertical scroll of `points` on a trackpad: 24 points make one notch.
    static func zoomFactor(forScrollPoints points: Double) -> Double { pow(zoomStep, points / 24) }
}

/// The compass drawing as numbers (`windows/src/ui/compass.rs`): the dial turns opposite to the heading
/// so that the direction being looked at is always at the top; the wedge is the field of view.
enum CompassGeometry {
    static let size: CGFloat = 56
    static let margin: CGFloat = 16
    /// Cardinal letters at their bearings: north is the straight-ahead direction of the file.
    static let cardinals: [(bearing: Double, letter: String)] = [(0, "N"), (90, "E"), (180, "S"), (270, "O")]

    /// The point at `bearing` degrees clockwise from the top, `radius` from the centre, in a view whose
    /// y axis points down.
    static func point(center: CGPoint, bearing: Double, radius: CGFloat) -> CGPoint {
        let a = bearing * .pi / 180
        return CGPoint(x: center.x + CGFloat(sin(a)) * radius, y: center.y - CGFloat(cos(a)) * radius)
    }

    /// Half the angle of the wedge: half the field of view, kept visible.
    static func wedgeHalfAngle(fov: Double) -> Double { min(max(fov / 2, 10), 75) }

    /// Outline of the field-of-view wedge: the centre, then points along the arc from left to right.
    static func wedge(diameter d: CGFloat, fov: Double) -> [CGPoint] {
        let mid = d / 2, center = CGPoint(x: mid, y: mid)
        let half = wedgeHalfAngle(fov: fov)
        let steps = max(Int((half * 2 / 5).rounded(.up)), 2)
        var points = [center]
        for i in 0...steps {
            points.append(point(center: center, bearing: -half + 2 * half * Double(i) / Double(steps), radius: mid * 0.84))
        }
        return points
    }

    /// Bearings (on screen, from the top) of the ticks between the letters, for a heading of `yaw`.
    static func tickBearings(yaw: Double) -> [Double] {
        (0..<12).filter { $0 % 3 != 0 }.map { Double($0) * 30 - yaw }
    }

    /// Where each letter sits for a heading of `yaw`.
    static func letterPositions(diameter d: CGFloat, yaw: Double) -> [(letter: String, point: CGPoint, isNorth: Bool)] {
        let mid = d / 2, center = CGPoint(x: mid, y: mid)
        return cardinals.map {
            ($0.letter, point(center: center, bearing: $0.bearing - yaw, radius: mid * 0.66), $0.bearing == 0)
        }
    }

    /// Whether `point` (view coordinates) is on the round compass of diameter `d`.
    static func contains(_ point: CGPoint, diameter d: CGFloat) -> Bool {
        hypot(point.x - d / 2, point.y - d / 2) <= d / 2
    }

    /// Top-left of the compass in a window `width` wide.
    static func origin(containerWidth width: CGFloat) -> CGPoint {
        CGPoint(x: width - margin - size, y: margin)
    }
}

extension Notification.Name {
    /// The 360 view, the projection or the video's size changed: the video layer must draw again, also
    /// while paused. `userInfo["videoSize"]` (a `CGSize`) comes with a new file.
    static let lanternaSphereChanged = Notification.Name("lanterna.sphereChanged")
}
