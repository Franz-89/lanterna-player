import XCTest
@testable import Lanterna

final class BarLayoutTests: XCTestCase {
    func testWidthIsMarginedAndCapped() {
        XCTAssertEqual(BarLayout.barWidth(clientWidth: 2000), 960)
        XCTAssertEqual(BarLayout.barWidth(clientWidth: 500), 468)
        XCTAssertEqual(BarLayout.barWidth(clientWidth: 10), 0)
    }

    func testControlsFitAndDoNotOverlap() {
        for width in [960.0, 800, 640, 639, 560, 448, 431, 320, 307, 176] as [CGFloat] {
            let frames = BarLayout.frames(width: width)
            let others = frames.filter { $0.key != .seek }.sorted { $0.value.minX < $1.value.minX }
            var previousRight: CGFloat = 0
            for (item, rect) in others {
                XCTAssertGreaterThanOrEqual(rect.minX, previousRight - 0.01, "\(item) overlaps at \(width)")
                XCTAssertLessThanOrEqual(rect.maxX, width + 0.01, "\(item) leaves the bar at \(width)")
                previousRight = rect.maxX
            }
            let seek = frames[.seek]!
            XCTAssertGreaterThanOrEqual(seek.width, 20)
            XCTAssertLessThanOrEqual(seek.maxX, frames[.total]?.minX ?? frames[.subtitles]!.minX)
        }
    }

    func testVolumeSliderDroppedBelowCompactWidth() {
        XCTAssertNotNil(BarLayout.frames(width: 640)[.volume])
        XCTAssertNil(BarLayout.frames(width: 639)[.volume])
        XCTAssertNil(BarLayout.frames(width: 448)[.volume])
        XCTAssertEqual(BarLayout.frames(width: 960)[.volume]?.width, Theme.volumeW)
    }

    func testFullWidthGeometry() {
        let f = BarLayout.frames(width: 960)
        XCTAssertEqual(f[.previous], CGRect(x: 12, y: 12, width: 36, height: 36))
        XCTAssertEqual(f[.playPause], CGRect(x: 52, y: 10, width: 40, height: 40))
        XCTAssertEqual(f[.elapsed], CGRect(x: 140, y: 18, width: 54, height: 24))
        XCTAssertEqual(f[.fullscreen]?.maxX, 948)
        XCTAssertEqual(f[.seek]?.height, 4)
        XCTAssertEqual(f[.seek]?.midY, 30)
    }

    func testNarrowBarShedsTheLeastImportantControlsFirst() {
        let items: (CGFloat) -> Set<BarItem> = { Set(BarLayout.frames(width: $0).keys) }
        XCTAssertEqual(items(960), Set(BarItem.allCases).subtracting([.cast]))
        XCTAssertEqual(items(639), Set(BarItem.allCases).subtracting([.cast, .volume]))
        XCTAssertEqual(items(432), Set(BarItem.allCases).subtracting([.cast, .volume]))
        XCTAssertEqual(items(431), [.playPause, .elapsed, .seek, .total, .subtitles, .fullscreen])
        XCTAssertEqual(items(308), [.playPause, .elapsed, .seek, .total, .subtitles, .fullscreen])
        XCTAssertEqual(items(307), [.playPause, .seek, .subtitles, .fullscreen])
        XCTAssertGreaterThanOrEqual(BarLayout.frames(width: Theme.barMinW)[.seek]!.width, 20)
    }

    func testSliderHitAreaIsTallerAndWider() {
        let hit = BarLayout.sliderHitFrame(track: CGRect(x: 100, y: 26, width: 400, height: 4))
        XCTAssertEqual(hit, CGRect(x: 94, y: 14, width: 412, height: 28))
    }
}

final class SliderMathTests: XCTestCase {
    func testPositionMapsLinearlyAndClamps() {
        XCTAssertEqual(SliderMath.fraction(x: 100, trackX: 100, trackWidth: 400), 0)
        XCTAssertEqual(SliderMath.fraction(x: 300, trackX: 100, trackWidth: 400), 0.5)
        XCTAssertEqual(SliderMath.fraction(x: 900, trackX: 100, trackWidth: 400), 1)
        XCTAssertEqual(SliderMath.fraction(x: -5, trackX: 100, trackWidth: 400), 0)
        XCTAssertEqual(SliderMath.position(x: 300, trackX: 100, trackWidth: 400, duration: 120), 60)
        XCTAssertEqual(SliderMath.fraction(x: 5, trackX: 0, trackWidth: 0), 0)
    }

    func testChapterSegments() {
        XCTAssertEqual(SliderMath.segments(ticks: []).count, 1)
        let s = SliderMath.segments(ticks: [0, 0.5, 0.5, 1, 2])
        XCTAssertEqual(s.map(\.start), [0, 0.5])
        XCTAssertEqual(s.map(\.end), [0.5, 1])
        XCTAssertEqual(SliderMath.segments(ticks: [0.75, 0.25]).map(\.end), [0.25, 0.75, 1])
    }

    func testSegmentSpansLeaveTheChapterGap() {
        let spans = SliderMath.segmentSpans(ticks: [0.5], width: 400)
        XCTAssertEqual(spans.count, 2)
        XCTAssertEqual(spans[0].x0, 0)
        XCTAssertEqual(spans[0].x1, 199)
        XCTAssertEqual(spans[1].x0, 201)
        XCTAssertEqual(spans[1].x1, 400)
        XCTAssertEqual(spans[1].x0 - spans[0].x1, Theme.chapterGap)
    }

    func testTicksAreFractionsOfTheDuration() {
        XCTAssertEqual(SliderMath.tickFractions(chapterStarts: [0, 30, 150], duration: 120), [0, 0.25, 1])
        XCTAssertEqual(SliderMath.tickFractions(chapterStarts: [0, 30], duration: 0), [])
    }
}

