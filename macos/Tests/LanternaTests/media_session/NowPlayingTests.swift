import LanternaCore
import MediaPlayer
import XCTest
@testable import Lanterna

final class NowPlayingTests: XCTestCase {
    private func playing(position: Double = 10) -> MediaSnapshot {
        MediaSnapshot(hasMedia: true, title: "Film", duration: 100, position: position, paused: false,
            ended: false, speed: 1, hasPrevious: true, hasNext: true)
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

    func testArtistAndAlbumAreCleanedByTheSharedRule() {
        XCTAssertEqual(nowPlayingTag(tag: "  Lei "), "Lei")
        XCTAssertNil(nowPlayingTag(tag: "   "))
        XCTAssertNil(nowPlayingTag(tag: nil))
    }

    func testStatusAndButtonsComeFromTheSharedRule() {
        var s = playing()
        XCTAssertEqual(s.controls.status, .playing)
        XCTAssertTrue(s.controls.canPlay && s.controls.canSeek && s.controls.canNext && s.controls.canPrevious)
        s.ended = true
        XCTAssertEqual(s.controls.status, .paused)
        s.profile = mediaProfile(kind: .image, duration: 0, image: nil)
        XCTAssertFalse(s.controls.canPlay)
        XCTAssertFalse(s.controls.canSeek)
        XCTAssertEqual(MediaSnapshot().controls.status, .stopped)
    }

    func testTheTimelineIsDueOnceThenOnlyWhenSomethingChanges() {
        let timeline = NowPlayingTimeline()
        XCTAssertTrue(timeline.due(facts: playing().facts))
        XCTAssertFalse(timeline.due(facts: playing().facts))
        var paused = playing()
        paused.paused = true
        XCTAssertTrue(timeline.due(facts: paused.facts))
        timeline.reset()
        XCTAssertTrue(timeline.due(facts: paused.facts))
        XCTAssertFalse(timeline.due(facts: MediaSnapshot().facts))
    }

    func testAFrameIsAskedForAVideoAndAnAddressWaitsForPreviews() {
        let video = mediaProfile(kind: .video, duration: 200, image: nil)
        XCTAssertEqual(nowPlayingArt(profile: video, duration: 200, hasPictureSize: true, isAddress: false, previewAllowed: false), .frame(secs: 20))
        XCTAssertNil(nowPlayingArt(profile: video, duration: 200, hasPictureSize: true, isAddress: true, previewAllowed: false))
        XCTAssertNotNil(nowPlayingArt(profile: video, duration: 200, hasPictureSize: true, isAddress: true, previewAllowed: true))
        let audio = mediaProfile(kind: .audio, duration: 200, image: nil)
        XCTAssertEqual(nowPlayingArt(profile: audio, duration: 200, hasPictureSize: false, isAddress: false, previewAllowed: false), .cover)
    }

    func testNoMediaNoInfo() {
        XCTAssertNil(NowPlayingModel.info(for: MediaSnapshot()))
    }

    func testUnknownDurationIsOmitted() {
        var s = playing()
        s.duration = 0
        XCTAssertNil(NowPlayingModel.info(for: s)?[MPMediaItemPropertyPlaybackDuration])
    }

    func testSkipTargetStaysInsideFile() {
        XCTAssertEqual(NowPlayingModel.skipTarget(from: 5, by: -10, duration: 100), 0)
        XCTAssertEqual(NowPlayingModel.skipTarget(from: 95, by: 10, duration: 100), 100)
        XCTAssertEqual(NowPlayingModel.skipTarget(from: 30, by: 10, duration: 100), 40)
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
