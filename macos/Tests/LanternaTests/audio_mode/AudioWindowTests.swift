import LanternaCore
import MediaPlayer
import XCTest
@testable import Lanterna

final class AudioWindowTests: XCTestCase {
    // MARK: Layout

    func testCompactLayoutPutsTheCoverLeftAndTheTextRight() {
        let client = CGSize(width: 440, height: 160)
        let layout = AudioGeometry.layout(client: client, compact: true, hasDetails: true)
        XCTAssertEqual(layout.cover, CGRect(x: 0, y: 0, width: 128, height: 128))
        XCTAssertEqual(layout.bounds, CGRect(x: 16, y: 16, width: 408, height: 128))
        XCTAssertEqual(layout.title.minX, 144)
        XCTAssertEqual(layout.details?.minY, 32)
        XCTAssertFalse(layout.centered)
        // Without details the title moves down to the middle of the two lines.
        let single = AudioGeometry.layout(client: client, compact: true, hasDetails: false)
        XCTAssertNil(single.details)
        XCTAssertEqual(single.title.minY, 16)
    }

    func testBarSitsBesideTheCoverAndFitsAtTheMinimumWidth() {
        let bar = AudioGeometry.barFrame(client: CGSize(width: Theme.audioWindowDefaultW, height: 160))
        XCTAssertEqual(bar, CGRect(x: 160, y: 78, width: 484, height: 66))
        XCTAssertEqual(bar.maxY, 144, "the bar's bottom lines up with the cover's")
        let narrow = AudioGeometry.barWidth(client: CGSize(width: Theme.audioWindowMinW, height: 160))
        for (item, r) in BarLayout.frames(width: narrow, mode: .compact) {
            XCTAssertGreaterThanOrEqual(r.minX, 0, "\(item)")
            XCTAssertLessThanOrEqual(r.maxX, narrow, "\(item)")
            XCTAssertGreaterThanOrEqual(r.minY, 0, "\(item)")
            XCTAssertLessThanOrEqual(r.maxY, Theme.audioBarH, "\(item)")
        }
    }

    func testAudioBarHasOnlyTheAudioControls() {
        let width = AudioGeometry.barWidth(client: CGSize(width: Theme.audioWindowDefaultW, height: 160))
        let items = Set(BarLayout.frames(BarLayoutParams(width: width, mode: .compact, pipAllowed: false, volumeExpandT: 1)).keys)
        XCTAssertEqual(items, [.elapsed, .seek, .total, .previous, .playPause, .next, .mute, .volume])
    }

    func testFullscreenLayoutCentresALargeCoverAboveTheBar() {
        let client = CGSize(width: 1920, height: 1080)
        let layout = AudioGeometry.layout(client: client, compact: false, hasDetails: true)
        XCTAssertTrue(layout.centered)
        XCTAssertEqual(layout.cover.width, 432)
        XCTAssertEqual(layout.bounds.midX, 960, accuracy: 0.5)
        let bottom = client.height - Theme.barH - 2 * Theme.barMargin
        XCTAssertLessThanOrEqual(layout.bounds.maxY, bottom)
        XCTAssertLessThanOrEqual(layout.bounds.width, 560)
    }

    // MARK: Window size

    func testWidthIsClampedBetweenTheMinimumAndTheScreen() {
        XCTAssertEqual(AudioGeometry.width(requested: nil, screenWidth: 1440), 660)
        XCTAssertEqual(AudioGeometry.width(requested: 200, screenWidth: 1440), 432)
        XCTAssertEqual(AudioGeometry.width(requested: 900, screenWidth: 1440), 900)
        XCTAssertEqual(AudioGeometry.width(requested: 9000, screenWidth: 1440), 1440)
    }

    func testFrameKeepsTheTopLeftAndStaysOnScreen() {
        let area = NSRect(x: 0, y: 0, width: 1440, height: 900)
        let current = NSRect(x: 300, y: 200, width: 1000, height: 600)
        let frame = AudioGeometry.frame(current: current, titleBar: 28, requestedWidth: nil, area: area)
        XCTAssertEqual(frame.size, NSSize(width: 660, height: 188))
        XCTAssertEqual(frame.minX, 300)
        XCTAssertEqual(frame.maxY, 800, "the top edge stays")
        // Near the right edge it is pushed back in.
        let edge = AudioGeometry.frame(current: NSRect(x: 1300, y: 200, width: 100, height: 100), titleBar: 28, requestedWidth: 600, area: area)
        XCTAssertEqual(edge.maxX, 1440)
    }

