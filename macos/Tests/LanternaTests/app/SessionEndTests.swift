import XCTest
@testable import Lanterna

final class SessionEndTests: XCTestCase {
    func testHandledSignalsAreTheEndingOnes() {
        XCTAssertEqual(Set(SessionEnd.signals), [SIGTERM, SIGHUP, SIGINT])
    }

    func testExitStatusFollowsTheShellConvention() {
        XCTAssertEqual(SessionEnd.exitStatus(signal: SIGTERM), 143)
        XCTAssertEqual(SessionEnd.exitStatus(signal: SIGINT), 130)
    }
}
