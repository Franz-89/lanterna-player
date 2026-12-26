import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// The real window, controls and gear panel with the second subtitle and the synchronization, driven the way the
/// running app gets events. The core is not running here: what is checked is what the window does with its answers.
@MainActor
final class SubtitleIntegrationTests: XCTestCase {
    private var window: PlayerWindow!
    private var controls: ControlsController!
    private var ran: [MenuAction] = []
    private var secondary: Int64?

    override func setUp() {
        _ = NSApplication.shared
        ran = []
        secondary = nil
        window = PlayerWindow()
        window.setContentSize(NSSize(width: 1000, height: 700))
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 1000, height: 700))
        window.contentView = root
        controls = ControlsController(window: window)
        controls.view.frame = root.bounds
        root.addSubview(controls.view)
        controls.gearSource = GearSource(
            state: { [unowned self] in self.state() },
            run: { [unowned self] in self.ran.append($0) })
        controls.fileLoaded(MediaInfo(
            path: "/tmp/a.mkv", duration: 600, title: nil, kind: .video, artist: nil, album: nil, videoWidth: 1920, videoHeight: 1080,
            tracks: [
                Track(id: 1, kind: .audio, title: nil, lang: "eng", codec: "aac", default: true, forced: false, external: false, albumart: false),
                Track(id: 11, kind: .subtitle, title: nil, lang: "eng", codec: "subrip", default: true, forced: false, external: false, albumart: false),
                Track(id: 12, kind: .subtitle, title: nil, lang: "ita", codec: "subrip", default: false, forced: false, external: false, albumart: false),
            ], chapters: [], resumePosition: nil, projection: Look360Defaults.flat, insta360MissingTwin: false,
            insta360MissingLens: false, insta360Preview: false, videoRotation: 0))
        controls.view.layoutSubtreeIfNeeded()
        controls.showControls()
    }

    override func tearDown() {
        controls.closeGear()
        window.close()
        controls = nil
        window = nil
    }

    private func state() -> MenuState {
        var s = MenuState()
        s.hasMedia = true
        s.loadId = controls.loadID.map(Int64.init)
        s.subtitles = [TrackItem(id: 11, label: "English"), TrackItem(id: 12, label: "Italian")]
        s.subtitleCurrent = 11
        s.secondary = SecondaryMenuState(current: secondary, original: nil, delay: 0, position: nil)
        return s
    }

    private func click(at point: NSPoint, type: NSEvent.EventType = .leftMouseDown) -> NSEvent {
        NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0, clickCount: 1, pressure: 1)!
    }

    private func clickRow(_ index: Int, in panel: GearPanelView) {
        let rect = panel.model.itemRect(index)
        let point = panel.content.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil)
        panel.content.mouseDown(with: click(at: point))
        panel.content.mouseUp(with: click(at: point, type: .leftMouseUp))
    }

    private func settle() { RunLoop.main.run(until: Date().addingTimeInterval(0.4)) }

    // MARK: The gear panel

    func testTheSecondSubtitleRowOpensItsPageAndAChoiceRunsAndBackReturns() throws {
        controls.bar.settings.onClick?()
        let panel = try XCTUnwrap(controls.gear?.panel)
        clickRow(1, in: panel)  // Subtitles
        XCTAssertEqual(panel.model.view, .subtitles)
        let second = panel.model.items.firstIndex { $0.target == .secondarySubtitles }
        clickRow(try XCTUnwrap(second), in: panel)
        XCTAssertEqual(panel.model.view, .secondarySubtitles)
        // Off and the track that is not the first one.
        XCTAssertEqual(panel.model.items.map(\.label), [Strings.subtitlesNone, "Italian"])
        XCTAssertEqual(panel.model.items[0].checkedState, true)
        XCTAssertEqual(panel.accessibilityChildren()?.isEmpty, false)
        clickRow(1, in: panel)
        XCTAssertEqual(ran, [.secondarySubtitle(12)])
        settle()
        XCTAssertFalse(controls.gearOpen)
    }

    func testThePageGivesWayWhenThereIsNothingLeftToShowAsSecond() throws {
        controls.bar.settings.onClick?()
        let panel = try XCTUnwrap(controls.gear?.panel)
        clickRow(1, in: panel)
        clickRow(panel.model.items.firstIndex { $0.target == .secondarySubtitles }!, in: panel)
        XCTAssertEqual(panel.model.view, .secondarySubtitles)
        // The file's other track goes away while the page is open.
        secondary = nil
        let before = state
        controls.gearSource = GearSource(
            state: { [unowned self] in var s = before(); s.subtitles = [s.subtitles[0]]; _ = self; return s },
            run: { _ in })
        controls.refreshGear(force: true)
        XCTAssertEqual(panel.model.view, .subtitles)
    }

    // MARK: The pill and the run

    func testTheRunShowsItsPercentageInThePillAndEndsOnARefusal() {
        let sync = controls.subtitleSync
        XCTAssertNil(sync.progress)
        sync.beginRun(path: "/tmp/a.mkv")
        XCTAssertEqual(sync.progress, 0)
        XCTAssertEqual(controls.syncWorkingText, Strings.format(.subtitleSyncProgress, ["percent": "0"]))
        XCTAssertEqual(controls.syncMenuState.progress, 0)
        sync.progress(run: 0, percent: 40)
        settle()
        XCTAssertEqual(sync.progress, 40)
        XCTAssertEqual(controls.syncWorkingText, Strings.format(.subtitleSyncProgress, ["percent": "40"]))
        // The entry of the menu turns into the way to cancel it.
        let entries = MenuModel.part(.subtitles, { var s = state(); s.subtitleSync = controls.syncMenuState; return s }())
        XCTAssertTrue(entries.contains { $0.title == Strings.format(.subtitleSyncCancel, ["percent": "40"]) })
        sync.finished(outcome: .refused(reason: .noSpeech))
        settle()
        XCTAssertNil(sync.progress)
        XCTAssertNil(controls.syncWorkingText)
    }

    func testAnswersOfAnotherFileOrAfterTheEndAreDropped() {
        let sync = controls.subtitleSync
        sync.progress(run: 0, percent: 50)
        sync.finished(outcome: .done(shiftMs: -2500, variable: false, losesStyling: false))
        settle()
        XCTAssertNil(sync.progress, "nothing runs: nothing shown")
        XCTAssertNil(controls.syncWorkingText)
        sync.beginRun(path: "/tmp/other.mkv")
        sync.progress(run: 0, percent: 50)
        settle()
        XCTAssertEqual(sync.progress, 0, "the run belongs to another file")
        sync.tracksChanged()
        settle()
        XCTAssertNil(sync.progress)
    }

    func testAPercentageOfAnEarlierRunOfTheSameFileIsDropped() {
        let sync = controls.subtitleSync
        sync.beginRun(path: "/tmp/a.mkv")
        sync.progress(run: 7, percent: 50)
        settle()
        XCTAssertEqual(sync.progress, 0, "the core numbered another run")
    }

    func testANewFileCancelsTheRunAndForgetsTheSecondSubtitleSettings() {
        controls.subtitleSync.beginRun(path: "/tmp/a.mkv")
        controls.secondaryDelay = 0.5
        controls.canUndoSync = true
        controls.mediaFailed()
        settle()
        XCTAssertNil(controls.subtitleSync.progress)
        XCTAssertEqual(controls.secondaryDelay, 0)
        XCTAssertFalse(controls.canUndoSync)
    }

    func testStartingAndUndoingWithoutACoreDoNothing() {
        controls.subtitleSync.toggle()
        XCTAssertNil(controls.subtitleSync.progress)
        controls.subtitleSync.undo()
        controls.chooseSecondarySubtitle(12)
        controls.changeSecondaryDelay(step: 50)
        controls.changeSecondaryPosition(80)
        controls.toggleOriginalSubtitle(12)
        XCTAssertFalse(controls.subtitleSync.isRunning)
    }

    // MARK: Review

    func testStoppingForCastingEndsTheRunSilently() {
        controls.subtitleSync.beginRun(path: "/tmp/a.mkv")
        controls.stopSubtitleSync()
        settle()
        XCTAssertNil(controls.subtitleSync.progress)
        XCTAssertNil(controls.syncWorkingText)
    }

    func testOnlyAReadyResultMarksTheSubtitleAsTheUsersChoice() {
        let sync = controls.subtitleSync
        sync.beginRun(path: "/tmp/a.mkv")
        sync.cancel(announce: true)
        XCTAssertEqual(sync.userChoices, 0, "a cancelled run")
        sync.beginRun(path: "/tmp/a.mkv")
        sync.finished(outcome: .refused(reason: .poorMatch))
        settle()
        XCTAssertEqual(sync.userChoices, 0, "a refused run")
        sync.beginRun(path: "/tmp/a.mkv")
        sync.ready()
        settle()
        XCTAssertEqual(sync.userChoices, 1)
    }

    func testACancelAtTheLastMomentStillShowsWhatThePlayerHas() {
        let sync = controls.subtitleSync
        sync.beginRun(path: "/tmp/a.mkv")
        sync.cancel(announce: false)
        XCTAssertNil(sync.progress)
        // The core had already selected the synchronized track: the window is told and shows it.
        sync.finished(outcome: .done(shiftMs: -2500, variable: false, losesStyling: false))
        settle()
        XCTAssertNil(sync.progress)
        XCTAssertNil(controls.syncWorkingText)
        XCTAssertTrue(controls.view.osd.isActive, "the result is announced")
    }

    func testWithoutRoomForThePillTheProgressComesAsANotice() {
        let sync = controls.subtitleSync
        sync.beginRun(path: "/tmp/a.mkv")
        XCTAssertFalse(controls.view.osd.isActive, "the pill shows it")
        XCTAssertTrue(controls.view.working.hasRoom, "a normal window has room")
        sync.cancel(announce: false)
        settle()
        // A window too small for the strip.
        window.setContentSize(NSSize(width: 300, height: 160))
        controls.view.frame = NSRect(x: 0, y: 0, width: 300, height: 160)
        controls.view.layoutSubtreeIfNeeded()
        XCTAssertFalse(controls.view.working.hasRoom)
        sync.beginRun(path: "/tmp/a.mkv")
        XCTAssertTrue(controls.view.osd.isActive, "the percentage is a notice")
    }
}
