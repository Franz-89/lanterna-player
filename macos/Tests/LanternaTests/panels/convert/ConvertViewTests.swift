import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// The view of the panel over a real converter, and what stands around it: none of this needs the player, libmpv or
/// ffmpeg.
@MainActor
final class ConvertViewTests: XCTestCase {
    private final class Host: ConvertHost, @unchecked Sendable {
        func noteHeight(text: String, width: Double) -> Double {
            Double(PhotoEditText.noteHeight(text, width: CGFloat(width)))
        }

        func changed() {}
    }

    private final class Input: ConvertPanelInput {
        var pressed: [String] = []
        func panelPointerMoved(to point: CGPoint, inside: Bool) {}
        func panelPressed(at point: CGPoint) {}
        func panelReleased(at point: CGPoint) {}
        func panelScrolled(by points: CGFloat) {}
        func press(part: String) -> Bool {
            pressed.append(part)
            return true
        }
        func focus(part: String) -> Bool { true }
    }

    private var folder: URL!
    private var converter: Converter!

    override func setUpWithError() throws {
        _ = NSApplication.shared
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-convert-view-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        Strings.handOverTexts()
        converter = Converter(
            libmpvPath: folder.appendingPathComponent("no-libmpv").path, ffmpegPath: nil, cacheDir: folder.path,
            settings: .forTests(), host: Host())
        converter.open(current: nil, height: 776, keyboard: false)
    }

    override func tearDown() {
        converter?.shutdown()
        converter = nil
        if let folder { try? FileManager.default.removeItem(at: folder) }
    }

    private func scene() throws -> ConvertScene { try XCTUnwrap(converter.scene()) }

    private func addSong() throws {
        let song = folder.appendingPathComponent("a.mp3")
        try Data("x".utf8).write(to: song)
        converter.add(paths: [song.path])
    }

    func testThePanelIsPaintedAndDescribed() throws {
        try addSong()
        let shown = try scene()
        XCTAssertTrue(shown.blocks.contains { $0.id == "block Group(Audio)" }, "\(shown)")
        let (window, panel) = mountTestPanel(ConvertPanelView(scene: shown))
        // A window made in code is otherwise released by closing it, a second time when the test lets go of it.
        window.isReleasedWhenClosed = false
        defer { window.close() }
        XCTAssertEqual(panel.accessibilityLabel(), shown.title)
        let content = panel.content
        let elements = try XCTUnwrap(content.accessibilityChildren() as? [ConvertElement])
        XCTAssertEqual(elements.map(\.id), shown.order)
        XCTAssertEqual(elements.first?.accessibilityRole(), .button)
        XCTAssertFalse(elements.contains { ($0.accessibilityLabel() ?? "").isEmpty })
        let input = Input()
        content.input = input
        XCTAssertEqual(elements.first?.accessibilityPerformPress(), true)
        XCTAssertEqual(input.pressed, ["part Close"])
        let picture = try XCTUnwrap(content.bitmapImageRepForCachingDisplay(in: content.bounds))
        content.cacheDisplay(in: content.bounds, to: picture)
        if let directory = ProcessInfo.processInfo.environment["LANTERNA_TEST_PICTURES"] {
            try picture.representation(using: .png, properties: [:])?
                .write(to: URL(fileURLWithPath: directory).appendingPathComponent("convert.png"))
        }
    }

    func testTheElementsFollowTheScene() throws {
        let (window, panel) = mountTestPanel(ConvertPanelView(scene: try scene()))
        // A window made in code is otherwise released by closing it, a second time when the test lets go of it.
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let before = try XCTUnwrap(panel.content.accessibilityChildren() as? [ConvertElement])
        try addSong()
        XCTAssertTrue(converter.key(key: .tab, repeating: false).taken)
        let after = try scene()
        panel.show(after)
        let elements = try XCTUnwrap(panel.content.accessibilityChildren() as? [ConvertElement])
        XCTAssertEqual(elements.map(\.id), after.order)
        // The same element stands for a part for as long as it is there.
        XCTAssertTrue(before.first === elements.first)
    }

    /// A batch that runs with files that failed, as no converter without tools can get to.
    private func failedScene(share: Double) -> ConvertScene {
        func part(_ id: String, _ kind: ConvertPartKind, y: Double, text: String, detail: String = "") -> ConvertScenePart {
            ConvertScenePart(
                id: id, kind: kind, rect: LayoutRect(x: 20, y: y, width: 320, height: 56), text: text, detail: detail,
                name: text, selected: false, enabled: true, primary: false, hovered: false, pressed: false,
                focused: false, joined: false)
        }
        return ConvertScene(
            title: "Convert", failuresName: "Failed files",
            viewport: LayoutRect(x: 0, y: 64, width: 360, height: 700), scroll: 0, maxScroll: 40,
            parts: [
                part("part Close", .close, y: 12, text: "Close"),
                part("part Failure(0)", .failure, y: 120, text: "a.mp3", detail: "The file is missing."),
                // Below the viewport.
                part("part Failure(1)", .failure, y: 900, text: "b.mp3", detail: "The disk is full."),
            ],
            blocks: [
                ConvertSceneBlock(
                    id: "block Progress", kind: .progress(share: share),
                    rect: LayoutRect(x: 20, y: 80, width: 320, height: 8), text: "Progress", shown: "Progress")
            ],
            order: ["part Close", "block Progress", "part Failure(0)", "part Failure(1)"], frames: [], focus: nil,
            customSides: [])
    }

