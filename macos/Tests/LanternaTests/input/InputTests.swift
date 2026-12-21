import XCTest
@testable import Lanterna

final class KeyMapTests: XCTestCase {
    private func action(_ code: UInt16, _ chars: String? = nil, _ mods: NSEvent.ModifierFlags = []) -> KeyAction? {
        KeyMap.action(keyCode: code, characters: chars, modifiers: mods)
    }

    func testLetters() {
        XCTAssertEqual(action(40, "k"), .togglePause)
        XCTAssertEqual(action(3, "f"), .toggleFullscreen)
        XCTAssertEqual(action(34, "i"), .togglePip)
        XCTAssertEqual(action(34, "I"), .togglePip)
        XCTAssertNil(action(34, "i", [.command]))
        XCTAssertEqual(action(38, "j"), .seekSeconds(-10))
        XCTAssertEqual(action(37, "l"), .seekSeconds(10))
        XCTAssertEqual(action(46, "m"), .toggleMute)
        XCTAssertEqual(action(45, "n"), .nextFile)
        XCTAssertEqual(action(35, "p"), .previousFile)
        XCTAssertEqual(action(1, "s"), .cycleSubtitles)
        XCTAssertEqual(action(0, "a"), .cycleAudio)
        XCTAssertEqual(action(0, "A"), .cycleAudio, "caps lock")
    }

    func testArrowsReturnAndEscape() {
        XCTAssertEqual(action(KeyMap.left), .seekStep(direction: -1))
        XCTAssertEqual(action(KeyMap.right, nil, [.function, .numericPad]), .seekStep(direction: 1))
        XCTAssertEqual(action(KeyMap.up), .volumeStep(direction: 1))
        XCTAssertEqual(action(KeyMap.down), .volumeStep(direction: -1))
        XCTAssertEqual(action(KeyMap.left, nil, .shift), .frameOrMinute(forward: false))
        XCTAssertEqual(action(KeyMap.right, nil, .shift), .frameOrMinute(forward: true))
        XCTAssertEqual(action(KeyMap.returnKey), .toggleFullscreen)
        XCTAssertEqual(action(KeyMap.escape), .leaveFullscreen)
    }

    func testOtherModifiersAndKeysAreNotOurs() {
        XCTAssertNil(action(46, "m", .command), "⌘M is Minimize")
        XCTAssertNil(action(3, "f", [.command, .control]))
        XCTAssertNil(action(1, "s", [.command, .shift]))
        XCTAssertNil(action(0, "a", .option))
        XCTAssertNil(action(1, "s", .shift))
        XCTAssertNil(action(KeyMap.up, nil, .shift))
        XCTAssertNil(action(12, "q"))
        XCTAssertNil(action(0, "ab"))
    }

    func testDigitsSeekToATenthOfTheFile() {
        for digit in 0...9 { XCTAssertEqual(action(18, String(digit)), .seekPercent(digit)) }
        XCTAssertNil(action(18, "1", .shift), "⇧1 is !")
        XCTAssertNil(action(18, "1", .command))
        XCTAssertNil(action(18, "1", .option))
        XCTAssertEqual(InputController.percentTarget(tenth: 0, duration: 200), 0)
        XCTAssertEqual(InputController.percentTarget(tenth: 5, duration: 200), 100)
        XCTAssertEqual(InputController.percentTarget(tenth: 9, duration: 200), 180)
        XCTAssertEqual(InputController.percentTarget(tenth: 12, duration: 200), 180, "never past 90%")
    }

    func testCommaAndPeriodStepOneFrame() {
        XCTAssertEqual(action(43, ","), .frameStep(forward: false))
        XCTAssertEqual(action(47, "."), .frameStep(forward: true))
        XCTAssertNil(action(43, ",", .command), "⌘, is Settings")
        XCTAssertTrue(KeyAction.frameStep(forward: true).repeats)
    }

    func testShiftedCommaAndPeriodChangeTheSpeed() {
        XCTAssertEqual(action(43, "<", .shift), .speedStep(direction: -1))
        XCTAssertEqual(action(47, ">", .shift), .speedStep(direction: 1))
        XCTAssertEqual(action(43, ",", .shift), .speedStep(direction: -1), "layouts that report the unshifted key")
        XCTAssertEqual(action(47, ".", .shift), .speedStep(direction: 1))
        XCTAssertFalse(KeyAction.speedStep(direction: 1).repeats)
        XCTAssertEqual(InputController.steppedSpeed(from: 1, steps: 1), 1.25)
        XCTAssertEqual(InputController.steppedSpeed(from: 1, steps: -1), 0.75)
        XCTAssertEqual(InputController.steppedSpeed(from: 0.3, steps: 1), 0.5, "snaps to a quarter")
        XCTAssertEqual(InputController.steppedSpeed(from: 0.25, steps: -1), 0.25)
        XCTAssertEqual(InputController.steppedSpeed(from: 4, steps: 1), 4)
    }

