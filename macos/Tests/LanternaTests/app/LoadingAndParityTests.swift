import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// What the window does while a file is asked for, and other behaviour it shares with the Windows app. The player is
/// real but draws and plays nothing; the series features ask recorders, so nothing sleeps and no file steps.
@MainActor
final class LoadingAndParityTests: XCTestCase {
    private var window: PlayerWindow!
    private var controls: ControlsController!
    private var controller: PlayerController!
    private var data: URL!
    private var settings: Settings!
    private var dialogs: [FakeCountdownDialog] = []

    override func setUp() async throws {
        _ = NSApplication.shared
        guard FileManager.default.fileExists(atPath: LibMpv.path) else { throw XCTSkip("libmpv is not installed") }
        data = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-loading-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: data, withIntermediateDirectories: true)
        settings = Settings.forTests { $0.sleepAction = .suspend }
        controller = try player(settings)
        window = PlayerWindow()
        window.setContentSize(NSSize(width: 1000, height: 700))
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 1000, height: 700))
        window.contentView = root
        controls = ControlsController(window: window)
        controls.view.frame = root.bounds
        root.addSubview(controls.view)
        controls.connect(player: controller)
        controls.series.hooks = SeriesHooks(
            now: { 1_000 }, monotonic: { 1 }, settings: { [unowned self] in settings }, saveSettings: { _ in },
            playlist: { nil }, seek: { _, _ in }, pause: {}, setFadeGain: { _ in }, stepToNextFile: { _ in }, quit: {},
            presentCountdown: { [unowned self] text, answer in
                let dialog = FakeCountdownDialog(text: text, answer: answer)
                dialogs.append(dialog)
                return dialog
            })
        controls.fileLoaded(MediaInfo(
            path: "/tmp/a.mkv", duration: 600, title: nil, kind: .video, artist: nil, album: nil, videoWidth: 1920,
            videoHeight: 1080, tracks: [], chapters: [Chapter(title: "Intro", start: 0), Chapter(title: "Story", start: 60)],
            resumePosition: nil, projection: Look360Defaults.flat, insta360MissingTwin: false, insta360MissingLens: false,
            insta360Preview: false, videoRotation: 0))
        controls.localState.path = "/tmp/a.mkv"
        controls.localState.duration = 600
        controls.view.layoutSubtreeIfNeeded()
        controls.showControls()
    }

    override func tearDown() async throws {
        // The series clock stops: the controls can outlive the window inside the player's callbacks.
        controls?.mediaFailed()
        controls?.series.tick()
        controls?.cast.shutdown()
        controls?.speech.shutdown()
        controller?.shutdown()
        if let controls { NotificationCenter.default.removeObserver(controls) }
        window?.close()
        controller = nil
        controls = nil
        window = nil
        if let data { try? FileManager.default.removeItem(at: data) }
        try await Task.sleep(nanoseconds: 150_000_000)
    }

    private func player(_ settings: Settings) throws -> PlayerController {
        let options = [("vo", "null"), ("ao", "null"), ("pause", "yes")].map { MpvOption(key: $0.0, value: $0.1) }
        return try PlayerController(settings: settings) { listener in
            try Player(
                libmpvPath: LibMpv.path, dataDir: data.path, renderApi: false, mpvOptions: options, settings: settings,
                listener: listener)
        }
    }

    private func openMissingFile() {
        controller.open(.single(data.appendingPathComponent("missing.mkv").path), refused: { _ in }, failed: { _ in })
    }

    private func waitUntilSettled() async throws {
        let end = Date().addingTimeInterval(10)
        while controller.loading {
            if Date() > end { return XCTFail("the request never settled") }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    func testTheButtonsGoAndThePhoneHearsWhileAnotherFileIsAskedFor() async throws {
        controls.localState.position = 5
        controls.series.ensureTimer()
        controls.series.tick()
        XCTAssertFalse(controls.view.skipPrompt.isHidden)
        openMissingFile()
        XCTAssertTrue(controls.view.skipPrompt.isHidden)
        XCTAssertTrue(controls.phoneRemote.input().loading)
        try await waitUntilSettled()
        XCTAssertFalse(controls.view.skipPrompt.isHidden, "a refused request brings the button back")
        XCTAssertFalse(controls.phoneRemote.input().loading)
    }

    func testAPowerCountdownIsWithdrawnAsSoonAsAFileIsAskedFor() async throws {
        controls.series.setSleepTimer(.endOfFile)
        controls.series.fileEnded()
        XCTAssertNotNil(controls.series.openQuestion)
        openMissingFile()
        XCTAssertNil(controls.series.openQuestion)
        XCTAssertEqual(dialogs.first?.closedByApp, true)
        try await waitUntilSettled()
    }

    func testKeyboardFocusAndDragsHoldTheControls() {
        XCTAssertFalse(controls.situation().dragging)
        controls.setBarFocus(controls.bar.mute)
        XCTAssertTrue(controls.situation().dragging)
        controls.clearBarFocus()
        XCTAssertFalse(controls.situation().dragging)
        controls.videoDragging = true
        XCTAssertTrue(controls.situation().dragging)
    }

    private func press(_ type: NSEvent.EventType, at point: NSPoint, _ flags: NSEvent.ModifierFlags = []) -> NSEvent {
        NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: flags, timestamp: 0, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0, clickCount: 1, pressure: 1)!
    }

    func testAPressTakesTheKeyboardOffTheBar() {
        for type in [NSEvent.EventType.leftMouseDown, .rightMouseDown] {
            controls.setBarFocus(controls.bar.mute)
            XCTAssertNotNil(controls.handle(press(type, at: NSPoint(x: 500, y: 400))))
            XCTAssertFalse(controls.hasKeyboardFocus)
        }
    }

    func testClosingTheGearWithTheMouseLeavesNoFocusOnTheBar() {
        var state = MenuState()
        state.hasMedia = true
        state.loadId = controls.loadID.map(Int64.init)
        state.audio = [TrackItem(id: 1, label: "A1"), TrackItem(id: 2, label: "A2")]
        controls.gearSource = GearSource(state: { state }, run: { _ in })
        controls.setBarFocus(controls.bar.settings)
        controls.activateBarFocus()
        XCTAssertTrue(controls.gearOpen)
        _ = controls.handle(press(.leftMouseDown, at: NSPoint(x: 100, y: 500)))
        XCTAssertFalse(controls.gearOpen)
        XCTAssertFalse(controls.hasKeyboardFocus)
    }

    func testAControlClickClosingAPanelIsSpentOnlyOverAControl() {
        let button = controls.bar.mute
        let onBar = button.convert(NSPoint(x: button.bounds.midX, y: button.bounds.midY), to: nil)
        for (point, passes) in [(onBar, false), (NSPoint(x: 100, y: 500), true)] {
            controls.toggleSettings()
            XCTAssertTrue(controls.settingsOpen)
            XCTAssertEqual(controls.handle(press(.leftMouseDown, at: point, .control)) != nil, passes)
            XCTAssertFalse(controls.settingsOpen)
        }
    }

    func testTurningTheVolumeDownKeepsTheMute() {
        controls.localState.muted = true
        controls.localState.volume = 50
        controls.bar.volume.onAccessibilityStep?(-1)
        XCTAssertTrue(controls.state.muted)
        XCTAssertEqual(controls.state.volume, 45)
        controls.bar.volume.onAccessibilityStep?(1)
        XCTAssertFalse(controls.state.muted)
    }

    func testTheWheelSetsTheVolumeWithNoFileOpen() throws {
        controls.mediaFailed()
        XCTAssertFalse(controls.hasMedia)
        controls.localState.volume = 50
        let input = InputController(window: window, controls: controls, player: { [unowned self] in controller })
        let wheel = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: 1, wheel2: 0, wheel3: 0))
        let event = try XCTUnwrap(NSEvent(cgEvent: wheel))
        input.scrollWheel(event)
        XCTAssertNotEqual(controls.state.volume, 50)
    }

    func testTheOpenSettingsPanelShowsAChangeMadeElsewhere() async throws {
        controls.toggleSettings()
        let before = try XCTUnwrap(controls.settingsPanel?.panel?.content.scene)
        // Another player's settings stand for the changed ones, so that nothing is written to disk.
        let other = try player(Settings.forTests { $0.clearerDialogue = true })
        defer { other.shutdown() }
        controls.player = other
        controller.onSettingsChanged?()
        XCTAssertNotEqual(controls.settingsPanel?.panel?.content.scene, before)
        // The panel's slide ends before the window goes.
        controls.settingsPanel?.close()
        try await Task.sleep(nanoseconds: 600_000_000)
    }

    func testOnlyAPlainLeftClickIsSpentClosingAPanel() {
        func click(_ type: NSEvent.EventType, _ flags: NSEvent.ModifierFlags = []) -> NSEvent {
            NSEvent.mouseEvent(
                with: type, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: window.windowNumber, context: nil,
                eventNumber: 0, clickCount: 1, pressure: 1)!
        }
        XCTAssertTrue(SettingsController.isSpentByClosing(click(.leftMouseDown)))
        XCTAssertFalse(SettingsController.isSpentByClosing(click(.rightMouseDown)))
        XCTAssertFalse(SettingsController.isSpentByClosing(click(.leftMouseDown, .control)))
    }
}
