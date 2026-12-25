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