    func testCTogglesSubtitles() {
        XCTAssertEqual(action(8, "c"), .toggleSubtitles)
        XCTAssertEqual(action(8, "C"), .toggleSubtitles, "caps lock")
        XCTAssertNil(action(8, "c", .command))
        XCTAssertNil(SubtitleToggle.next(ids: [10, 20], current: 20, last: 20), "showing: off")
        XCTAssertEqual(SubtitleToggle.next(ids: [10, 20], current: nil, last: 20), 20, "back to the last one")
        XCTAssertEqual(SubtitleToggle.next(ids: [10, 20], current: nil, last: nil), 10, "else the first")
        XCTAssertEqual(SubtitleToggle.next(ids: [10, 20], current: nil, last: 99), 10, "a vanished track")
        XCTAssertNil(SubtitleToggle.next(ids: [], current: nil, last: nil))
    }

    func testOnlySeekingAndVolumeRepeat() {
        XCTAssertTrue(KeyAction.seekStep(direction: 1).repeats)
        XCTAssertTrue(KeyAction.volumeStep(direction: -1).repeats)
        XCTAssertTrue(KeyAction.seekSeconds(10).repeats)
        XCTAssertFalse(KeyAction.toggleMute.repeats)
        XCTAssertFalse(KeyAction.toggleFullscreen.repeats)
        XCTAssertFalse(KeyAction.nextFile.repeats)
    }

    func testTrackCycle() {
        XCTAssertEqual(TrackCycle.next(ids: [1, 2, 3], current: nil, allowOff: true), 1)
        XCTAssertEqual(TrackCycle.next(ids: [1, 2, 3], current: 1, allowOff: true), 2)
        XCTAssertNil(TrackCycle.next(ids: [1, 2, 3], current: 3, allowOff: true))
        XCTAssertEqual(TrackCycle.next(ids: [1, 2, 3], current: 3, allowOff: false), 1)
        XCTAssertEqual(TrackCycle.next(ids: [4, 5], current: 99, allowOff: false), 4)
    }
}

final class ScrollTests: XCTestCase {
    func testVerticalScrollGivesWholeVolumeSteps() {
        var t = ScrollTracker()
        XCTAssertEqual(t.add(forward: 0, up: 10), 0)
        XCTAssertEqual(t.axis, .vertical)
        XCTAssertEqual(t.add(forward: 0, up: 20), 1)
        XCTAssertEqual(t.add(forward: 0, up: 18), 1, "6 left over from before")
        XCTAssertEqual(t.add(forward: 0, up: -60), -2)
    }

    func testAxisIsLockedForTheGesture() {
        var t = ScrollTracker()
        _ = t.add(forward: 8, up: 2)
        XCTAssertEqual(t.axis, .horizontal)
        XCTAssertEqual(t.add(forward: 0, up: 100), 0, "vertical movement during a seek is ignored")
        XCTAssertEqual(t.seekPoints, 8)
        t.reset()
        XCTAssertNil(t.axis)
        XCTAssertEqual(t.seekPoints, 0)
    }

    func testSeekIsProportionalAndClamped() {
        var t = ScrollTracker()
        _ = t.add(forward: 100, up: 0)
        XCTAssertEqual(t.seekTarget(from: 10, duration: 1200), 110, accuracy: 0.001, "1 s per point for a 20 min file")
        XCTAssertEqual(t.seekTarget(from: 1150, duration: 1200), 1200, "clamped to the end")
        _ = t.add(forward: -400, up: 0)
        XCTAssertEqual(t.seekTarget(from: 10, duration: 1200), 0, "clamped to the start")
        XCTAssertEqual(ScrollTracker.secondsPerPoint(duration: 36000), 2, "never faster than 2 s per point")
        XCTAssertEqual(ScrollTracker.secondsPerPoint(duration: 10), 0.05, "never slower than 0.05 s per point")
    }

    func testPinchFiresOncePerGesture() {
        var p = PinchTracker()
        XCTAssertNil(p.add(0.1))
        XCTAssertEqual(p.add(0.2), .enterFullscreen)
        XCTAssertNil(p.add(0.5), "once per gesture")
        p.reset()
        XCTAssertNil(p.add(-0.2))
        XCTAssertEqual(p.add(-0.1), .leaveFullscreen)
    }

    func testDragNeedsMovement() {
        XCTAssertFalse(DragRule.isDrag(from: NSPoint(x: 10, y: 10), to: NSPoint(x: 12, y: 11)))
        XCTAssertTrue(DragRule.isDrag(from: NSPoint(x: 10, y: 10), to: NSPoint(x: 10, y: 15)))
    }
}

