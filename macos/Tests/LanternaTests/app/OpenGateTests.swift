import XCTest
@testable import Lanterna

/// When the menus count a file as still loading.
final class OpenGateTests: XCTestCase {
    func testOpenThenLoaded() {
        var gate = OpenGate()
        XCTAssertFalse(gate.isLoading)
        gate.began()
        XCTAssertTrue(gate.isLoading)
        gate.settled()
        XCTAssertFalse(gate.isLoading)
    }

    func testTheLoadOfAnOlderFileDoesNotEndANewerRequest() {
        var gate = OpenGate()
        gate.began()   // A
        gate.began()   // B
        gate.settled() // A loaded
        XCTAssertTrue(gate.isLoading)
        gate.settled() // B loaded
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
        gate.settled()
        XCTAssertEqual(gate.pending, 0)
    }

    func testAnErrorWhileNothingIsBeingOpenedChangesNothing() {
        var gate = OpenGate()
        gate.settled()
        XCTAssertEqual(gate.pending, 0)
        gate.began()
        XCTAssertTrue(gate.isLoading)
    }
}
