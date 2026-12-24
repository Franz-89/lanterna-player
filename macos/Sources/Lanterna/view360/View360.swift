import Foundation
import LanternaCore

/// The orientation sphere's place in the window. The sphere's maths (the view, the rings, the axes) is the core's:
/// `orientScene`.
enum OrientGeometry {
    static let size = Theme.orientSize
    static let margin = Theme.orientMargin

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

    /// The picture carries a levelling the "Level horizon" setting can apply (the core's rule).
    var canLevel: Bool { projectionCanLevel(projection: self) }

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
