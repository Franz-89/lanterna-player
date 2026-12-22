import Foundation
import LanternaCore

/// The pure maths of the 360 degree interaction: drag to angles, release velocity, inertia decay, the
/// animated return to the initial view and the numbers the orientation sphere speaks. Same formulas and constants
/// as `windows/src/view360/look360.rs`. Nothing here touches AppKit, so all of it is unit tested.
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
    static let fovMin = 25.0, fovMax = 120.0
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

/// A world vector as the viewer sees it: `x` to the right, `y` up and `z` along the line of sight
/// (positive is ahead, in the half of the sphere being looked at).
struct SeenVector: Equatable {
    var x: Double, y: Double, z: Double
}

/// The orientation sphere as numbers (`windows/src/view360/orient_sphere.rs`): a round glass widget showing the three
/// world axes as the viewer sees them. The world is turned by the current view, so the centre of the disc is
/// where the video looks.
enum OrientGeometry {
    static let size = Theme.orientSize
    static let margin = Theme.orientMargin
    static let axisX: [Double] = [1, 0, 0]
    static let axisY: [Double] = [0, 1, 0]
    static let axisZ: [Double] = [0, 0, 1]

    /// Orthographic view of the world vector `v` from a camera turned by `view`: the inverse of the
    /// rotations the shader applies to a ray (roll about the line of sight, then pitch, then yaw).
    static func project(yaw: Double, pitch: Double, roll: Double, _ v: [Double]) -> SeenVector {
        var x = v[0], y = v[1], z = v[2]
        let (sy, cy) = (sin(yaw * .pi / 180), cos(yaw * .pi / 180))
        (x, z) = (cy * x - sy * z, sy * x + cy * z)
        let (sp, cp) = (sin(pitch * .pi / 180), cos(pitch * .pi / 180))
        (y, z) = (cp * y - sp * z, sp * y + cp * z)
        let (sr, cr) = (sin(roll * .pi / 180), cos(roll * .pi / 180))
        (x, y) = (cr * x - sr * y, sr * x + cr * y)
        return SeenVector(x: x, y: y, z: z)
    }

    /// Top-left of the widget in a window `width` wide.
    static func origin(containerWidth width: CGFloat) -> CGPoint {
        CGPoint(x: width - margin - size, y: margin)
    }

    /// Whether `point` (widget coordinates) is on the widget: its whole square, as on Windows.
    static func contains(_ point: CGPoint, diameter d: CGFloat) -> Bool {
        point.x >= 0 && point.x <= d && point.y >= 0 && point.y <= d
    }
}

extension Projection {
    /// Drawn as a sphere by the host: equirectangular, dual fisheye or GoPro MAX cubemap.
    var isSphere: Bool { kind == .equirectangular || kind == .dualFisheye || kind == .eac }

    /// The rotation that levels the picture while "Level horizon" is on (`level_rotation` in the core): the
    /// camera's motion data of a dual fisheye, the pose of an equirectangular picture, else `nil`. Nine
    /// numbers, row-major.
    var levelMatrix: [Double]? {
        let m: [Double]?
        switch kind {
        case .dualFisheye: m = lenses?.level
        case .equirectangular: m = level
        default: m = nil
        }
        return m?.count == 9 ? m : nil
    }

    /// The picture carries a levelling the "Level horizon" setting can apply (`Projection::can_level` in the core).
    var canLevel: Bool { levelMatrix != nil }

    /// Where the middle of the picture lies on the sphere, degrees right and up: only an equirectangular
    /// picture is placed (a dual fisheye or a cubemap covers it by itself); 0 otherwise.
    var centre: (h: Double, v: Double) {
        guard kind == .equirectangular else { return (0, 0) }
        func within(_ c: Double, _ limit: Double) -> Double { c.isFinite ? min(max(c, -limit), limit) : 0 }
        return (within(centerH, 180), within(centerV, 90))
    }
}

extension Notification.Name {
    /// The 360 view, the projection or the video's size changed: the video layer must draw again, also
    /// while paused. `userInfo["videoSize"]` (a `CGSize`) comes with a new file.
    static let lanternaSphereChanged = Notification.Name("lanterna.sphereChanged")
}
