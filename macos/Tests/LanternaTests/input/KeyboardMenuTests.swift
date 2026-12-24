import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// The context menu from the keyboard: ⇧F10 (with fn on a laptop), the Menu key of a PC keyboard and ⌃↩.
@MainActor
final class KeyboardMenuTests: XCTestCase {
    private func action(_ code: UInt16, _ mods: NSEvent.ModifierFlags = []) -> Command? {
        KeyMap.command(keyCode: code, characters: nil, modifiers: mods)
    }

    func testTheKeysThatOpenTheMenu() {
        XCTAssertEqual(action(109, .shift), .showMenu, "⇧F10")
        XCTAssertEqual(action(109, [.shift, .function]), .showMenu, "fn⇧F10 on a laptop")
        XCTAssertEqual(action(110), .showMenu, "the Menu key of a PC keyboard")
        XCTAssertEqual(action(KeyMap.returnKey, .control), .showMenu, "⌃↩")
        XCTAssertEqual(action(KeyMap.keypadEnter, .control), .showMenu)
    }

    func testOtherCombinationsKeepTheirOwnMeaning() {
        XCTAssertNil(action(109), "F10 alone")
        XCTAssertEqual(action(KeyMap.returnKey), .toggleFullscreen)
        XCTAssertNil(action(KeyMap.returnKey, [.command]))
        XCTAssertNil(action(109, [.shift, .command]))
    }

    func testThePanelListsTheThreeKeysOnOneLineInMacNotation() {
        let line = ShortcutGroups.current().flatMap(\.entries).first { $0.description == Strings.text(.shortcutContextMenu) }
        XCTAssertEqual(line?.alternatives, [[Strings.text(.keyMenu)], ["⇧", "F10"], ["⌃", "↩"]])
    }

    // MARK: On the real window

    private var app: AppFixture!
    private var shown: [(menu: NSMenu, point: NSPoint)] = []

    override func setUpWithError() throws {
        app = try AppFixture()
        shown = []
        app.window.input?.presentMenu = { [unowned self] menu, point, _ in shown.append((menu, point)) }
    }

    override func tearDown() { app?.close() }

    private func press(_ code: UInt16, _ mods: NSEvent.ModifierFlags = []) -> Bool {
        let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: mods, timestamp: 0, windowNumber: app.window.windowNumber, context: nil,
            characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: code)!
        return app.window.performKeyEquivalent(with: event)
    }

    func testTheMenuOpensInTheMiddleOfTheVideoWithAnEntryToReach() throws {
        XCTAssertTrue(press(109, .shift))
        let first = try XCTUnwrap(shown.first)
        let content = try XCTUnwrap(app.window.contentView)
        XCTAssertEqual(first.point, NSPoint(x: content.bounds.midX, y: content.bounds.midY))
        XCTAssertTrue(first.menu.items.contains { $0.isEnabled && !$0.isSeparatorItem }, "an entry the arrows can reach")
        XCTAssertTrue(press(110))
        XCTAssertTrue(press(KeyMap.returnKey, .control))
        XCTAssertEqual(shown.count, 3)
    }

    func testTheMenuOpensByTheControlTheKeyboardIsOn() throws {
        let clips = try NetworkClips.make()
        app.delegate.open(.single(clips.first))
        XCTAssertTrue(AppFixture.wait(timeout: 15) { app.controls.hasMedia })
        app.controls.showControls()
        app.controls.moveBarFocus(backwards: false)
        let focus = try XCTUnwrap(app.controls.keyboardFocusView)
        XCTAssertTrue(press(110))
        let content = try XCTUnwrap(app.window.contentView)
        let frame = content.convert(focus.bounds, from: focus)
        XCTAssertEqual(shown.last?.point, NSPoint(x: frame.minX, y: content.isFlipped ? frame.maxY : frame.minY))
        XCTAssertEqual(shown.last?.point, InputController.menuSpot(in: content, focus: focus))
        // Letting go of the control sends the menu back to the middle.
        app.controls.clearBarFocus()
        XCTAssertTrue(press(110))
        XCTAssertEqual(shown.last?.point, NSPoint(x: content.bounds.midX, y: content.bounds.midY))
    }

    func testTheVolumeKeysWorkOnTheStartScreenAndTheKeysOfAFileDoNot() throws {
        XCTAssertFalse(app.controls.hasMedia)
        XCTAssertTrue(AppFixture.wait(timeout: 15) { self.app.controls.player != nil })
        XCTAssertEqual(app.window.input?.perform(.volumeStep(-1)), true)
        XCTAssertEqual(app.window.input?.perform(.seekStep(1)), false)
        XCTAssertEqual(app.window.input?.perform(.togglePip), false)
    }

    func testNotWhileATextFieldAsksASheetIsUpOrAMenuIsOpen() throws {
        let field = NSTextView(frame: NSRect(x: 0, y: 0, width: 100, height: 20))
        app.window.contentView?.addSubview(field)
        XCTAssertTrue(app.window.makeFirstResponder(field))
        XCTAssertFalse(press(110), "a text field keeps its keys")
        app.window.contentView?.willRemoveSubview(field)
        field.removeFromSuperview()
        _ = app.window.makeFirstResponder(nil)

        let sheet = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 200, height: 100), styleMask: [.titled], backing: .buffered, defer: true)
        app.window.beginSheet(sheet)
        XCTAssertFalse(press(110), "a sheet is up")
        app.window.endSheet(sheet)

        app.controls.menuOpen = true
        XCTAssertFalse(press(110), "a menu is open")
        app.controls.menuOpen = false
        XCTAssertTrue(shown.isEmpty)
        XCTAssertTrue(press(110))
        XCTAssertEqual(shown.count, 1)
    }

    func testTheMenuTakesThePlaceOfTheGear() throws {
        let clips = try NetworkClips.make()
        app.delegate.open(.single(clips.first))
        XCTAssertTrue(AppFixture.wait(timeout: 15) { app.controls.hasMedia })
        app.controls.showControls()
        app.controls.toggleGear()
        XCTAssertTrue(app.controls.gearOpen)
        XCTAssertTrue(press(110))
        XCTAssertEqual(shown.count, 1)
        XCTAssertTrue(AppFixture.wait { !app.controls.gearOpen })
    }
}
