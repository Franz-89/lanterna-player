import AppKit
import LanternaCore
import XCTest
@testable import Lanterna

final class BarLayoutTests: XCTestCase {
    private func params(_ width: CGFloat, mode: BarMode = .full, pip: Bool = true, cast: Bool = true, expand: CGFloat = 0) -> BarLayoutParams {
        BarLayoutParams(width: width, mode: mode, pipAllowed: pip, cast: cast, volumeExpandT: expand)
    }

    /// The controls, left to right, do not overlap and stay within a bar of `width`.
    private func assertRowFits(_ width: CGFloat, _ frames: [BarItem: CGRect], file: StaticString = #filePath, line: UInt = #line) {
        var previousRight: CGFloat = 0
        for (item, rect) in frames.sorted(by: { $0.value.minX < $1.value.minX }) {
            XCTAssertGreaterThanOrEqual(rect.minX, previousRight - 0.01, "\(item) overlaps at \(width)", file: file, line: line)
            XCTAssertLessThanOrEqual(rect.maxX, width + 0.01, "\(item) leaves the bar at \(width)", file: file, line: line)
            previousRight = rect.maxX
        }
    }

    func testWidthIsMarginedAndCapped() {
        XCTAssertEqual(BarLayout.barWidth(clientWidth: 2000), 960)
        XCTAssertEqual(BarLayout.barWidth(clientWidth: 500), 468)
        XCTAssertEqual(BarLayout.barWidth(clientWidth: 10), 0)
        XCTAssertEqual(BarLayout.barWidth(clientWidth: 400, mode: .pip), 240)
        XCTAssertEqual(BarLayout.barWidth(clientWidth: 200, mode: .pip), 184)
    }

    func testSingleRowPlacesControlsLeftToRightWithSeekInTheCentre() {
        let full = BarLayout.frames(params(Theme.barMaxW, expand: 1))
        let order = full.sorted { $0.value.minX < $1.value.minX }.map(\.key)
        XCTAssertEqual(order, [.previous, .playPause, .next, .mute, .volume, .elapsed, .seek, .total,
                               .subtitles, .settings, .pip, .cast, .fullscreen])
        let prev = full[.previous]!, play = full[.playPause]!, next = full[.next]!
        XCTAssertEqual(prev.size, CGSize(width: 36, height: 36))
        XCTAssertEqual(play.size, CGSize(width: 40, height: 40))
        XCTAssertEqual(next.size, CGSize(width: 36, height: 36))
        XCTAssertEqual(play.minX - prev.maxX, Theme.barButtonGap, accuracy: 0.01)
        XCTAssertEqual(next.minX - play.maxX, Theme.barButtonGap, accuracy: 0.01)

        let minWindowBar = BarLayout.barWidth(clientWidth: CGFloat(Theme.minClientW))
        for width in [960, 800, 640, 560, minWindowBar, Theme.barFullMinW] as [CGFloat] {
            for expand in [0, 1] as [CGFloat] {
                let l = BarLayout.frames(params(width, expand: expand))
                XCTAssertGreaterThanOrEqual(l[.seek]!.width, Theme.seekMinW - 0.01, "seek shrunk at \(width)")
                for (item, r) in l {
                    XCTAssertTrue(r.minY >= 0 && r.maxY <= Theme.barH + 0.01, "\(item) exceeds the row at \(width)")
                }
                assertRowFits(width, l)
            }
        }
    }

    func testFullWidthGeometry() {
        let f = BarLayout.frames(width: 960)
        XCTAssertEqual(f[.previous], CGRect(x: 12, y: 12, width: 36, height: 36))
        XCTAssertEqual(f[.playPause], CGRect(x: 50, y: 10, width: 40, height: 40))
        XCTAssertEqual(f[.elapsed]?.size, CGSize(width: 48, height: Theme.timeBoxH))
        XCTAssertEqual(f[.elapsed]?.midY, 30)
        XCTAssertEqual(f[.fullscreen]?.maxX, 948)
        XCTAssertEqual(f[.seek]?.height, 4)
        XCTAssertEqual(f[.seek]?.midY, 30)
        XCTAssertNil(f[.volume], "the slider is collapsed")
        XCTAssertNil(f[.cast], "no TV known")
    }

