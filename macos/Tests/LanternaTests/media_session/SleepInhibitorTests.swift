import LanternaCore
import MediaPlayer
import XCTest
@testable import Lanterna

final class SleepInhibitorTests: XCTestCase {
    private func video() -> MediaSnapshot {
        MediaSnapshot(hasMedia: true, title: "Film", duration: 100, position: 1, paused: false, ended: false)
    }

    func testPlayingVideoHoldsDisplayAndSystem() {
        XCTAssertEqual(SleepInhibitor.hold(for: video()), .displayAndSystem)
        let options = SleepInhibitor.options(for: .displayAndSystem)
        XCTAssertEqual(options?.contains(.idleDisplaySleepDisabled), true)
        XCTAssertEqual(options?.contains(.idleSystemSleepDisabled), true)
    }

    func testPlayingAudioHoldsOnlyTheSystem() {
        var s = video()
        s.isAudio = true
        s.profile = mediaProfile(kind: .audio, duration: 100, image: nil)
        XCTAssertEqual(SleepInhibitor.hold(for: s), .system)
        let options = SleepInhibitor.options(for: .system)
        XCTAssertEqual(options?.contains(.idleSystemSleepDisabled), true)
        XCTAssertEqual(options?.contains(.idleDisplaySleepDisabled), false)
        s.paused = true
        XCTAssertEqual(SleepInhibitor.hold(for: s), .none)
    }

    func testPausedEndedAndClosedDoNotHold() {
        var s = video()
        s.paused = true
        XCTAssertEqual(SleepInhibitor.hold(for: s), .none)
        s = video()
        s.ended = true
        XCTAssertEqual(SleepInhibitor.hold(for: s), .none)
        XCTAssertEqual(SleepInhibitor.hold(for: MediaSnapshot()), .none)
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
        var audio = video()
        audio.isAudio = true
        audio.profile = mediaProfile(kind: .audio, duration: 100, image: nil)
        inhibitor.update(audio)
        XCTAssertEqual(inhibitor.current, .system)
        inhibitor.update(video())
        XCTAssertEqual(inhibitor.current, .displayAndSystem)
        inhibitor.release()
        XCTAssertFalse(inhibitor.isHolding)
    }

    private func picture() -> MediaSnapshot {
        MediaSnapshot(
            hasMedia: true, title: "Photo", paused: false, ended: false,
            profile: mediaProfile(kind: .image, duration: 0, image: nil), slideshow: false)
    }

    func testAStillPictureLetsTheMacSleepButARunningSlideshowKeepsItAwake() {
        var s = picture()
        XCTAssertEqual(SleepInhibitor.hold(for: s), .none)
        s.slideshow = true
        XCTAssertEqual(SleepInhibitor.hold(for: s), .displayAndSystem)
        s.slideshow = false
        XCTAssertEqual(SleepInhibitor.hold(for: s), .none)
    }

    func testTheNowPlayingEntryOfAStillHasNoTimeAndTheDockHasNoPlayPause() {
        let info = NowPlayingModel.info(for: picture())
        XCTAssertNotNil(info?[MPMediaItemPropertyTitle])
        XCTAssertNil(info?[MPNowPlayingInfoPropertyElapsedPlaybackTime])
        XCTAssertNil(info?[MPNowPlayingInfoPropertyPlaybackRate])
        XCTAssertNil(info?[MPMediaItemPropertyPlaybackDuration])
        XCTAssertFalse(DockMenuModel.items(for: picture()).contains { $0.action == .togglePause })
        XCTAssertTrue(DockMenuModel.items(for: video()).contains { $0.action == .togglePause })
    }
}
