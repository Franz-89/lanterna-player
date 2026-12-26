import XCTest
@testable import Lanterna

/// When the menus count a file as still loading.
final class OpenGateTests: XCTestCase {
    func testOpenThenLoaded() {
        var gate = OpenGate()
        XCTAssertFalse(gate.isLoading)
        gate.began()
        XCTAssertTrue(gate.isLoading)
        gate.loaded()
        XCTAssertFalse(gate.isLoading)
    }

    func testAnOpenReplacedBeforeItsFileLoadedDoesNotKeepTheMenusGrey() {
        var gate = OpenGate()
        gate.began()  // A, replaced: it never reports
        gate.began()  // B
        gate.loaded() // B
        XCTAssertFalse(gate.isLoading)
    }

    func testARefusedOpenDoesNotEndANewerRequest() {
        var gate = OpenGate()
        gate.began()
        gate.began()
        gate.settled()
        XCTAssertTrue(gate.isLoading)
        gate.loaded()
        XCTAssertFalse(gate.isLoading)
    }

    func testARefusedOpenEndsItsOwnRequest() {
        var gate = OpenGate()
        gate.began()
        gate.settled()
        XCTAssertFalse(gate.isLoading)
    }

    func testAFolderOrAnyOtherPathNeedsNoMatch() {
        // The report carries no path: a folder, an AVCHD folder, a symlink or an Insta360 preview settles like a file.
        var gate = OpenGate()
        gate.began()
        gate.loaded()
        XCTAssertEqual(gate.pending, 0)
    }

    func testAnErrorWhileNothingIsBeingOpenedChangesNothing() {
        var gate = OpenGate()
        gate.settled()
        XCTAssertEqual(gate.pending, 0)
        gate.began()
        XCTAssertTrue(gate.isLoading)
    }

    func testAFailureInThePlayerEndsTheRequestsItMadeThePlayerDrop() {
        var gate = OpenGate()
        gate.began()  // A, a Blender file being converted: the player gives it up for B and it never reports
        gate.sent()
        gate.began()  // B, which the player cannot open
        gate.sent()
        gate.refusedByPlayer()
        XCTAssertFalse(gate.isLoading)
    }

    func testAFailureInThePlayerKeepsARequestStillOnItsWay() {
        var gate = OpenGate()
        gate.began()
        gate.sent()
        gate.began()  // not handed to the player yet
        gate.refusedByPlayer()
        XCTAssertTrue(gate.isLoading)
    }

    func testARefusalBeforeThePlayerKeepsTheFirstRequestGoing() {
        var gate = OpenGate()
        gate.began()  // A, converting
        gate.sent()
        gate.began()  // B, a folder
        gate.sent()
        gate.settled()
        XCTAssertTrue(gate.isLoading)
    }
}