    func testNarrowBarHidesInExactOrderAndKeepsTheCoreControls() {
        let at960 = BarLayout.frames(params(960))
        for item in [BarItem.pip, .cast, .total, .previous, .next, .elapsed] {
            XCTAssertNotNil(at960[item], "\(item) should fit at 960")
        }
        // Pip, then cast, then the total, then previous and next together, then the elapsed time.
        let watched: [BarItem] = [.pip, .cast, .total, .previous, .elapsed]
        var droppedOrder: [BarItem] = []
        for w in stride(from: 960, through: Int(Theme.barFullMinW), by: -1) {
            let width = CGFloat(w)
            for expand in [0, 1] as [CGFloat] {
                let l = BarLayout.frames(params(width, expand: expand))
                assertRowFits(width, l)
                XCTAssertEqual(l[.previous] != nil, l[.next] != nil, "previous and next hide together at \(width)")
                XCTAssertGreaterThanOrEqual(l[.seek]!.width, Theme.seekMinW - 0.01, "seek below minimum at \(width)")
                for item in [BarItem.playPause, .mute, .seek, .subtitles, .settings, .fullscreen] {
                    XCTAssertNotNil(l[item], "\(item) dropped at \(width)")
                }
                if expand == 0 {
                    for item in watched where l[item] == nil && !droppedOrder.contains(item) { droppedOrder.append(item) }
                }
            }
        }
        XCTAssertEqual(droppedOrder, watched)
    }

    func testExpandedVolumeSliderGetsItsFullWidthAtTheNarrowestPanelBar() {
        for width in [448, Theme.barFullMinW] as [CGFloat] {
            let l = BarLayout.frames(params(width, expand: 1))
            XCTAssertEqual(l[.volume]?.width ?? 0, Theme.barVolumeW, accuracy: 0.01)
            XCTAssertGreaterThanOrEqual(l[.seek]!.width, Theme.seekMinW - 0.01)
            assertRowFits(width, l)
        }
    }

    func testVolumeSliderCollapsesAndMovesTheTimeWhenItOpens() {
        let collapsed = BarLayout.frames(params(900))
        let open = BarLayout.frames(params(900, expand: 1))
        XCTAssertNil(collapsed[.volume])
        XCTAssertNotNil(open[.volume])
        XCTAssertGreaterThan(open[.elapsed]!.minX, collapsed[.elapsed]!.minX)
        XCTAssertEqual(open[.volume]!.width, Theme.barVolumeW, accuracy: 0.01)
        XCTAssertEqual(BarLayout.frames(params(900, expand: 0.5))[.volume]!.width, Theme.barVolumeW / 2, accuracy: 0.01)
    }

    func testAudioBarIsOneRowWithoutTheVideoButtons() {
        let minBar = BarLayout.barWidth(clientWidth: Theme.audioWindowMinW, mode: .compact)
        let defaultBar = BarLayout.barWidth(clientWidth: Theme.audioWindowDefaultW, mode: .compact)
        for width in [minBar, defaultBar, 460] {
            let l = BarLayout.frames(params(width, mode: .compact, pip: false, expand: 1))
            XCTAssertEqual(l[.volume]?.width, Theme.audioVolumeW)
            for omitted in [BarItem.subtitles, .settings, .pip, .fullscreen] {
                XCTAssertNil(l[omitted], "\(omitted) in the audio bar")
            }
            XCTAssertGreaterThanOrEqual(l[.seek]!.width, Theme.seekMinW - 0.01)
            XCTAssertNotNil(l[.playPause])
            XCTAssertNotNil(l[.mute])
            assertRowFits(width, l)
            for r in l.values { XCTAssertTrue(r.minY >= 0 && r.maxY <= Theme.audioBarH + 0.01) }
        }
        let wide = BarLayout.frames(params(defaultBar, mode: .compact, pip: false, expand: 1))
        XCTAssertEqual(wide.sorted { $0.value.minX < $1.value.minX }.map(\.key),
                       [.previous, .playPause, .next, .mute, .volume, .elapsed, .seek, .total, .cast])
        XCTAssertEqual(wide[.previous]?.size, CGSize(width: Theme.audioButtonSize, height: Theme.audioButtonSize))
        XCTAssertEqual(wide[.playPause]?.size, CGSize(width: Theme.audioPlaySize, height: Theme.audioPlaySize))
        XCTAssertEqual(wide[.previous]?.minX, Theme.audioBarPad)
    }

