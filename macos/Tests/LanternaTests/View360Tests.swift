import XCTest
import LanternaCore
@testable import Lanterna

final class Look360Tests: XCTestCase {
    private func close(_ a: Double, _ b: Double, _ eps: Double = 1e-6) -> Bool { abs(a - b) < eps }

    func testDraggingAQuarterOfTheWidthTurnsAQuarterOfTheFieldOfView() {
        let (dyaw, dpitch) = Look360.dragToAngles(dx: 480, dy: 0, fovH: 90, width: 1920, height: 1080)
        XCTAssertTrue(close(dyaw, -22.5), "\(dyaw)")
        XCTAssertEqual(dpitch, 0)
        let (back, _) = Look360.dragToAngles(dx: -480, dy: 0, fovH: 90, width: 1920, height: 1080)
        XCTAssertTrue(close(back, 22.5), "the scene follows the cursor")
    }

    func testVerticalDragUsesTheVerticalFieldOfView() {
        let fovV = Look360.verticalFov(fovH: 90, width: 1920, height: 1080)
        XCTAssertEqual(fovV, 58.7, accuracy: 0.1)
        XCTAssertTrue(close(Look360.dragToAngles(dx: 0, dy: 270, fovH: 90, width: 1920, height: 1080).dpitch, fovV / 4))
        XCTAssertTrue(close(Look360.dragToAngles(dx: 0, dy: -270, fovH: 90, width: 1920, height: 1080).dpitch, -fovV / 4))
        let zoomed = Look360.dragToAngles(dx: 100, dy: 0, fovH: 45, width: 1920, height: 1080).dyaw
        let wide = Look360.dragToAngles(dx: 100, dy: 0, fovH: 90, width: 1920, height: 1080).dyaw
        XCTAssertLessThan(abs(zoomed), abs(wide), "zooming in shrinks the angle per point")
        XCTAssertEqual(Look360.dragToAngles(dx: 5, dy: 5, fovH: 90, width: 0, height: 0).dyaw, 0)
    }

    func testReleaseVelocityComesFromTheLastMoments() {
        // 2 degrees every 10 ms = 200 degrees per second to the right
        let samples = (0..<10).map { Look360.Sample(t: Double($0) * 0.01, dyaw: 2, dpitch: 0) }
        let v = Look360.Inertia.fromRelease(samples, now: 0.095)
        XCTAssertNotNil(v)
        XCTAssertEqual(v?.vyaw ?? 0, 200, accuracy: 1)
        XCTAssertEqual(v?.vpitch ?? 1, 0, accuracy: 1e-9)
        XCTAssertNil(Look360.Inertia.fromRelease(samples, now: 0.5), "a pause before the release leaves no inertia")
        let slow = [Look360.Sample(t: 0, dyaw: 0.01, dpitch: 0), Look360.Sample(t: 0.02, dyaw: 0.01, dpitch: 0)]
        XCTAssertNil(Look360.Inertia.fromRelease(slow, now: 0.03), "too little movement")
        XCTAssertNil(Look360.Inertia.fromRelease([], now: 0))
        XCTAssertNil(Look360.Inertia.fromRelease(Array(samples.prefix(1)), now: 0), "one sample tells no speed")
    }

    func testReleaseVelocityIsCapped() {
        let fast = (0..<6).map { Look360.Sample(t: Double($0) * 0.01, dyaw: 50, dpitch: 0) }
        XCTAssertEqual(Look360.Inertia.fromRelease(fast, now: 0.05)?.speed ?? 0, Look360.inertiaMax, accuracy: 1e-6)
    }

    func testInertiaDecaysExponentiallyAndStops() {
        var v = Look360.Inertia(vyaw: 120, vpitch: 0)
        let d = v.step(0.1).dyaw
        let k = exp(-0.1 / Look360.inertiaTau)
        XCTAssertTrue(close(v.vyaw, 120 * k))
        XCTAssertTrue(close(d, 120 * Look360.inertiaTau * (1 - k)))
        // the total distance is v0 * tau however it is sliced into frames
        var a = Look360.Inertia(vyaw: 120, vpitch: 60), b = a
        var ya = 0.0, yb = 0.0
        for _ in 0..<200 { ya += a.step(0.016).dyaw }
        for _ in 0..<100 { yb += b.step(0.032).dyaw }
        XCTAssertEqual(ya, yb, accuracy: 0.01)
        XCTAssertEqual(ya, 120 * Look360.inertiaTau, accuracy: 0.1)
        var c = Look360.Inertia(vyaw: 300, vpitch: 0)
        var steps = 0
        while c.isMoving {
            _ = c.step(0.016)
            steps += 1
            XCTAssertLessThan(steps, 1000)
        }
        XCTAssertEqual(Double(steps) * 0.016, Look360.inertiaTau * log(300 / Look360.inertiaStop), accuracy: 0.05)
    }

    func testALongFrameDoesNotOvershoot() {
        var v = Look360.Inertia(vyaw: 100, vpitch: 0)
        XCTAssertLessThan(v.step(5).dyaw, 100 * Look360.inertiaTau * 0.3 + 1)
    }

