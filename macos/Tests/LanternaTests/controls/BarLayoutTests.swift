import AppKit
import LanternaCore
import XCTest
@testable import Lanterna

/// The bar takes its layout from the core and works out the frames of the opening volume slider by itself.
final class BarFramesTests: XCTestCase {
    private func params(_ width: CGFloat, mode: BarMode = .timeline, flags: Int = 0b11001) -> BarLayoutParams {
        let on = { (bit: Int) in flags >> bit & 1 == 1 }
        return BarLayoutParams(
            width: width, mode: mode, pipAllowed: on(0), cast: on(1), transcript: false, motion: on(2), playPause: on(3), timeline: on(4),
            elapsedWidth: 48, totalWidth: 56)
    }

    func testTheFramesWhileTheVolumeOpensAreTheOnesOfTheCore() {
        for (mode, least) in [(BarMode.timeline, 424), (.compact, 254), (.picture, 312)] {
            for width in least...960 {
                let params = params(CGFloat(width), mode: mode, flags: 0b11011)
                let frames = BarFrames(params)
                for t in [0, 0.05, 0.13, 0.5, 0.9, 1] as [CGFloat] {
                    let core = barLayout(params: params, volumeOpen: t)
                    let ours = frames.at(volumeOpen: t)
                    XCTAssertEqual(Set(ours.keys), Set(core.controls.map(\.control)), "\(mode) \(width) \(t)")
                    for item in core.controls {
                        guard let frame = ours[item.control] else { continue }
                        XCTAssertEqual(frame.minX, item.frame.x, accuracy: 1e-3, "\(item.control) \(width) \(t)")
                        XCTAssertEqual(frame.width, item.frame.width, accuracy: 1e-3, "\(item.control) \(width) \(t)")
                    }
                }
            }
        }
    }

    func testAPictureWithoutATimelineHasABarAsWideAsItsButtons() {
        XCTAssertEqual(BarFrames(params(960, mode: .picture, flags: 0)).width, 370)
        XCTAssertEqual(BarFrames(params(960, mode: .picture)).width, 960)
    }

    func testThePlayButtonOfPictureInPictureIsOnAWholePoint() {
        XCTAssertEqual(BarFrames(params(223, mode: .pip)).at(volumeOpen: 0)[.playPause]?.minX, 92)
    }
}

@MainActor
final class BarHitTests: XCTestCase {
    func testTheSpeakerWinsOverTheAreaOfTheOpenSliderBesideIt() {
        let bar = BottomBarView()
        bar.frame = NSRect(x: 0, y: 0, width: 960, height: 60)
        bar.apply(BarModel(hasMedia: true, duration: 60), force: true)
        bar.keyboardVolumeFocus = true
        RunLoop.main.run(until: Date().addingTimeInterval(Theme.volumeExpand + 0.15))
        XCTAssertEqual(bar.volumeExpandT, 1)
        let edge = bar.mute.frame.maxX - 1
        XCTAssertTrue(bar.volume.frame.contains(CGPoint(x: edge, y: 30)), "the areas overlap here")
        XCTAssertTrue(bar.hitTest(CGPoint(x: edge, y: 30)) === bar.mute)
        XCTAssertTrue(bar.hitTest(CGPoint(x: bar.volume.frame.midX, y: 30)) === bar.volume)
        bar.keyboardVolumeFocus = false
    }

    func testTheVolumeOpensInTheCompactBarToo() {
        let bar = BottomBarView()
        bar.frame = NSRect(x: 0, y: 0, width: 484, height: 66)
        bar.setMode(.compact)
        bar.apply(BarModel(hasMedia: true, duration: 60), force: true)
        XCTAssertTrue(bar.volume.isHidden)
        bar.keyboardVolumeFocus = true
        RunLoop.main.run(until: Date().addingTimeInterval(Theme.volumeExpand + 0.15))
        XCTAssertEqual(bar.volume.trackWidth, 48)
        bar.keyboardVolumeFocus = false
    }
}