    func testSeekKnobClearsItsNeighboursAtBothExtremes() {
        let audioMin = BarLayout.barWidth(clientWidth: Theme.audioWindowMinW, mode: .compact)
        for (mode, minWidth, pad) in [(BarMode.full, Theme.barFullMinW, Theme.barPad), (.compact, audioMin, Theme.audioBarPad)] {
            for width in stride(from: Int(minWidth), through: Int(Theme.barMaxW), by: 1) {
                for expand in [0, 0.1, 0.5, 1] as [CGFloat] {
                    let l = BarLayout.frames(params(CGFloat(width), mode: mode, expand: expand))
                    let ordered = l.sorted { $0.value.minX < $1.value.minX }
                    let i = ordered.firstIndex { $0.key == .seek }!
                    let seek = ordered[i].value
                    let before = ordered[i - 1].value.maxX
                    let after = i + 1 < ordered.count ? ordered[i + 1].value.minX : CGFloat(width)
                    XCTAssertGreaterThanOrEqual(seek.minX - Theme.barKnobHoverR, before + pad - 0.01, "\(mode) \(width) \(expand)")
                    XCTAssertLessThanOrEqual(seek.maxX + Theme.barKnobHoverR, after - pad + 0.01, "\(mode) \(width) \(expand)")
                    XCTAssertGreaterThanOrEqual(seek.width, Theme.seekMinW - 0.01)
                }
            }
        }
    }

    func testSliderHitAreaIsTallerAndWider() {
        let edge = BarLayout.sliderEdge
        let hit = BarLayout.sliderHitFrame(track: CGRect(x: 100, y: 26, width: 400, height: 4))
        XCTAssertEqual(hit, CGRect(x: 100 - edge, y: 28 - Theme.sliderHitH / 2, width: 400 + 2 * edge, height: Theme.sliderHitH))
    }

    func testPaddedSeekHitCannotTakeTheClickOfAnEnabledNeighbourSlider() {
        let l = BarLayout.frames(params(900, expand: 1))
        let volumeHit = BarLayout.sliderHitFrame(track: l[.volume]!)
        let seekHit = BarLayout.sliderHitFrame(track: l[.seek]!)
        // The hit areas may touch the next control's box but the tracks keep the knob clear of it.
        XCTAssertGreaterThanOrEqual(l[.seek]!.minX - l[.elapsed]!.maxX, BarLayout.sliderEdge)
        XCTAssertGreaterThan(volumeHit.width, l[.volume]!.width)
        XCTAssertGreaterThan(seekHit.width, l[.seek]!.width)
    }
}

final class VolumeTrackTests: XCTestCase {
    func testRoundTripsNormalAndBoostValues() {
        for width in [48.0, 64.0] as [CGFloat] {
            let track = VolumeTrack(width: width)
            XCTAssertEqual((track.boostStart - track.normalEnd) * Double(width), Double(Theme.chapterGap), accuracy: 1e-5)
            for value in [0.0, 50, 100, 115, VolumeTrack.maxVolume] {
                let knob = track.knob(value: value / VolumeTrack.maxVolume)
                XCTAssertEqual(track.volume(fraction: knob, dragging: false), value, "\(value) at \(width)")
                if value > 100 { XCTAssertGreaterThan(knob, track.boostStart) }
            }
            XCTAssertEqual(track.volume(fraction: 1, dragging: true), VolumeTrack.maxVolume)
            XCTAssertEqual(track.knob(value: 1), 1, accuracy: 1e-9)
        }
    }

    func testGapAndDragSnapLandAtUnity() {
        let track = VolumeTrack(width: 64)
        for fraction in [track.normalEnd, track.knob(value: VolumeTrack.normalFraction), track.boostStart] {
            XCTAssertEqual(track.volume(fraction: fraction, dragging: false), 100)
        }
        for value in [96.0, 98, 102, 104] {
            let knob = track.knob(value: value / VolumeTrack.maxVolume)
            XCTAssertEqual(track.volume(fraction: knob, dragging: false), value)
            XCTAssertEqual(track.volume(fraction: knob, dragging: true), abs(value - 100) <= 3 ? 100 : value)
        }
    }