    func testVideoFrameKeptWhenAudioStartsIsNeverTheZoomedOrFullscreenOne() {
        let current = NSRect(x: 0, y: 0, width: 1440, height: 900)
        let windowed = NSRect(x: 200, y: 100, width: 800, height: 450)
        let old = NSRect(x: 50, y: 50, width: 640, height: 360)
        func keep(full: Bool = false, zoomed: Bool = false, before: NSRect? = nil, unzoomed: NSRect? = nil, previous: NSRect? = nil) -> NSRect {
            AudioGeometry.videoFrameToKeep(
                current: current, beforeFullScreen: before, unzoomed: unzoomed, fullScreen: full, zoomed: zoomed, previous: previous)
        }
        XCTAssertEqual(keep(), current, "a plain window is kept as it is")
        XCTAssertEqual(keep(full: true, before: windowed), windowed)
        XCTAssertEqual(keep(zoomed: true, unzoomed: windowed, previous: old), windowed, "the pre-zoom frame, not the old one")
        XCTAssertEqual(keep(zoomed: true, previous: old), old)
        XCTAssertEqual(keep(full: true, previous: old), old)
        XCTAssertEqual(keep(zoomed: true), current, "nothing known: the best there is")
    }

    func testOnlyARealChoiceOfWidthIsRemembered() {
        XCTAssertEqual(AudioGeometry.widthToRemember(layoutWidth: 512.4, fullScreen: false, zoomed: false), 512)
        XCTAssertNil(AudioGeometry.widthToRemember(layoutWidth: 1440, fullScreen: true, zoomed: false))
        XCTAssertNil(AudioGeometry.widthToRemember(layoutWidth: 1440, fullScreen: false, zoomed: true))
        XCTAssertNil(AudioGeometry.widthToRemember(layoutWidth: 100, fullScreen: false, zoomed: false))
    }

    func testWidthFileRoundTripsThroughTheCore() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-audio-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        XCTAssertNil(AudioWidthStore.load(from: dir))
        try "100".write(to: dir.appendingPathComponent("audio-width"), atomically: true, encoding: .utf8)
        XCTAssertEqual(AudioWidthStore.load(from: dir), Theme.audioWindowMinW, "raised to the minimum")
        try AudioWidthStore.save(512, to: dir)
        XCTAssertEqual(AudioWidthStore.load(from: dir), 512)
        try AudioWidthStore.save(600, to: dir)
        XCTAssertEqual(AudioWidthStore.load(from: dir), 600)
        try "abc".write(to: dir.appendingPathComponent("audio-width"), atomically: true, encoding: .utf8)
        XCTAssertNil(AudioWidthStore.load(from: dir))
    }

    // MARK: Text, controls, Now Playing

    func testDetailsAndWindowTitle() {
        XCTAssertEqual(Strings.audioDetails(artist: "Lei", album: "Disco"), "Lei · Disco")
        XCTAssertEqual(Strings.audioDetails(artist: "Lei", album: nil), "Lei")
        XCTAssertEqual(Strings.audioDetails(artist: " ", album: "Disco"), "Disco")
        XCTAssertEqual(Strings.audioDetails(artist: nil, album: nil), "")
        XCTAssertEqual(Strings.audioWindowTitle(title: "Brano", artist: "Lei"), "Brano – Lei")
        XCTAssertEqual(Strings.audioWindowTitle(title: "Brano", artist: " "), "Brano")
    }

    func testControlsNeverHideForAudio() {
        var s = AutoHide.Situation(controlsVisible: true, hasMedia: true, idle: 60)
        XCTAssertEqual(AutoHide.decide(s), .hide)
        s.autoHide = mediaProfile(kind: .audio, duration: 0, image: nil).autoHide
        XCTAssertEqual(AutoHide.decide(s), .stay)
    }

    func testNowPlayingReportsMusicWithArtistAndAlbum() {
        let song = MediaSnapshot(
            hasMedia: true, title: "Brano", artist: "Lei", album: "Disco", duration: 200,
            profile: mediaProfile(kind: .audio, duration: 200, image: nil))
        let info = NowPlayingModel.info(for: song)
        XCTAssertEqual(info?[MPNowPlayingInfoPropertyMediaType] as? UInt, MPNowPlayingInfoMediaType.audio.rawValue)
        XCTAssertEqual(info?[MPMediaItemPropertyArtist] as? String, "Lei")
        XCTAssertEqual(info?[MPMediaItemPropertyAlbumTitle] as? String, "Disco")
        let film = NowPlayingModel.info(for: MediaSnapshot(hasMedia: true, title: "Film"))
        XCTAssertEqual(film?[MPNowPlayingInfoPropertyMediaType] as? UInt, MPNowPlayingInfoMediaType.video.rawValue)
        XCTAssertNil(film?[MPMediaItemPropertyArtist])
    }
}
