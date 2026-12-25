import XCTest
import LanternaCore
@testable import Lanterna

final class KeyMapTests: XCTestCase {
    private func action(_ code: UInt16, _ chars: String? = nil, _ mods: NSEvent.ModifierFlags = []) -> Command? {
        KeyMap.command(keyCode: code, characters: chars, modifiers: mods)
    }

    func testLetters() {
        XCTAssertEqual(action(40, "k"), .togglePause)
        XCTAssertEqual(action(3, "f"), .toggleFullscreen)
        XCTAssertEqual(action(34, "i"), .togglePip)
        XCTAssertEqual(action(34, "I"), .togglePip)
        XCTAssertNil(action(34, "i", [.command]))
        XCTAssertEqual(action(38, "j"), .seekSecs(-10))
        XCTAssertEqual(action(37, "l"), .seekSecs(10))
        XCTAssertEqual(action(46, "m"), .toggleMute)
        XCTAssertEqual(action(45, "n"), .nextFile)
        XCTAssertEqual(action(35, "p"), .previousFile)
        XCTAssertEqual(action(1, "s"), .cycleSubtitles)
        XCTAssertEqual(action(0, "a"), .cycleAudio)
        XCTAssertEqual(action(0, "A"), .cycleAudio, "caps lock")
    }

    func testArrowsReturnAndEscape() {
        XCTAssertEqual(action(KeyMap.left), .seekStep(-1))
        XCTAssertEqual(action(KeyMap.right, nil, [.function, .numericPad]), .seekStep(1))
        XCTAssertEqual(action(KeyMap.up), .volumeStep(1))
        XCTAssertEqual(action(KeyMap.down), .volumeStep(-1))
        XCTAssertEqual(action(KeyMap.left, nil, .shift), .frameOrMinute(-1))
        XCTAssertEqual(action(KeyMap.right, nil, .shift), .frameOrMinute(1))
        XCTAssertEqual(action(KeyMap.returnKey), .toggleFullscreen)
        XCTAssertEqual(action(KeyMap.escape), .leaveFullscreen)
    }

    func testOtherModifiersAndKeysAreNotOurs() {
        XCTAssertNil(action(46, "m", .command), "⌘M is Minimize")
        XCTAssertNil(action(3, "f", [.command, .control]))
        XCTAssertNil(action(1, "s", [.command, .shift]))
        XCTAssertNil(action(0, "a", .option))
        XCTAssertEqual(action(1, "S", .shift), .cycleSubtitles, "⇧ does not matter to a letter without a row of its own")
        XCTAssertNil(action(12, "q"))
        XCTAssertNil(action(0, "ab"))
    }

    func testDigitsSeekToATenthOfTheFile() {
        for digit in 0...9 { XCTAssertEqual(action(18, String(digit)), .seekPercent(UInt8(digit))) }
        XCTAssertNil(action(18, "!", .shift))
        XCTAssertNil(action(18, "1", .command))
        XCTAssertNil(action(18, "1", .option))
    }

    func testCommaAndPeriodStepOneFrame() {
        XCTAssertEqual(action(43, ","), .frameStep(-1))
        XCTAssertEqual(action(47, "."), .frameStep(1))
        XCTAssertNil(action(43, ",", .command), "⌘, is Settings")
    }

    func testShiftedCommaAndPeriodChangeTheSpeed() {
        XCTAssertEqual(action(43, "<", .shift), .speedStep(-1))
        XCTAssertEqual(action(47, ">", .shift), .speedStep(1))
        XCTAssertEqual(action(43, ",", .shift), .speedStep(-1), "layouts that report the unshifted key")
        XCTAssertEqual(action(47, ".", .shift), .speedStep(1))
    }

    func testCTogglesSubtitles() {
        XCTAssertEqual(action(8, "c"), .toggleSubtitles)
        XCTAssertEqual(action(8, "C"), .toggleSubtitles, "caps lock")
        XCTAssertNil(action(8, "c", .command))
    }

    func testOnlySeekingAndVolumeRepeat() {
        XCTAssertTrue(commandRepeats(command: .seekStep(1)))
        XCTAssertTrue(commandRepeats(command: .volumeStep(-1)))
        XCTAssertTrue(commandRepeats(command: .seekSecs(10)))
        XCTAssertFalse(commandRepeats(command: .toggleMute))
        XCTAssertFalse(commandRepeats(command: .toggleFullscreen))
        XCTAssertFalse(commandRepeats(command: .nextFile))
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
            WindowSizing.fitted(video: NSSize(width: 960, height: 540), in: NSSize(width: 2056, height: 1150), fraction: 0.9, enlarge: false),
            NSSize(width: 960, height: 540))
        XCTAssertEqual(
            WindowSizing.fitted(video: NSSize(width: 960, height: 540), in: NSSize(width: 800, height: 600), fraction: 0.9, enlarge: false),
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
        XCTAssertEqual(volumeChange(current: 100, steps: 1, step: 5, casting: false).volume, 105)
        XCTAssertEqual(volumeChange(current: 128, steps: 1, step: 5, casting: false).volume, 130)
        XCTAssertEqual(volumeChange(current: 2, steps: -1, step: 5, casting: false).volume, 0)
        // Up unmutes, down does not.
        XCTAssertTrue(volumeChange(current: 100, steps: 1, step: 5, casting: false).unmute)
        XCTAssertFalse(volumeChange(current: 100, steps: -1, step: 5, casting: false).unmute)
        // A TV stops at 100, like its slider.
        XCTAssertEqual(volumeChange(current: 98, steps: 1, step: 5, casting: true).volume, 100)
        XCTAssertEqual(volumeChange(current: 100, steps: 1, step: 5, casting: true).volume, 100)
    }
}
