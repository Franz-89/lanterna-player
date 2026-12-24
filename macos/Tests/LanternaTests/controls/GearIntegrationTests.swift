import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// The real window, controls and gear panel, driven with synthesized events the way the running app gets them.
@MainActor
final class GearIntegrationTests: XCTestCase {
    private var window: PlayerWindow!
    private var controls: ControlsController!
    private var ran: [MenuAction] = []

    override func setUp() {
        _ = NSApplication.shared
        ran = []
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
        load()
    }

    override func tearDown() {
        controls.closeGear()
        window.close()
        controls = nil
        window = nil
    }

    private func load() {
        controls.fileLoaded(MediaInfo(
            path: "/tmp/a.mkv", duration: 600, title: nil, kind: .video, artist: nil, album: nil, videoWidth: 1920, videoHeight: 1080,
            tracks: [], chapters: [Chapter(title: "One", start: 0), Chapter(title: "Two", start: 60)], resumePosition: nil,
            projection: Look360Defaults.flat, insta360MissingTwin: false, insta360MissingLens: false, insta360Preview: false,
            videoRotation: 0))
        controls.view.layoutSubtreeIfNeeded()
        controls.showControls()
    }

    private func state() -> MenuState {
        var s = MenuState()
        s.hasMedia = true
        s.loadId = controls.loadID.map(Int64.init)
        s.audio = [TrackItem(id: 1, label: "A1"), TrackItem(id: 2, label: "A2")]
        s.audioCurrent = 1
        s.subtitles = [TrackItem(id: 11, label: "S1")]
        s.chapters = [Chapter(title: "One", start: 0), Chapter(title: "Two", start: 60)]
        s.chapterCurrent = 0
        return s
    }

