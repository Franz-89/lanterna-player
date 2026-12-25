import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// The conversion panel in the real app.
@MainActor
final class ConvertPanelTests: XCTestCase {
    private var app: AppFixture!
    private var folder: URL!

    override func setUpWithError() throws {
        guard FileManager.default.fileExists(atPath: LibMpv.path) else { throw XCTSkip("libmpv is not installed") }
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-convert-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        app = try AppFixture()
        app.window.setContentSize(NSSize(width: 1024, height: 700))
    }

    override func tearDown() {
        app?.close()
        app = nil
        if let folder { try? FileManager.default.removeItem(at: folder) }
    }

    /// Half a second of silence as AIFF: the converter writes WAV, and skips what is WAV already.
    private func song(_ name: String) throws -> URL {
        let samples = 8000
        var data = Data("FORM".utf8)
        func put<T: FixedWidthInteger>(_ value: T) { withUnsafeBytes(of: value.bigEndian) { data.append(contentsOf: $0) } }
        put(UInt32(46 + samples * 2))
        data.append(contentsOf: Data("AIFFCOMM".utf8))
        put(UInt32(18))
        put(UInt16(1))
        put(UInt32(samples))
        put(UInt16(16))
        // 16000 Hz, as the 80-bit number the format asks for.
        put(UInt16(0x400C))
        put(UInt64(0xFA00_0000_0000_0000))
        data.append(contentsOf: Data("SSND".utf8))
        put(UInt32(8 + samples * 2))
        put(UInt32(0))
        put(UInt32(0))
        data.append(Data(count: samples * 2))
        let url = folder.appendingPathComponent(name)
        try data.write(to: url)
        return url
    }

    private func open() throws -> ConvertContentView {
        app.controls.showConvert()
        return try XCTUnwrap(app.controls.convert.panel, "\(app.logged)").content
    }

    private func press(_ keyCode: UInt16, repeating: Bool = false) throws -> Bool {
        let event = try XCTUnwrap(NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: app.window.windowNumber, context: nil,
            characters: " ", charactersIgnoringModifiers: " ", isARepeat: repeating, keyCode: keyCode))
        return try XCTUnwrap(app.controls.settingsPanel).handleKey(event)
    }

    func testEscapeClosesAndSpaceStaysThePlayersUntilTheFocusShows() throws {
        _ = try open()
        XCTAssertTrue(app.controls.settingsOpen)
        XCTAssertFalse(try press(49))
        XCTAssertTrue(try press(48))
        XCTAssertNotNil(app.controls.convert.panel?.content.shown.focus)
        XCTAssertTrue(try press(53))
        XCTAssertFalse(app.controls.settingsOpen)
    }

    func testAnotherPanelTakesItsPlace() throws {
        _ = try open()
        app.controls.showAbout()
        XCTAssertNil(app.controls.convert.panel)
        _ = try open()
        XCTAssertEqual(app.controls.settingsPanel?.convertOpen, true)
    }

    func testItsPartsAreDrawnAndDescribed() throws {
        let content = try open()
        app.controls.convert.drop([try song("a.aiff")])
        XCTAssertTrue(AppFixture.wait { content.shown.parts.contains { $0.id == "part Convert" } }, "\(content.shown)")
        let elements = try XCTUnwrap(content.accessibilityChildren() as? [ConvertElement])
        XCTAssertEqual(elements.first?.accessibilityRole(), .button)
        XCTAssertTrue(elements.contains { $0.accessibilityRole() == .radioButton })
        XCTAssertFalse(elements.contains { ($0.accessibilityLabel() ?? "").isEmpty })
        let picture = try XCTUnwrap(content.bitmapImageRepForCachingDisplay(in: content.bounds))
        content.cacheDisplay(in: content.bounds, to: picture)
        if let directory = ProcessInfo.processInfo.environment["LANTERNA_TEST_PICTURES"] {
            try picture.representation(using: .png, properties: [:])?
                .write(to: URL(fileURLWithPath: directory).appendingPathComponent("convert.png"))
        }
    }

    func testOverThePanelADropIsAddedAndOnlyWhatItTakes() throws {
        _ = try open()
        let convert = app.controls.convert
        let panel = try XCTUnwrap(convert.panel)
        panel.layoutSubtreeIfNeeded()
        let onPanel = panel.convert(NSPoint(x: panel.bounds.midX, y: panel.bounds.midY), to: nil)
        XCTAssertTrue(AppFixture.wait { convert.covers(panel.convert(NSPoint(x: panel.bounds.midX, y: panel.bounds.midY), to: nil)) })
        XCTAssertFalse(convert.covers(NSPoint(x: 10, y: onPanel.y)))
        XCTAssertTrue(convert.takes([try song("a.aiff")]))
        XCTAssertFalse(convert.takes([folder.appendingPathComponent("a.srt")]))
    }

    func testAChosenFormatIsSaved() throws {
        guard FfmpegLocator.find() != nil else { throw XCTSkip("no ffmpeg here") }
        let content = try open()
        app.controls.convert.drop([try song("a.aiff")])
        func format() -> ConvertScenePart? { content.shown.parts.first { $0.id.hasPrefix("part Format(Audio") } }
        XCTAssertTrue(AppFixture.wait(timeout: 30) { format() != nil }, "\(content.shown)")
        XCTAssertTrue(app.controls.convert.press(part: try XCTUnwrap(format()).id))
        XCTAssertEqual(app.controls.player?.settings?.convertAudio.hasPrefix("wav:"), true)
    }

    func testASongIsConvertedBesideItWithTheMacAwake() throws {
        guard FfmpegLocator.find() != nil else { throw XCTSkip("no ffmpeg here") }
        let content = try open()
        let convert = app.controls.convert
        convert.drop([try song("a.aiff")])
        XCTAssertTrue(
            AppFixture.wait(timeout: 30) { content.shown.parts.contains { $0.id == "part Convert" && $0.enabled } }, "\(content.shown)")
        app.announcedForget()
        XCTAssertTrue(convert.press(part: "part Convert"))
        let made = folder.appendingPathComponent("a.wav")
        XCTAssertTrue(AppFixture.wait(timeout: 30) { content.shown.parts.contains { $0.id == "part ShowFolder" } }, "\(content.shown)")
        XCTAssertTrue(FileManager.default.fileExists(atPath: made.path))
        XCTAssertTrue(AppFixture.wait { !convert.isAwake })
        XCTAssertFalse(app.announced.isEmpty)
        XCTAssertTrue(app.delegate.windowShouldClose(app.window))
    }

    func testTheStartScreenHasBothButtonsSideBySide() {
        func buttons(in view: NSView) -> [EmptyButton] {
            view.subviews.flatMap { ($0 as? EmptyButton).map { [$0] } ?? buttons(in: $0) }
        }
        let found = buttons(in: app.delegate.empty)
        XCTAssertEqual(found.map { $0.accessibilityLabel() }, [Strings.openFile, Strings.text(.convert)])
        XCTAssertEqual(found.first?.frame.minY, found.last?.frame.minY)
        XCTAssertLessThan(found.first?.frame.maxX ?? 0, found.last?.frame.minX ?? 0)
    }
}
