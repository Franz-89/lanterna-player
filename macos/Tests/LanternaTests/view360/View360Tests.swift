import XCTest
import LanternaCore
@testable import Lanterna

/// The look motion and maths are the core's (tested there); these check what the bridge hands to Swift.
final class LookBridgeTests: XCTestCase {
    func testTheCompassNumbers() {
        XCTAssertEqual(lookHeadingDegrees(yaw: -90), 270)
        XCTAssertEqual(lookFovDegrees(fov: 500), 120)
    }

    func testTheConstantsAreTheCores() {
        let c = lookConstants()
        XCTAssertEqual(c.keyStepDeg, 15)
        XCTAssertEqual(c.zoomStep, 1.1)
    }
}

final class OrientGeometryTests: XCTestCase {
    func testThePlanStartsWithTheGlowAndEndsWithTheCentreDot() {
        let plan = orientPlan(yaw: 37, pitch: -23, roll: 11, diameter: 64, hot: false)
        guard case .glow = plan.first else { return XCTFail("the first shape is the glow") }
        guard case .disc(_, _, _, .text, _) = plan.last else { return XCTFail("the last shape is the centre dot") }
        let letters = plan.filter { shape in
            if case .letter = shape { return true }
            return false
        }
        XCTAssertEqual(letters.count, 1, "one front letter")
    }

    func testTheHoverDiscComesFirstOnlyWhenHot() {
        let cold = orientPlan(yaw: 0, pitch: 0, roll: 0, diameter: 64, hot: false)
        let hot = orientPlan(yaw: 0, pitch: 0, roll: 0, diameter: 64, hot: true)
        XCTAssertEqual(hot.count, cold.count + 1)
        guard case .disc(_, _, _, .hoverBg, _) = hot.first else { return XCTFail("the hover disc comes first") }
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
