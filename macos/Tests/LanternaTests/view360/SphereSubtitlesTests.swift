import LanternaCore
import XCTest

@testable import Lanterna

/// The subtitles of a 360 video: when mpv's own are switched off and the window's take over.
@MainActor
final class SphereSubtitlesTests: XCTestCase {
    private var shown: [HostSubtitles?] = []

    func testASphereTakesOverTheSubtitlesAndALaterFlatFileGivesThemBack() {
        let subtitles = SphereSubtitles(player: { nil }, hasMedia: { true }, show: { [unowned self] in shown.append($0) })
        subtitles.sync(is360: false)
        XCTAssertFalse(subtitles.hidden)
        subtitles.sync(is360: true)
        XCTAssertTrue(subtitles.hidden)
        subtitles.sync(is360: true)
        XCTAssertTrue(subtitles.hidden)
        XCTAssertEqual(shown, [])
        subtitles.sync(is360: false)
        XCTAssertFalse(subtitles.hidden)
        XCTAssertEqual(shown, [nil], "the flat text is cleared when the video is no longer a sphere")
    }

    func testBothTracksArePlacedByTheCore() {
        let text = HostSubtitles(primary: "one\ntwo", secondary: "second", secondaryPosition: 82)
        let strip = Double(SubtitleLift.fullInset(pip: false))
        let rest = hostSubtitleLines(subtitles: text, height: 660, strip: strip, shown: 0)
        let up = hostSubtitleLines(subtitles: text, height: 660, strip: strip, shown: 1)
        XCTAssertEqual(rest.map(\.text), ["two", "one", "second"])
        XCTAssertEqual(up[0].top + up[0].height, 660 - strip, accuracy: 0.001)
        XCTAssertLessThan(up[0].top, rest[0].top)
        XCTAssertLessThan(rest[2].size, rest[0].size)
    }
}