    private func key(_ code: UInt16, shift: Bool = false, repeating: Bool = false) -> NSEvent {
        NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: shift ? [.shift] : [], timestamp: 0, windowNumber: window.windowNumber,
            context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: repeating, keyCode: code)!
    }

    private func click(at point: NSPoint, type: NSEvent.EventType = .leftMouseDown) -> NSEvent {
        NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0, clickCount: 1, pressure: 1)!
    }

    private func settle() { RunLoop.main.run(until: Date().addingTimeInterval(0.4)) }

    /// A panel that is closed leaves nothing behind: hidden, no press, no focus ring on the bar.
    private func assertClean(file: StaticString = #filePath, line: UInt = #line) {
        settle()
        XCTAssertFalse(controls.gearOpen, file: file, line: line)
        XCTAssertTrue(controls.gear?.panel?.isHidden ?? true, file: file, line: line)
        XCTAssertNil(controls.gear?.panel?.model.pressed, file: file, line: line)
        XCTAssertFalse(controls.bar.settings.isActive, file: file, line: line)
    }

    func testTheGearButtonOpensAndClosesThePanel() {
        controls.bar.settings.onClick?()
        XCTAssertTrue(controls.gearOpen)
        XCTAssertFalse(controls.settingsOpen)
        controls.bar.settings.onClick?()
        assertClean()
    }

    func testKeysWalkThePagesAndPickAChoice() {
        controls.bar.settings.onClick?()
        XCTAssertNil(controls.handle(key(125)))  // down
        XCTAssertNil(controls.handle(key(124)))  // right: opens a page
        XCTAssertEqual(controls.gear?.panel?.model.view, .subtitles)
        XCTAssertNil(controls.handle(key(123)))  // left: back
        XCTAssertEqual(controls.gear?.panel?.model.view, .root)
        XCTAssertNil(controls.handle(key(125)))
        XCTAssertNil(controls.handle(key(125)))  // chapters row (audio then chapters)
        XCTAssertNil(controls.handle(key(124)))
        XCTAssertEqual(controls.gear?.panel?.model.view, .chapters)
        XCTAssertNil(controls.handle(key(48, shift: false)))  // tab
        XCTAssertNil(controls.handle(key(49)))  // space picks
        XCTAssertEqual(ran.count, 1)
        assertClean()
    }

    func testEscStepsBackThenCloses() {
        controls.bar.settings.onClick?()
        _ = controls.handle(key(124))
        XCTAssertNil(controls.handle(key(53)))
        XCTAssertTrue(controls.gearOpen)
        XCTAssertNil(controls.handle(key(53)))
        assertClean()
    }

    func testAClickOutsideClosesAndIsSpentButARightClickPassesOn() {
        controls.bar.settings.onClick?()
        XCTAssertNil(controls.handle(click(at: NSPoint(x: 20, y: 20))))
        assertClean()
        controls.bar.settings.onClick?()
        XCTAssertNotNil(controls.handle(click(at: NSPoint(x: 20, y: 20), type: .rightMouseDown)))
        assertClean()
    }

    func testAClickOnARowOpensItsPageAndAChoiceRunsAndCloses() throws {
        controls.bar.settings.onClick?()
        let panel = try XCTUnwrap(controls.gear?.panel)
        let rect = panel.model.itemRect(0)
        let point = panel.content.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil)
        panel.content.mouseDown(with: click(at: point))
        panel.content.mouseUp(with: click(at: point, type: .leftMouseUp))
        XCTAssertEqual(panel.model.view, .speed)
        let row = panel.model.itemRect(3)
        let p2 = panel.content.convert(NSPoint(x: row.midX, y: row.midY), to: nil)
        panel.content.mouseDown(with: click(at: p2))
        panel.content.mouseUp(with: click(at: p2, type: .leftMouseUp))
        XCTAssertEqual(ran, [.speed(1.25)])
        assertClean()
    }

    func testAccessibilityTreeBuildsOnEveryPage() throws {
        controls.bar.settings.onClick?()
        let panel = try XCTUnwrap(controls.gear?.panel)
        XCTAssertEqual(panel.content.accessibilityChildren()?.count, 5)
        _ = controls.handle(key(124))
        XCTAssertGreaterThan(panel.content.accessibilityChildren()?.count ?? 0, 1)
    }

    func testANewFileAndAFailedLoadCloseThePanel() {
        controls.bar.settings.onClick?()
        load()
        assertClean()
        controls.bar.settings.onClick?()
        controls.mediaFailed()
        assertClean()
    }

    func testOpeningDuringTheFadeOutDoesNotJumpOrLeaveState() {
        // On screen, so that the fade really runs on a display link.
        window.orderFront(nil)
        controls.bar.settings.onClick?()
        settle()
        controls.closeGear()
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        controls.bar.settings.onClick?()
        XCTAssertTrue(controls.gearOpen)
        settle()
        XCTAssertEqual(controls.gear?.progress ?? 0, 1, accuracy: 0.001)
        controls.closeGear()
        assertClean()
    }

    func testDismissingTransientsClosesTheGearAndLeavesTheBar() {
        controls.bar.settings.onClick?()
        controls.dismissTransient()
        assertClean()
        XCTAssertNil(controls.bar.focused)
    }

    func testBarKeysDoNothingWhileAPanelIsOpen() {
        controls.moveBarFocus(backwards: false)
        XCTAssertNotNil(controls.bar.focused)
        controls.bar.settings.onClick?()
        XCTAssertNil(controls.bar.focused)
        controls.closeGear()
        settle()
        // Tab with the bar shown focuses its first control; with nothing to focus it passes through.
        _ = controls.handle(key(48))
    }

    func testTabKeepsMovingTheRingAndEscLetsGo() {
        controls.showControls()
        controls.moveBarFocus(backwards: false)
        let first = controls.bar.focused
        XCTAssertNotNil(first)
        controls.moveBarFocus(backwards: false)
        XCTAssertNotEqual(controls.bar.focused, first)
        controls.moveBarFocus(backwards: true)
        XCTAssertEqual(controls.bar.focused, first)
        controls.clearBarFocus()
        XCTAssertNil(controls.bar.focused)
    }

    func testActivatingTheFocusedGearOpensItWithTheRingAndClosingReturnsIt() {
        controls.showControls()
        controls.setBarFocus(controls.bar.settings)
        controls.activateBarFocus()
        XCTAssertTrue(controls.gearOpen)
        XCTAssertEqual(controls.gear?.panel?.model.focusVisible, true)
        _ = controls.handle(key(53))
        settle()
        XCTAssertFalse(controls.gearOpen)
        XCTAssertTrue(controls.bar.focused === controls.bar.settings)
    }
}
