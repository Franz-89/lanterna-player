import LanternaCore
import XCTest
@testable import Lanterna

final class ChapterTextTests: XCTestCase {
    override func setUp() { Strings.setLanguage(.it) }

    /// The generic-title rule of the core (empty, a timestamp, "Chapter 02"), without the FFI.
    private let isGeneric: ChapterText.GenericCheck = { title in
        title.isEmpty || title.hasPrefix("Chapter ") || title.first?.isNumber == true && title.contains(":")
    }

    private var chapters: [Chapter] {
        [Chapter(title: "  Prologo  ", start: 0), Chapter(title: "Chapter 02", start: 30),
         Chapter(title: "00:01:00", start: 60), Chapter(title: "", start: 90), Chapter(title: "Epilogo", start: 120)]
    }

    func testTooltipSelectsMeaningfulGenericOrNoChapter() {
        XCTAssertNil(ChapterText.tooltipText(at: 42, chapters: [], isGeneric: isGeneric))
        XCTAssertEqual(ChapterText.tooltipText(at: 10, chapters: chapters, isGeneric: isGeneric), "Prologo")
        XCTAssertEqual(ChapterText.tooltipText(at: 45, chapters: chapters, isGeneric: isGeneric), "Capitolo 2")
        XCTAssertEqual(ChapterText.tooltipText(at: 75, chapters: chapters, isGeneric: isGeneric), "Capitolo 3")
        XCTAssertEqual(ChapterText.tooltipText(at: 95, chapters: chapters, isGeneric: isGeneric), "Capitolo 4")
        XCTAssertEqual(ChapterText.tooltipText(at: 125, chapters: chapters, isGeneric: isGeneric), "Epilogo")
    }

    func testNoChapterBeforeTheFirstOne() {
        let late = [Chapter(title: "Uno", start: 5)]
        XCTAssertNil(ChapterText.tooltipText(at: 1, chapters: late, isGeneric: isGeneric))
        XCTAssertNil(ChapterText.index(at: 1, starts: [5]))
        XCTAssertEqual(ChapterText.index(at: 5, starts: [5]), 0)
        XCTAssertEqual(ChapterText.index(at: 4.9995, starts: [5]), 0, "a start counts a millisecond early")
    }

    func testOsdTextNamesTheChapterOnlyWhenTheTitleSaysSomething() {
        XCTAssertEqual(ChapterText.osdText(index: 0, title: "Intro", isGeneric: isGeneric), "Capitolo 1: Intro")
        XCTAssertEqual(ChapterText.osdText(index: 1, title: "  Finale ", isGeneric: isGeneric), "Capitolo 2: Finale")
        XCTAssertEqual(ChapterText.osdText(index: 2, title: "Chapter 03", isGeneric: isGeneric), "Capitolo 3")
        XCTAssertEqual(ChapterText.osdText(index: 3, title: "", isGeneric: isGeneric), "Capitolo 4")
        Strings.setLanguage(.de)
        XCTAssertEqual(ChapterText.osdText(index: 0, title: "Intro", isGeneric: isGeneric), "Kapitel 1: Intro")
    }

    func testTheCurrentChapterFollowsTheWindowsAndLinuxRule() {
        XCTAssertNil(ChapterText.playing(at: 3, starts: []))
        XCTAssertEqual(ChapterText.playing(at: 1, starts: [5, 30]), 0, "before the first chapter starts counts as the first")
        XCTAssertEqual(ChapterText.playing(at: 29.96, starts: [5, 30]), 1, "a hair early is already inside")
        XCTAssertEqual(ChapterText.playing(at: 29.9, starts: [5, 30]), 0)
    }

    func testJumpTargets() {
        let starts = [0.0, 30, 60]
        XCTAssertNil(ChapterText.jumpTarget(starts: [], position: 10, forward: true))
        XCTAssertNil(ChapterText.jumpTarget(starts: [], position: 10, forward: false))
        XCTAssertEqual(ChapterText.jumpTarget(starts: starts, position: 10, forward: true), 1)
        XCTAssertEqual(ChapterText.jumpTarget(starts: starts, position: 45, forward: true), 2)
        XCTAssertNil(ChapterText.jumpTarget(starts: starts, position: 70, forward: true), "after the last chapter")
        // More than 3 s into a chapter, going back restarts it; sooner goes to the previous one.
        XCTAssertEqual(ChapterText.jumpTarget(starts: starts, position: 45, forward: false), 1)
        XCTAssertEqual(ChapterText.jumpTarget(starts: starts, position: 31, forward: false), 0)
        XCTAssertEqual(ChapterText.jumpTarget(starts: starts, position: 2, forward: false), 0)
        XCTAssertEqual(ChapterText.jumpTarget(starts: starts, position: 0, forward: false), 0)
    }
}
