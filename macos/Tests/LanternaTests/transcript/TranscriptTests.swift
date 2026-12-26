import LanternaCore
import XCTest
@testable import Lanterna

final class TranscriptTests: XCTestCase {
    private let area = NSRect(x: 0, y: 0, width: 1440, height: 875)

    func testClosedWindowKeepsItsHeight() {
        let current = NSRect(x: 100, y: 500, width: 660, height: 188)
        let frame = AudioGeometry.frame(current: current, titleBar: 28, requestedWidth: 660, area: area)
        XCTAssertEqual(frame, current)
        let limits = AudioGeometry.heightLimits(titleBar: 28, area: area, panelOpen: false)
        XCTAssertEqual(limits.min, 188)
        XCTAssertEqual(limits.max, 188)
    }

    func testOpenPanelStaysOnScreen() {
        // Near the lower edge there is no room below: the window grows and moves up.
        let low = NSRect(x: 100, y: 10, width: 660, height: 188)
        let frame = AudioGeometry.frame(current: low, titleBar: 28, requestedWidth: 660, area: area, panel: 320)
        XCTAssertEqual(frame, NSRect(x: 100, y: 0, width: 660, height: 508))
        // Higher up the top edge stays.
        let high = NSRect(x: 100, y: 600, width: 660, height: 188)
        let grown = AudioGeometry.frame(current: high, titleBar: 28, requestedWidth: 660, area: area, panel: 320)
        XCTAssertEqual(grown.maxY, high.maxY)
        // A panel taller than the screen takes the room there is.
        let tall = AudioGeometry.frame(current: high, titleBar: 28, requestedWidth: 660, area: area, panel: 5000)
        XCTAssertEqual(tall.height, area.height)
        XCTAssertEqual(tall.minY, area.minY)
        let limits = AudioGeometry.heightLimits(titleBar: 28, area: area, panelOpen: true)
        XCTAssertEqual(limits.min, 188 + Theme.audioPanelMinH)
        XCTAssertEqual(limits.max, area.height)
    }

    func testThePanelHeightIsRemembered() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-panel-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let remembered = RememberedPanelHeight(directory: dir)
        XCTAssertNil(remembered.height())
        remembered.save(400)
        remembered.flush()
        XCTAssertEqual(RememberedPanelHeight(directory: dir).height(), 400)
    }

    @MainActor
    func testThePanelSizesAZoomedWindow() throws {
        _ = NSApplication.shared
        let window = PlayerWindow()
        defer { window.close() }
        window.restoredFrame = nil
        window.setFrame(NSRect(x: 100, y: 100, width: 800, height: 500), display: false)
        window.setLayout(.compact)
        let closed = window.contentMinSize.height
        XCTAssertEqual(window.contentMaxSize.height, closed)
        // With one height only, a window as wide as the screen is a zoomed one.
        window.zoom(nil)
        try XCTSkipUnless(window.isZoomed, "the window does not zoom here")
        window.setAudioPanel(open: true)
        XCTAssertGreaterThan(window.contentMaxSize.height, window.contentMinSize.height)
        XCTAssertGreaterThan(window.frame.height, closed)
        window.zoom(nil)
        window.setAudioPanel(open: false)
        XCTAssertEqual(window.contentMaxSize.height, closed)
        XCTAssertEqual(window.contentMinSize.height, closed)
        XCTAssertEqual(window.frame.height, closed, accuracy: 0.5)
    }

    /// The real app with an audio file: after a press on the panel the keys are the player's again.
    @MainActor
    func testAPressLeavesTheKeysToThePlayer() throws {
        guard FileManager.default.fileExists(atPath: LibMpv.path) else { throw XCTSkip("libmpv is not installed") }
        let app = try AppFixture()
        defer { app.close() }
        let sound = app.home.appendingPathComponent("silence.wav")
        try silence().write(to: sound)
        app.delegate.open(.single(sound.path))
        XCTAssertTrue(AppFixture.wait(timeout: 15) { app.controls.hasMedia })
        app.controls.toggleAudioPanel()
        // A Mac without the engine has no button to give the keyboard to.
        guard AppFixture.wait(timeout: 10, { app.controls.transcript.enter(backwards: false) }) else {
            throw XCTSkip("the panel has nothing to focus here")
        }
        let space = try XCTUnwrap(NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: app.window.windowNumber, context: nil,
            characters: " ", charactersIgnoringModifiers: " ", isARepeat: false, keyCode: 49))
        // An empty place of the panel.
        app.controls.transcript.press(at: CGPoint(x: 2, y: 2))
        app.controls.transcript.release(at: CGPoint(x: 2, y: 2))
        XCTAssertNil(app.controls.view.transcript.snapshot?.focus)
        XCTAssertFalse(app.controls.transcript.handleKey(space))
    }

    /// Two seconds of silence as a WAV file.
    private func silence() -> Data {
        var data = Data()
        func text(_ value: String) { data.append(contentsOf: Array(value.utf8)) }
        func long(_ value: UInt32) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        func short(_ value: UInt16) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        text("RIFF")
        long(36 + 32_000)
        text("WAVEfmt ")
        long(16)
        short(1)
        short(1)
        long(8_000)
        long(16_000)
        short(2)
        short(16)
        text("data")
        long(32_000)
        data.append(Data(count: 32_000))
        return data
    }

    @MainActor
    func testThePanelSitsUnderThePlayer() {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 660, height: 508), styleMask: [.titled], backing: .buffered, defer: true)
        let controls = ControlsView()
        controls.frame = NSRect(x: 0, y: 0, width: 660, height: 508)
        window.contentView?.addSubview(controls)
        let audio = mediaProfile(kind: .audio, duration: 0, image: nil)
        controls.setLayout(audio.layout, bar: audio.bar, fullScreen: false, topInset: 28)
        XCTAssertTrue(controls.transcript.isHidden)
        controls.setAudioPanel(open: true)
        XCTAssertFalse(controls.transcript.isHidden)
        XCTAssertEqual(controls.transcript.frame, CGRect(x: 0, y: 188, width: 660, height: 320))
        XCTAssertLessThanOrEqual(controls.barFrame().maxY, 188, "the bar stays with the player")
        controls.setLayout(audio.layout, bar: audio.bar, fullScreen: true, topInset: 0)
        XCTAssertTrue(controls.transcript.isHidden, "not in full screen")
    }

    func testTheLanguageButtonSaysWhatItIsWhereItFits() {
        let button = TranscriptButton(
            part: .language, frame: LayoutRect(x: 0, y: 0, width: 100, height: 32), title: "Spoken language", enabled: true,
            on: false, whyOff: nil)
        let chosen = TranscriptWords.chosen("it")
        XCTAssertEqual(TranscriptWords.name(button, spoken: "it"), "Spoken language: \(chosen)")
        XCTAssertEqual(TranscriptWords.drawn(button, spoken: "it", room: 1000), "Spoken language: \(chosen)")
        XCTAssertEqual(TranscriptWords.drawn(button, spoken: "it", room: 10), chosen)
    }

    func testAMeasuredLineGrowsWhenItWraps() {
        let measurer = TranscriptMeasurer()
        let one = measurer.measure(text: "Hello", width: 400)
        let long = String(repeating: "Hello there ", count: 20)
        XCTAssertGreaterThan(measurer.measure(text: long, width: 200), one * 2)
    }
}
