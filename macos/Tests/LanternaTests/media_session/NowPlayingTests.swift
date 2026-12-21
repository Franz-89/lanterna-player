import MediaPlayer
import XCTest
@testable import Lanterna

final class NowPlayingTests: XCTestCase {
    private func playing(position: Double = 10) -> MediaSnapshot {
        MediaSnapshot(hasMedia: true, title: "Film", duration: 100, position: position, paused: false,
            ended: false, speed: 1, hasPrevious: true, hasNext: true)
    }

    func testAnAddressGetsAPictureOnlyWhenThePlayerAllowsPreviews() {
        XCTAssertTrue(NowPlayingModel.wantsArtwork(path: "/v/a.mp4", previewAllowed: false))
        XCTAssertFalse(NowPlayingModel.wantsArtwork(path: "https://example.test/a.mp4", previewAllowed: false))
        XCTAssertTrue(NowPlayingModel.wantsArtwork(path: "https://example.test/a.mp4", previewAllowed: true))
    }

    func testTitleFallsBackToFileName() {
        XCTAssertEqual(MediaSnapshot.title(mediaTitle: "Name", path: "/a/b.mp4"), "Name")
        XCTAssertEqual(MediaSnapshot.title(mediaTitle: "", path: "/a/b.mp4"), "b.mp4")
        XCTAssertEqual(MediaSnapshot.title(mediaTitle: nil, path: "/a/b.mp4"), "b.mp4")
    }

    func testInfoForPlayingState() throws {
        let info = try XCTUnwrap(NowPlayingModel.info(for: playing()))
        XCTAssertEqual(info[MPMediaItemPropertyTitle] as? String, "Film")
        XCTAssertEqual(info[MPMediaItemPropertyPlaybackDuration] as? Double, 100)
        XCTAssertEqual(info[MPNowPlayingInfoPropertyElapsedPlaybackTime] as? Double, 10)
        XCTAssertEqual(info[MPNowPlayingInfoPropertyPlaybackRate] as? Double, 1)
    }

    func testPausedAndEndedHaveRateZero() throws {
        var s = playing()
        s.paused = true
        XCTAssertEqual(NowPlayingModel.info(for: s)?[MPNowPlayingInfoPropertyPlaybackRate] as? Double, 0)
        s.paused = false
        s.ended = true
        XCTAssertEqual(NowPlayingModel.info(for: s)?[MPNowPlayingInfoPropertyPlaybackRate] as? Double, 0)
    }

    func testRateFollowsSpeed() {
        var s = playing()
        s.speed = 1.5
        XCTAssertEqual(NowPlayingModel.info(for: s)?[MPNowPlayingInfoPropertyPlaybackRate] as? Double, 1.5)
    }

    func testNoMediaNoInfo() {
        XCTAssertNil(NowPlayingModel.info(for: MediaSnapshot()))
    }

    func testUnknownDurationIsOmitted() {
        var s = playing()
        s.duration = 0
        XCTAssertNil(NowPlayingModel.info(for: s)?[MPMediaItemPropertyPlaybackDuration])
    }

    func testTimelineDue() {
        let t0 = Date(timeIntervalSince1970: 1000)
        let sent = NowPlayingModel.Sent(at: t0, position: 10, playing: true, speed: 1)
        // First send.
        XCTAssertTrue(NowPlayingModel.timelineDue(last: nil, now: t0, state: playing()))
        // Normal progress: not due.
        XCTAssertFalse(NowPlayingModel.timelineDue(last: sent, now: t0 + 2, state: playing(position: 12)))
        // A jump: due.
        XCTAssertTrue(NowPlayingModel.timelineDue(last: sent, now: t0 + 2, state: playing(position: 60)))
        // Pause: due.
        var paused = playing(position: 12)
        paused.paused = true
        XCTAssertTrue(NowPlayingModel.timelineDue(last: sent, now: t0 + 2, state: paused))
        // Heartbeat.
        XCTAssertTrue(NowPlayingModel.timelineDue(last: sent, now: t0 + 6, state: playing(position: 16)))
        // Nothing playing: never.
        XCTAssertFalse(NowPlayingModel.timelineDue(last: sent, now: t0, state: MediaSnapshot()))
    }

    func testSkipTargetStaysInsideFile() {
        XCTAssertEqual(NowPlayingModel.skipTarget(from: 5, by: -10, duration: 100), 0)
        XCTAssertEqual(NowPlayingModel.skipTarget(from: 95, by: 10, duration: 100), 100)
        XCTAssertEqual(NowPlayingModel.skipTarget(from: 30, by: 10, duration: 100), 40)
    }

    func testArtworkAtTenPercent() {
        XCTAssertEqual(NowPlayingModel.artworkSeconds(duration: 200), 20)
        XCTAssertNil(NowPlayingModel.artworkSeconds(duration: 0))
    }

    func testDockMenuEmptyWithoutFile() {
        XCTAssertTrue(DockMenuModel.items(for: MediaSnapshot()).isEmpty)
    }

    func testDockMenuWhilePlaying() {
        let items = DockMenuModel.items(for: playing())
        XCTAssertEqual(items.map(\.title), ["Film", "Pausa", "File successivo", "File precedente"])
        XCTAssertEqual(items.map(\.enabled), [false, true, true, true])
        XCTAssertNil(items[0].action)
    }

    func testDockMenuWhilePausedAtEdges() {
        var s = playing()
        s.paused = true
        s.hasPrevious = false
        s.hasNext = false
        let items = DockMenuModel.items(for: s)
        XCTAssertEqual(items[1].title, "Riproduci")
        XCTAssertEqual(items.map(\.enabled), [false, true, false, false])
    }
}
