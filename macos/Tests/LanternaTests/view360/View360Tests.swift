import XCTest
import LanternaCore
@testable import Lanterna

/// The look maths is the core's (tested there); these check what the bridge hands to Swift.
final class LookBridgeTests: XCTestCase {
    func testAMouseDragTurnsTheViewAndCoastsOnARelease() {
        let drag = LookDrag.begin(x: 0, y: 0)
        XCTAssertNil(drag.moved(x: 0, y: 0, now: 0, fov: 90, width: 1920, height: 1080), "no movement, no turn")
        var total = 0.0
        for i in 1...10 {
            let angles = drag.moved(x: Double(i) * 20, y: 0, now: Double(i) * 0.01, fov: 90, width: 1920, height: 1080)
            total += angles?.dyaw ?? 0
        }
        XCTAssertEqual(total, -10 * 20 * 90 / 1920, accuracy: 1e-9, "the scene follows the pointer")
        XCTAssertNotNil(drag.release(now: 0.105))
        XCTAssertNil(drag.release(now: 0.5), "a pause before the release leaves no inertia")
    }

    func testTheInertiaRunsOutAndEndsWithNoSpeed() {
        var v: LookInertia? = LookInertia(vyaw: 300, vpitch: 0)
        var steps = 0
        while let current = v, steps < 1000 {
            v = lookInertiaStep(inertia: current, dt: 1.0 / 60).next
            steps += 1
        }
        XCTAssertNil(v)
        XCTAssertGreaterThan(steps, 10)
    }

    func testTheViewReturnsTheShortWayRound() {
        let from = ViewState(yaw: 170, pitch: 0, roll: 0, fov: 90), to = ViewState(yaw: -170, pitch: 10, roll: 0, fov: 60)
        let mid = lookLerpView(from: from, to: to, t: 0.5)
        XCTAssertEqual(abs(mid.yaw), 180, accuracy: 1e-9)
        XCTAssertEqual(mid.pitch, 5, accuracy: 1e-9)
        XCTAssertEqual(mid.fov, 75, accuracy: 1e-9)
    }

    func testTheCompassNumbers() {
        XCTAssertEqual(lookHeadingDegrees(yaw: -90), 270)
        XCTAssertEqual(lookFovDegrees(fov: 500), 120)
    }

    func testTheConstantsAreTheCores() {
        let c = lookConstants()
        XCTAssertEqual(c.keyStepDeg, 15)
        XCTAssertEqual(c.zoomStep, 1.1)
        XCTAssertEqual(c.resetSeconds, 0.25)
    }
}

final class OrientGeometryTests: XCTestCase {
    func testTheSceneHasTwoClosedRingsAndSixArmsFarthestFirst() {
        let scene = orientScene(yaw: 37, pitch: -23, roll: 11)
        for ring in [scene.horizon, scene.meridian] {
            XCTAssertEqual(ring.first!.x, ring.last!.x, accuracy: 1e-9)
            XCTAssertEqual(ring.first!.y, ring.last!.y, accuracy: 1e-9)
            XCTAssertEqual(ring.first!.z, ring.last!.z, accuracy: 1e-9)
            XCTAssertEqual(ring.count, 73)
        }
        XCTAssertEqual(scene.arms.count, 6)
        XCTAssertEqual(scene.arms.map(\.end.z), scene.arms.map(\.end.z).sorted())
    }

    func testPlacementAndHitShape() {
        XCTAssertEqual(OrientGeometry.origin(containerWidth: 1000), CGPoint(x: 920, y: 16))
        XCTAssertTrue(OrientGeometry.contains(CGPoint(x: 32, y: 32), diameter: 64))
        XCTAssertTrue(OrientGeometry.contains(CGPoint(x: 0, y: 0), diameter: 64), "the square, like Windows")
        XCTAssertFalse(OrientGeometry.contains(CGPoint(x: -1, y: 5), diameter: 64))
        XCTAssertFalse(OrientGeometry.contains(CGPoint(x: 32, y: 65), diameter: 64))
    }
}

final class View360KeyTests: XCTestCase {
    private func action(_ code: UInt16, _ chars: String?, _ mods: NSEvent.ModifierFlags) -> Command? {
        KeyMap.command(keyCode: code, characters: chars, modifiers: mods)
    }

    func testOptionArrowsTurnTheView() {
        XCTAssertEqual(action(KeyMap.left, nil, .option), .lookStep(yaw: -1, pitch: 0))
        XCTAssertEqual(action(KeyMap.right, nil, .option), .lookStep(yaw: 1, pitch: 0))
        XCTAssertEqual(action(KeyMap.up, nil, .option), .lookStep(yaw: 0, pitch: 1))
        XCTAssertEqual(action(KeyMap.down, nil, .option), .lookStep(yaw: 0, pitch: -1))
        XCTAssertNil(action(KeyMap.left, nil, .control), "control + arrows are Mission Control's")
    }

    func testCommandPlusMinusZoomAndRResets() {
        XCTAssertEqual(action(24, "=", .command), .zoomView(1))
        XCTAssertEqual(action(24, "+", [.command, .shift]), .zoomView(1))
        XCTAssertEqual(action(27, "-", .command), .zoomView(-1))
        XCTAssertEqual(action(15, "r", []), .resetView)
        let flat = CommandSituation(
            hasMedia: true, profile: mediaProfile(kind: .video, duration: 100, image: nil), is360: false, paused: false, casting: false,
            modelLayers: [])
        XCTAssertNil(resolveCommand(command: .resetView, situation: flat), "a flat video leaves the keys of the view alone")
        XCTAssertNil(resolveCommand(command: .zoomView(1), situation: flat))
    }
}