final class SliderGeometryTests: XCTestCase {
    func testTheViewHasRoomForTheKnobAroundTheTrack() {
        let edge = SliderGeometry.edge
        let view = SliderGeometry.frame(track: CGRect(x: 100, y: 26, width: 400, height: 4))
        XCTAssertEqual(view, CGRect(x: 100 - edge, y: 28 - Theme.sliderHitH / 2, width: 400 + 2 * edge, height: Theme.sliderHitH))
    }

    func testAPositionMapsLinearlyAndClamps() {
        XCTAssertEqual(SliderGeometry.fraction(x: 100, trackX: 100, trackWidth: 400), 0)
        XCTAssertEqual(SliderGeometry.fraction(x: 300, trackX: 100, trackWidth: 400), 0.5)
        XCTAssertEqual(SliderGeometry.fraction(x: 900, trackX: 100, trackWidth: 400), 1)
        XCTAssertEqual(SliderGeometry.fraction(x: 5, trackX: 0, trackWidth: 0), 0)
    }

    func testSpansLeaveTheChapterGap() {
        let spans = SliderGeometry.spans(trackSegments(ticks: [0.5]), width: 400)
        XCTAssertEqual(spans.map(\.x0), [0, 201])
        XCTAssertEqual(spans.map(\.x1), [199, 400])
    }

    func testTicksAreFractionsOfTheDuration() {
        XCTAssertEqual(SliderGeometry.ticks(chapterStarts: [0, 30, 150], duration: 120), [0, 0.25, 1])
        XCTAssertEqual(SliderGeometry.ticks(chapterStarts: [0, 30], duration: 0), [])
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
        XCTAssertEqual(after, 0.03, accuracy: 1e-9)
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

final class BarModeTests: XCTestCase {
    /// The bar mode is the file's `bar` set, with Picture-in-Picture over it; the compact set needs the small window.
    func testTheBarModeFollowsTheBarSetOfTheProfile() {
        for fullScreen in [false, true] {
            XCTAssertEqual(BarMode.make(bar: .timeline, pip: false, fullScreen: fullScreen), .timeline)
            XCTAssertEqual(BarMode.make(bar: .picture, pip: false, fullScreen: fullScreen), .picture)
            XCTAssertEqual(BarMode.make(bar: .model, pip: false, fullScreen: fullScreen), .model)
            for bar in [BarSet.timeline, .compact, .picture, .model] {
                XCTAssertEqual(BarMode.make(bar: bar, pip: true, fullScreen: fullScreen), .pip)
            }
        }
        XCTAssertEqual(BarMode.make(bar: .compact, pip: false, fullScreen: false), .compact)
        XCTAssertEqual(BarMode.make(bar: .compact, pip: false, fullScreen: true), .timeline)
    }

    func testEveryKindGetsTheBarOfItsProfile() {
        let expected: [MediaKind: BarMode] = [.video: .timeline, .audio: .compact, .image: .picture, .model: .model]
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
        XCTAssertEqual(controls.barMode, .timeline)
        let audio = mediaProfile(kind: .audio, duration: 0, image: nil)
        controls.setLayout(audio.layout, bar: audio.bar, fullScreen: false, topInset: 28)
        XCTAssertEqual(controls.barMode, .compact)
        XCTAssertEqual(controls.bottomBar.mode, .compact)
        XCTAssertFalse(controls.audio.isHidden)
        controls.setLayout(audio.layout, bar: audio.bar, fullScreen: true, topInset: 0)
        XCTAssertEqual(controls.barMode, .timeline)
        XCTAssertFalse(controls.audio.isHidden, "the large cover stays in full screen")
        let picture = mediaProfile(kind: .image, duration: 0, image: nil)
        controls.setLayout(picture.layout, bar: picture.bar, fullScreen: false, topInset: 28)
        XCTAssertEqual(controls.barMode, .picture)
        XCTAssertTrue(controls.audio.isHidden)
        let video = mediaProfile(kind: .video, duration: 0, image: nil)
        controls.setLayout(video.layout, bar: video.bar, fullScreen: false, topInset: 28)
        XCTAssertEqual(controls.barMode, .timeline)
        XCTAssertEqual(controls.windowLayout, .full)
        controls.setPip(true)
        XCTAssertEqual(controls.barMode, .pip)
    }
}
