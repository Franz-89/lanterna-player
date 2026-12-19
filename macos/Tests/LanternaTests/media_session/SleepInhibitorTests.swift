import XCTest
@testable import Lanterna

final class SleepInhibitorTests: XCTestCase {
    private func video() -> MediaSnapshot {
        MediaSnapshot(hasMedia: true, title: "Film", duration: 100, position: 1, paused: false, ended: false)
    }

    func testPlayingVideoHoldsTheDisplay() {
        XCTAssertTrue(SleepInhibitor.wantsDisplayAwake(video()))
    }

    func testPausedEndedClosedAndAudioDoNotHold() {
        var s = video()
        s.paused = true
        XCTAssertFalse(SleepInhibitor.wantsDisplayAwake(s))
        s = video()
        s.ended = true
        XCTAssertFalse(SleepInhibitor.wantsDisplayAwake(s))
        s = video()
        s.isAudio = true
        XCTAssertFalse(SleepInhibitor.wantsDisplayAwake(s))
        XCTAssertFalse(SleepInhibitor.wantsDisplayAwake(MediaSnapshot()))
    }

    func testHoldFollowsTheSnapshot() {
        let inhibitor = SleepInhibitor()
        inhibitor.update(video())
        XCTAssertTrue(inhibitor.isHolding)
        inhibitor.update(video())
        XCTAssertTrue(inhibitor.isHolding)
        var paused = video()
        paused.paused = true
        inhibitor.update(paused)
        XCTAssertFalse(inhibitor.isHolding)
        inhibitor.update(video())
        inhibitor.update(MediaSnapshot())
        XCTAssertFalse(inhibitor.isHolding)
    }
}
