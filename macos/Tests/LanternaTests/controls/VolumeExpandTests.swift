import XCTest
@testable import Lanterna

final class VolumeExpandTests: XCTestCase {
    func testLeavingTheSpeakerAtZeroWidthCancelsThePendingExpansion() {
        let (hovered, step) = VolumeExpand.decide(state: .init(), wanted: true, controlsVisible: true, t: 0)
        XCTAssertEqual(hovered, .init(wanted: true, collapseArmed: false))
        XCTAssertEqual(step, .startExpand)
        XCTAssertTrue(VolumeExpand.isOpen(state: hovered, t: 0))

        // Leaving before the first animation tick arms no timer and frees the auto-hide.
        let (left, leftStep) = VolumeExpand.decide(state: hovered, wanted: false, controlsVisible: true, t: 0)
        XCTAssertEqual(left, .init(wanted: false, collapseArmed: false))
        XCTAssertEqual(leftStep, .cancelPendingExpand)
        XCTAssertFalse(VolumeExpand.isOpen(state: left, t: 0))
    }

    func testLeavingAfterExpansionArmsTheCollapseAndHidingTheControlsCollapsesNow() {
        let expanded = VolumeExpand.State(wanted: true, collapseArmed: false)
        let (armed, step) = VolumeExpand.decide(state: expanded, wanted: false, controlsVisible: true, t: 0.4)
        XCTAssertEqual(armed, .init(wanted: false, collapseArmed: true))
        XCTAssertEqual(step, .armCollapseTimer)
        XCTAssertTrue(VolumeExpand.isOpen(state: armed, t: 0.4))

        // Coming back cancels the timer and resumes the expansion.
        let (reentered, reStep) = VolumeExpand.decide(state: armed, wanted: true, controlsVisible: true, t: 0.4)
        XCTAssertEqual(reentered, .init(wanted: true, collapseArmed: false))
        XCTAssertEqual(reStep, .startExpand)

        // Hiding the controls while open collapses at once, without a delay timer.
        let (hidden, hideStep) = VolumeExpand.decide(state: reentered, wanted: false, controlsVisible: false, t: 1)
        XCTAssertEqual(hidden, .init(wanted: false, collapseArmed: false))
        XCTAssertEqual(hideStep, .collapseNow)
    }

    func testNothingHappensWhileStillWantedOrWhileTheTimerRuns() {
        let wanted = VolumeExpand.State(wanted: true, collapseArmed: false)
        XCTAssertEqual(VolumeExpand.decide(state: wanted, wanted: true, controlsVisible: true, t: 1).1, .none)
        let armed = VolumeExpand.State(wanted: false, collapseArmed: true)
        let (state, step) = VolumeExpand.decide(state: armed, wanted: false, controlsVisible: true, t: 1)
        XCTAssertEqual(state, armed)
        XCTAssertEqual(step, .none)
        XCTAssertEqual(VolumeExpand.decide(state: .init(), wanted: false, controlsVisible: true, t: 0).1, .none)
        XCTAssertEqual(VolumeExpand.decide(state: .init(), wanted: false, controlsVisible: false, t: 1).1, .none)
    }

    func testIsOpenWhileAnythingKeepsIt() {
        XCTAssertFalse(VolumeExpand.isOpen(state: .init(), t: 0))
        XCTAssertTrue(VolumeExpand.isOpen(state: .init(), t: 0.1))
        XCTAssertTrue(VolumeExpand.isOpen(state: .init(wanted: true), t: 0))
        XCTAssertTrue(VolumeExpand.isOpen(state: .init(collapseArmed: true), t: 0))
    }
}