    /// A panel whose custom size has a longest side of `side`, which no converter without tools can get to.
    private func customScene(side: String) -> ConvertScene {
        var scene = failedScene(share: 0)
        scene.customSides = [ConvertSide(id: "block SizeLongest(Picture)", text: side)]
        return scene
    }

    func testANewSideOfTheCustomSizeIsSpokenOnce() throws {
        var said: [String] = []
        Announcer.sink = { said.append($0) }
        defer { Announcer.sink = nil }
        // With nobody having asked for the elements: an announcement needs none.
        let panel = ConvertPanelView(scene: customScene(side: "Longest side: 1920 px"))
        panel.show(customScene(side: "Longest side: 2048 px"))
        XCTAssertEqual(said, ["Longest side: 2048 px"])
        // What else changes leaves it unsaid.
        var moved = customScene(side: "Longest side: 2048 px")
        moved.scroll = 10
        panel.show(moved)
        XCTAssertEqual(said, ["Longest side: 2048 px"])
    }

    func testFailuresAreAListAndTheProgressFollows() throws {
        let (window, panel) = mountTestPanel(ConvertPanelView(scene: failedScene(share: 0.25)))
        // A window made in code is otherwise released by closing it, a second time when the test lets go of it.
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let content = panel.content
        func paint() throws {
            content.cacheDisplay(
                in: content.bounds, to: try XCTUnwrap(content.bitmapImageRepForCachingDisplay(in: content.bounds)))
        }
        let elements = try XCTUnwrap(content.accessibilityChildren() as? [ConvertElement])
        XCTAssertEqual(elements.map(\.id), ["part Close", "block Progress", "failures"])
        // The close button stands above the viewport, so its frame is not cut to it.
        let close = content.screenFrame(of: CGRect(x: 20, y: 12, width: 320, height: 56))
        XCTAssertEqual(elements[0].accessibilityFrame(), close)
        let bar = elements[1]
        XCTAssertEqual(bar.accessibilityRole(), .progressIndicator)
        XCTAssertEqual(bar.accessibilityValue() as? NSNumber, 25)
        let list = elements[2]
        XCTAssertEqual(list.accessibilityRole(), .list)
        XCTAssertEqual(list.accessibilityLabel(), "Failed files")
        let items = try XCTUnwrap(list.accessibilityChildren() as? [ConvertElement])
        XCTAssertEqual(items.map { $0.accessibilityLabel() }, ["a.mp3", "b.mp3"])
        // The one scrolled out of sight is framed on the edge of the viewport, not below the panel.
        let edge = content.screenFrame(of: CGRect(x: 20, y: 764, width: 320, height: 0))
        XCTAssertEqual(items.last?.accessibilityFrame(), edge)
        try paint()
        panel.show(failedScene(share: 0.5))
        XCTAssertEqual(bar.accessibilityValue() as? NSNumber, 50)
        try paint()
    }

    func testThePanelTakesTheSettingsPlaceAndSaysWhenItLeaves() throws {
        let window = PlayerWindow()
        defer { window.close() }
        let settings = SettingsController(window: window, player: { nil })
        var left: [Bool] = []
        settings.onConvertLeft = { left.append($0) }
        settings.onConvertKey = { $0.keyCode == 48 }
        let shown = try scene()
        XCTAssertNotNil(settings.openConvert(shown))
        XCTAssertTrue(settings.convertOpen)
        for (code, taken) in [(UInt16(48), true), (49, false)] {
            let event = try XCTUnwrap(NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                context: nil, characters: " ", charactersIgnoringModifiers: " ", isARepeat: false, keyCode: code))
            XCTAssertEqual(settings.handleKey(event), taken)
        }
        settings.openAbout()
        XCTAssertEqual(left, [false])
        XCTAssertFalse(settings.convertOpen)
        _ = settings.openConvert(shown)
        settings.close()
        XCTAssertEqual(left, [false, true])
    }

    func testTheStartScreenHasBothButtonsSideBySide() {
        func buttons(in view: NSView) -> [EmptyButton] {
            view.subviews.flatMap { ($0 as? EmptyButton).map { [$0] } ?? buttons(in: $0) }
        }
        let found = buttons(in: EmptyStateView())
        XCTAssertEqual(found.map { $0.accessibilityLabel() }, [Strings.openFile, Strings.text(.convert)])
        XCTAssertEqual(found.first?.frame.minY, found.last?.frame.minY)
        XCTAssertLessThan(found.first?.frame.maxX ?? 0, found.last?.frame.minX ?? 0)
    }
}
