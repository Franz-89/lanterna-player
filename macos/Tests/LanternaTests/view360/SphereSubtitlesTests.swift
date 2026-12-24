import AppKit
import XCTest

@testable import Lanterna

/// The subtitles of a 360 video: when mpv's own are switched off and the host's take over, and where the flat text goes.
@MainActor
final class SphereSubtitlesTests: XCTestCase {
    private var shown: [String] = []

    private func make() -> SphereSubtitles {
        SphereSubtitles(player: { nil }, hasMedia: { true }, show: { [unowned self] in shown.append($0) })
    }

    func testASphereTakesOverTheSubtitlesAndALaterFlatFileGivesThemBack() {
        let subtitles = make()
        subtitles.sync(is360: false)
        XCTAssertFalse(subtitles.hidden)
        subtitles.sync(is360: true)
        XCTAssertTrue(subtitles.hidden)
        subtitles.sync(is360: true, force: true)
        XCTAssertTrue(subtitles.hidden, "a new 360 file switches mpv's subtitles off again")
        XCTAssertEqual(shown, [])
        subtitles.sync(is360: false)
        XCTAssertFalse(subtitles.hidden)
        XCTAssertEqual(shown, [""], "the flat text is cleared when the video is no longer a sphere")
    }

    func testTheTextRisesWithTheBarAndLinesWithoutTextAreLeftOut() {
        let height: CGFloat = 660
        let rest = SphereSubtitleView.bottom(height: height, progress: 0, pip: false)
        let up = SphereSubtitleView.bottom(height: height, progress: 1, pip: false)
        XCTAssertEqual(rest, height - height * 0.05, accuracy: 0.001)
        XCTAssertEqual(up, height - SubtitleLift.fullInset(pip: false), accuracy: 0.001)
        XCTAssertLessThan(up, rest)
        XCTAssertEqual(SphereSubtitleView.fontSize(height: 100), 16)
        XCTAssertEqual(SphereSubtitleView.fontSize(height: 2000), 42)
        XCTAssertEqual(SphereSubtitleView.lines("one\n \ntwo\r\n"), ["one", "two"])
    }
}