final class WindowMemoryTests: XCTestCase {
    private let screens = [NSRect(x: 0, y: 0, width: 1440, height: 875), NSRect(x: 1440, y: 100, width: 1920, height: 1000)]
    private let minimum = NSSize(width: 320, height: 200)

    func testFrameOnAScreenIsKept() {
        let saved = NSRect(x: 200, y: 100, width: 1000, height: 600)
        XCTAssertEqual(WindowMemory.restoredFrame(saved: saved, screens: screens, minimum: minimum), saved)
    }

    func testFrameOnASecondScreenIsKept() {
        let saved = NSRect(x: 1600, y: 200, width: 800, height: 500)
        XCTAssertEqual(WindowMemory.restoredFrame(saved: saved, screens: screens, minimum: minimum), saved)
    }

    func testFrameMostlyOffScreenIsIgnored() {
        XCTAssertNil(WindowMemory.restoredFrame(saved: NSRect(x: 1300, y: 100, width: 1000, height: 600), screens: [screens[0]], minimum: minimum))
        XCTAssertNil(WindowMemory.restoredFrame(saved: NSRect(x: 5000, y: 100, width: 800, height: 600), screens: screens, minimum: minimum))
    }

    func testHalfVisibleIsEnough() {
        XCTAssertNotNil(WindowMemory.restoredFrame(saved: NSRect(x: 940, y: 100, width: 1000, height: 600), screens: [screens[0]], minimum: minimum))
    }

    func testTooSmallIsIgnored() {
        XCTAssertNil(WindowMemory.restoredFrame(saved: NSRect(x: 0, y: 0, width: 200, height: 120), screens: screens, minimum: minimum))
    }

    func testNoScreensMeansNoRestore() {
        XCTAssertNil(WindowMemory.restoredFrame(saved: NSRect(x: 0, y: 0, width: 800, height: 600), screens: [], minimum: minimum))
    }

    func testGeometryRoundTrip() {
        let frame = NSRect(x: -20.4, y: 40.6, width: 1280.2, height: 720.5)
        let geometry = WindowMemory.geometry(for: frame, maximized: false)
        XCTAssertEqual(WindowMemory.frame(of: geometry), NSRect(x: -20, y: 41, width: 1280, height: 721))
    }

    func testEmptyWindowIsNeverEnlarged() {
        XCTAssertEqual(
            Geometry.emptyContentSize(NSSize(width: 960, height: 540), in: NSSize(width: 2056, height: 1150), fraction: 0.9),
            NSSize(width: 960, height: 540))
        XCTAssertEqual(
            Geometry.emptyContentSize(NSSize(width: 960, height: 540), in: NSSize(width: 800, height: 600), fraction: 0.9),
            NSSize(width: 720, height: 405))
    }
}

final class MonitorRoutingTests: XCTestCase {
    private final class Owner {}

    func testConsumedEventIsDropped() {
        let owner = Owner()
        XCTAssertNil(MonitorRouting.result(owner: owner, event: 53) { _, _ in nil })
    }

    func testPassedOnEventIsKept() {
        let owner = Owner()
        XCTAssertEqual(MonitorRouting.result(owner: owner, event: 53) { _, event in event }, 53)
    }

    func testMissingOwnerPassesEventOn() {
        let owner: Owner? = nil
        XCTAssertEqual(MonitorRouting.result(owner: owner, event: 53) { _, _ in nil }, 53)
    }
}

final class VolumeStepTests: XCTestCase {
    func testVolumeReachesOneHundredThirtyLikeTheOtherPlatforms() {
        XCTAssertEqual(InputController.steppedVolume(from: 100, steps: 1, step: 5), 105)
        XCTAssertEqual(InputController.steppedVolume(from: 128, steps: 1, step: 5), 130)
        XCTAssertEqual(InputController.steppedVolume(from: 2, steps: -1, step: 5), 0)
        // A TV stops at 100, like its slider.
        XCTAssertEqual(InputController.steppedVolume(from: 98, steps: 1, step: 5, casting: true), 100)
        XCTAssertEqual(InputController.steppedVolume(from: 100, steps: 1, step: 5, casting: true), 100)
    }
}

final class WheelTargetTests: XCTestCase {
    func testA360VideoZoomsExceptOverTheVolumeControls() {
        XCTAssertEqual(WheelTarget.of(is360: true, command: false, overVolumeControl: false), .zoom)
        XCTAssertEqual(WheelTarget.of(is360: true, command: true, overVolumeControl: false), .zoom)
        XCTAssertEqual(WheelTarget.of(is360: true, command: false, overVolumeControl: true), .volume)
        XCTAssertEqual(WheelTarget.of(is360: true, command: true, overVolumeControl: true), .zoom)
    }

    func testFlatVideoKeepsTheVolume() {
        for command in [false, true] {
            for over in [false, true] {
                XCTAssertEqual(WheelTarget.of(is360: false, command: command, overVolumeControl: over), .volume)
            }
        }
    }
}