    func testSplitNotchAppearsWhenTheKnobCoversTheUnityGap() {
        let track = VolumeTrack(width: 64)
        let rect = CGRect(x: 10, y: 28, width: 64, height: 4)
        let unityX = rect.minX + rect.width * CGFloat(track.knob(value: VolumeTrack.normalFraction))
        let notch = track.splitNotch(track: rect, playedX: unityX, cy: 30, knobR: Theme.barKnobRestR)
        XCTAssertNotNil(notch)
        XCTAssertEqual(notch!.width, Theme.chapterGap, accuracy: 1e-5)
        XCTAssertTrue(notch!.minX < unityX && notch!.maxX > unityX)
        XCTAssertNil(track.splitNotch(track: rect, playedX: rect.minX, cy: 30, knobR: Theme.barKnobRestR))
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
        XCTAssertEqual(VolumeIcon.icon(volume: 100, muted: false), .volumeUp)
        XCTAssertEqual(VolumeIcon.icon(volume: 50, muted: false), .volumeUp)
        XCTAssertEqual(VolumeIcon.icon(volume: 49, muted: false), .volumeDown)
        XCTAssertEqual(VolumeIcon.icon(volume: 1, muted: false), .volumeDown)
        XCTAssertEqual(VolumeIcon.icon(volume: 0.5, muted: false), .volumeOff)
        XCTAssertEqual(VolumeIcon.icon(volume: 80, muted: true), .volumeOff)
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

    /// The bar mode is the file's `bar` set, with Picture-in-Picture over it; the compact set needs the small window.
    func testTheBarModeFollowsTheBarSetOfTheProfile() {
        for fullScreen in [false, true] {
            XCTAssertEqual(BarMode.make(bar: .timeline, pip: false, fullScreen: fullScreen), .full)
            XCTAssertEqual(BarMode.make(bar: .picture, pip: false, fullScreen: fullScreen), .picture)
            XCTAssertEqual(BarMode.make(bar: .model, pip: false, fullScreen: fullScreen), .model)
            for bar in [BarSet.timeline, .compact, .picture, .model] {
                XCTAssertEqual(BarMode.make(bar: bar, pip: true, fullScreen: fullScreen), .pip)
            }
        }
        XCTAssertEqual(BarMode.make(bar: .compact, pip: false, fullScreen: false), .compact)
        XCTAssertEqual(BarMode.make(bar: .compact, pip: false, fullScreen: true), .full)
    }

    func testEveryKindGetsTheBarOfItsProfile() {
        let expected: [MediaKind: BarMode] = [.video: .full, .audio: .compact, .image: .picture, .model: .model]
        XCTAssertEqual(Set(expected.keys), Set(mediaKinds()), "a new kind needs its bar mode here")
        for kind in mediaKinds() {
            let profile = mediaProfile(kind: kind, duration: 0, image: nil)
            XCTAssertEqual(BarMode.make(bar: profile.bar, pip: false, fullScreen: false), expected[kind], "\(kind)")
        }
    }

    /// `MediaInfo.profile` is the profile of its kind, duration and image details.
    func testALoadedFilesProfileIsReadFromItsInfo() {
        let info = MediaInfo(
            path: "/a/b.mp3", duration: 120, title: nil, kind: .audio, artist: nil, album: nil, videoWidth: 0, videoHeight: 0,
            tracks: [], chapters: [], resumePosition: nil, projection: Look360Defaults.flat, insta360MissingTwin: false,
            insta360MissingLens: false, insta360Preview: false, videoRotation: 0, image: nil)
        XCTAssertEqual(info.profile, mediaProfile(kind: .audio, duration: 120, image: nil))
        XCTAssertEqual(info.profile.layout, .compact)
    }
}

/// The controls view takes the layout and the bar set of the open file from its profile.
@MainActor
final class ControlsLayoutTests: XCTestCase {
    private func view() -> ControlsView {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 800, height: 500), styleMask: [.titled], backing: .buffered, defer: true)
        let controls = ControlsView()
        controls.frame = NSRect(x: 0, y: 0, width: 800, height: 500)
        window.contentView?.addSubview(controls)
        return controls
    }

    func testTheBarFollowsTheProfileAndFullScreenKeepsTheNormalBar() {
        let controls = view()
        XCTAssertEqual(controls.barMode, .full)
        let audio = mediaProfile(kind: .audio, duration: 0, image: nil)
        controls.setLayout(audio.layout, bar: audio.bar, fullScreen: false, topInset: 28)
        XCTAssertEqual(controls.barMode, .compact)
        XCTAssertEqual(controls.bottomBar.mode, .compact)
        XCTAssertFalse(controls.audio.isHidden)
        controls.setLayout(audio.layout, bar: audio.bar, fullScreen: true, topInset: 0)
        XCTAssertEqual(controls.barMode, .full)
        XCTAssertFalse(controls.audio.isHidden, "the large cover stays in full screen")
        let picture = mediaProfile(kind: .image, duration: 0, image: nil)
        controls.setLayout(picture.layout, bar: picture.bar, fullScreen: false, topInset: 28)
        XCTAssertEqual(controls.barMode, .picture)
        XCTAssertTrue(controls.audio.isHidden)
        let video = mediaProfile(kind: .video, duration: 0, image: nil)
        controls.setLayout(video.layout, bar: video.bar, fullScreen: false, topInset: 28)
        XCTAssertEqual(controls.barMode, .full)
        XCTAssertEqual(controls.windowLayout, .full)
        controls.setPip(true)
        XCTAssertEqual(controls.barMode, .pip)
    }
}