    func testViewInterpolationTakesTheShortWay() {
        let from = ViewState(yaw: 170, pitch: 40, roll: 0, fov: 50)
        let to = ViewState(yaw: -170, pitch: 0, roll: 0, fov: 90)
        let mid = Look360.lerp(from, to, 0.5)
        XCTAssertTrue(close(abs(mid.yaw), 180), "\(mid.yaw)")
        XCTAssertTrue(close(mid.pitch, 20) && close(mid.fov, 70))
        let end = Look360.lerp(from, to, 1)
        XCTAssertTrue(close(end.yaw, -170) && close(end.fov, 90))
        XCTAssertEqual(Look360.lerp(from, to, 0).yaw, 170)
    }

    func testHeadingAndFieldOfViewLabels() {
        XCTAssertEqual(Look360.headingDegrees(0), 0)
        XCTAssertEqual(Look360.headingDegrees(90), 90)
        XCTAssertEqual(Look360.headingDegrees(-90), 270)
        XCTAssertEqual(Look360.headingDegrees(180), 180)
        XCTAssertEqual(Look360.headingDegrees(359.7), 0)
        XCTAssertEqual(Look360.fovDegrees(74.6), 75)
        XCTAssertEqual(Look360.fovDegrees(500), 120)
        XCTAssertEqual(Look360.fovDegrees(1), 30)
    }

    func testTrackpadZoomIsOneStepPerTwentyFourPoints() {
        XCTAssertEqual(Look360.zoomFactor(forScrollPoints: 24), Look360.zoomStep, accuracy: 1e-9)
        XCTAssertEqual(Look360.zoomFactor(forScrollPoints: 0), 1)
        XCTAssertLessThan(Look360.zoomFactor(forScrollPoints: -10), 1)
    }
}

final class OrientGeometryTests: XCTestCase {
    private func near(_ s: SeenVector, _ x: Double, _ y: Double, _ z: Double, line: UInt = #line) {
        XCTAssertEqual(s.x, x, accuracy: 1e-9, line: line)
        XCTAssertEqual(s.y, y, accuracy: 1e-9, line: line)
        XCTAssertEqual(s.z, z, accuracy: 1e-9, line: line)
    }

    private func seen(_ yaw: Double, _ pitch: Double, _ roll: Double, _ v: [Double]) -> SeenVector {
        OrientGeometry.project(yaw: yaw, pitch: pitch, roll: roll, v)
    }

    func testTheFrontViewPutsFrontAtTheCentreAhead() {
        near(seen(0, 0, 0, OrientGeometry.axisX), 1, 0, 0)
        near(seen(0, 0, 0, OrientGeometry.axisY), 0, 1, 0)
        near(seen(0, 0, 0, OrientGeometry.axisZ), 0, 0, 1)
    }

    func testTurningRightSwingsTheFrontToTheLeft() {
        near(seen(90, 0, 0, OrientGeometry.axisZ), -1, 0, 0)
        near(seen(90, 0, 0, OrientGeometry.axisX), 0, 0, 1)
        near(seen(180, 0, 0, OrientGeometry.axisZ), 0, 0, -1)
        near(seen(-90, 0, 0, OrientGeometry.axisZ), 1, 0, 0)
    }

    func testLookingUpTiltsTheUpAxisTowardsTheCentre() {
        near(seen(0, 90, 0, OrientGeometry.axisY), 0, 0, 1)
        near(seen(0, 90, 0, OrientGeometry.axisZ), 0, -1, 0)
        near(seen(0, -90, 0, OrientGeometry.axisY), 0, 0, -1)
        let half = seen(0, 45, 0, OrientGeometry.axisY)
        XCTAssertTrue(half.y > 0.7 && half.z > 0.7)
    }

    func testARollTurnsTheWorldTheOtherWay() {
        near(seen(0, 0, 90, OrientGeometry.axisX), 0, 1, 0)
    }

    func testProjectionKeepsLengths() {
        for axis in [OrientGeometry.axisX, OrientGeometry.axisY, OrientGeometry.axisZ] {
            let s = seen(37, -23, 11, axis)
            XCTAssertEqual(s.x * s.x + s.y * s.y + s.z * s.z, 1, accuracy: 1e-9)
        }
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
    private func action(_ code: UInt16, _ chars: String?, _ mods: NSEvent.ModifierFlags) -> KeyAction? {
        KeyMap.action(keyCode: code, characters: chars, modifiers: mods)
    }

    func testOptionArrowsTurnTheView() {
        XCTAssertEqual(action(KeyMap.left, nil, .option), .look(yaw: -1, pitch: 0))
        XCTAssertEqual(action(KeyMap.right, nil, .option), .look(yaw: 1, pitch: 0))
        XCTAssertEqual(action(KeyMap.up, nil, .option), .look(yaw: 0, pitch: 1))
        XCTAssertEqual(action(KeyMap.down, nil, .option), .look(yaw: 0, pitch: -1))
        XCTAssertNil(action(KeyMap.left, nil, .control), "control + arrows are Mission Control's")
    }

    func testCommandPlusMinusZoomAndRResets() {
        XCTAssertEqual(action(24, "=", .command), .zoomView(steps: 1))
        XCTAssertEqual(action(24, "+", [.command, .shift]), .zoomView(steps: 1))
        XCTAssertEqual(action(27, "-", .command), .zoomView(steps: -1))
        XCTAssertEqual(action(15, "r", []), .resetView)
        XCTAssertTrue(KeyAction.resetView.needs360 && KeyAction.zoomView(steps: 1).needs360)
        XCTAssertFalse(KeyAction.togglePause.needs360)
    }
}