final class VolumeIconTests: XCTestCase {
    func testThresholds() {
        XCTAssertEqual(VolumeIcon.symbol(volume: 100, muted: false), Theme.symbolVolumeHigh)
        XCTAssertEqual(VolumeIcon.symbol(volume: 67, muted: false), Theme.symbolVolumeHigh)
        XCTAssertEqual(VolumeIcon.symbol(volume: 66, muted: false), Theme.symbolVolumeMid)
        XCTAssertEqual(VolumeIcon.symbol(volume: 34, muted: false), Theme.symbolVolumeMid)
        XCTAssertEqual(VolumeIcon.symbol(volume: 33, muted: false), Theme.symbolVolumeLow)
        XCTAssertEqual(VolumeIcon.symbol(volume: 1, muted: false), Theme.symbolVolumeLow)
        XCTAssertEqual(VolumeIcon.symbol(volume: 0.5, muted: false), Theme.symbolMute)
        XCTAssertEqual(VolumeIcon.symbol(volume: 80, muted: true), Theme.symbolMute)
    }
}

final class AutoHideTests: XCTestCase {
    private func playing(idle: TimeInterval) -> AutoHide.Situation {
        AutoHide.Situation(controlsVisible: true, hasMedia: true, idle: idle)
    }

    func testHidesAfterTwoSecondsOfIdleWhilePlaying() {
        XCTAssertEqual(AutoHide.decide(playing(idle: 2.0)), .hide)
        XCTAssertEqual(AutoHide.decide(playing(idle: 5)), .hide)
    }

    func testAsksAgainWhenTheWaitIsNotOver() {
        XCTAssertEqual(AutoHide.decide(playing(idle: 0.5)), .check(after: 1.5))
        guard case .check(let after) = AutoHide.decide(playing(idle: 1.999)) else { return XCTFail("expected a check") }
        XCTAssertEqual(after, AutoHide.minimumWait, accuracy: 1e-9)
    }

    func testNeverHidesWhenSomethingKeepsTheControls() {
        var s = playing(idle: 10)
        s.paused = true
        XCTAssertEqual(AutoHide.decide(s), .stay)
        s = playing(idle: 10); s.endOfFile = true
        XCTAssertEqual(AutoHide.decide(s), .stay)
        s = playing(idle: 10); s.menuOpen = true
        XCTAssertEqual(AutoHide.decide(s), .stay)
        s = playing(idle: 10); s.settingsOpen = true
        XCTAssertEqual(AutoHide.decide(s), .stay)
        s = playing(idle: 10); s.pointerOnControls = true
        XCTAssertEqual(AutoHide.decide(s), .stay)
        s = playing(idle: 10); s.dragging = true
        XCTAssertEqual(AutoHide.decide(s), .stay)
    }

    func testNothingToDoWhenHiddenOrWithoutMedia() {
        var s = playing(idle: 10)
        s.controlsVisible = false
        XCTAssertEqual(AutoHide.decide(s), .stay)
        s = playing(idle: 10); s.hasMedia = false
        XCTAssertEqual(AutoHide.decide(s), .stay)
    }
}

final class TrackLabelTests: XCTestCase {
    func testLabels() {
        XCTAssertEqual(Strings.trackLabel(title: nil, lang: "ita", id: 1), "Italiano")
        XCTAssertEqual(Strings.trackLabel(title: "Commento", lang: "eng", id: 2), "Inglese (Commento)")
        XCTAssertEqual(Strings.trackLabel(title: "Italiano", lang: "ita", id: 2), "Italiano")
        XCTAssertEqual(Strings.trackLabel(title: nil, lang: "xyz", id: 3), "XYZ")
        XCTAssertEqual(Strings.trackLabel(title: nil, lang: nil, id: 4), "Traccia 4")
    }
}

final class PipBarLayoutTests: XCTestCase {
    func testCompactBarIsNarrowAndMargined() {
        XCTAssertEqual(BarLayout.pipBarWidth(clientWidth: 400), 240)
        XCTAssertEqual(BarLayout.pipBarWidth(clientWidth: 240), 224)
        XCTAssertEqual(BarLayout.pipBarWidth(clientWidth: 10), 0)
    }

    func testCompactControlsSitLeftCentreRightWithoutOverlap() {
        for width in [224.0, 240] as [CGFloat] {
            let f = BarLayout.pipFrames(width: width)
            XCTAssertEqual(Set(f.keys), Set(PipBarItem.allCases))
            XCTAssertEqual(f[.playPause]!.midX, width / 2, accuracy: 0.5)
            XCTAssertEqual(f[.restore]!.minX, Theme.pipBarPad)
            XCTAssertEqual(f[.close]!.maxX, width - Theme.pipBarPad)
            XCTAssertLessThanOrEqual(f[.restore]!.maxX, f[.playPause]!.minX)
            XCTAssertLessThanOrEqual(f[.playPause]!.maxX, f[.close]!.minX)
            for rect in f.values {
                XCTAssertEqual(rect.midY, Theme.pipBarH / 2, accuracy: 0.01)
                XCTAssertGreaterThanOrEqual(rect.minY, 0)
                XCTAssertLessThanOrEqual(rect.maxY, Theme.pipBarH)
            }
        }
    }

    func testModesCarryTheirOwnMetrics() {
        XCTAssertEqual(BarMode.pip.height, 48)
        XCTAssertEqual(BarMode.pip.margin, 8)
        XCTAssertEqual(BarMode.pip.maxWidth, 240)
        XCTAssertEqual(BarMode.full.height, Theme.barH)
    }
}
