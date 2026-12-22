import Foundation
import LanternaCore
import XCTest
@testable import Lanterna

/// The recent list as the app writes it: pictures leave no entry, and the video that was open before a picture keeps
/// its last position.
final class RecentTrackerTests: XCTestCase {
    private var dir: URL!

    override func setUpWithError() throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("recent-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: dir) }

    private func file(_ name: String) throws -> String {
        let url = dir.appendingPathComponent(name)
        try Data([0]).write(to: url)
        return url.path
    }

    private func info(_ path: String, kind: MediaKind, duration: Double) -> MediaInfo {
        MediaInfo(
            path: path, duration: duration, title: nil, kind: kind, artist: nil, album: nil, videoWidth: 64, videoHeight: 48,
            tracks: [], chapters: [], resumePosition: nil, projection: Look360Defaults.flat, insta360MissingTwin: false,
            insta360MissingLens: false, insta360Preview: false, videoRotation: 0)
    }

    private func state(_ path: String, position: Double, duration: Double) -> PlaybackState {
        PlaybackState(
            path: path, position: position, duration: duration, paused: false, volume: 100, muted: false, speed: 1,
            audioPassthrough: false, addressSeekable: false, addressPreview: false, audioTrack: nil, subtitleTrack: nil,
            secondarySubtitleTrack: nil, eofReached: false, buffering: false, buffered: 0)
    }

    private func saved() -> [RecentEntry] { RecentHistory(dataDir: dir.path).entries() }

    private func waitUntil(_ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(5)
        while !done(), Date() < deadline { RunLoop.current.run(until: Date().addingTimeInterval(0.05)) }
    }

    func testAPictureLeavesNoEntry() throws {
        let tracker = RecentTracker(dataDir: dir.path)
        tracker.fileLoaded(info(try file("photo.jpg"), kind: .image, duration: 0))
        RunLoop.current.run(until: Date().addingTimeInterval(1.5))
        tracker.finish(with: nil)
        XCTAssertTrue(saved().isEmpty)
    }

    func testAPictureAfterAVideoStillSavesTheVideosLastPosition() throws {
        let video = try file("clip.mp4")
        let tracker = RecentTracker(dataDir: dir.path)
        tracker.fileLoaded(info(video, kind: .video, duration: 100))
        tracker.stateChanged(state(video, position: 42, duration: 100))
        tracker.fileLoaded(info(try file("photo.jpg"), kind: .image, duration: 0))
        waitUntil { !saved().isEmpty }
        let entries = saved()
        XCTAssertEqual(entries.count, 1)
        XCTAssertEqual(URL(fileURLWithPath: entries[0].path).lastPathComponent, "clip.mp4")
        XCTAssertEqual(entries[0].position, 42)
        tracker.finish(with: nil)
        XCTAssertEqual(saved().count, 1, "the picture added nothing")
    }

    func testClearForgetsTheOpenFileToo() throws {
        let video = try file("clip.mp4")
        let tracker = RecentTracker(dataDir: dir.path)
        tracker.fileLoaded(info(video, kind: .video, duration: 100))
        tracker.clear()
        tracker.finish(with: nil)
        RunLoop.current.run(until: Date().addingTimeInterval(1.5))
        XCTAssertTrue(saved().isEmpty)
    }
}
