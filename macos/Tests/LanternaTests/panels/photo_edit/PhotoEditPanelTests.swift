import AppKit
import LanternaCore
import Testing
import XCTest

@testable import Lanterna

private func rect(_ x: Double, _ y: Double, _ width: Double, _ height: Double) -> LayoutRect {
    LayoutRect(x: x, y: y, width: width, height: height)
}

private func part(
    _ id: Int32, _ kind: EditorPartKind, _ name: String, value: String = "", at place: LayoutRect = rect(18, 100, 320, 40),
    enabled: Bool = true, focused: Bool = false, spoken: Bool = false
) -> EditorPart {
    EditorPart(
        id: id, rect: place, visible: place, scrolls: false, kind: kind, name: name, value: value, tone: .plain, enabled: enabled,
        focused: focused, hovered: false, pressed: false, spoken: spoken)
}

private func panel(_ parts: [EditorPart], focus: Int32 = 0) -> EditorView {
    EditorView(
        parts: parts, viewport: rect(0, 60, 360, 600), footerTop: nil, scroll: 0, maxScroll: 0, focusVisible: false, focus: focus,
        crop: nil, needsPicture: false, settles: false, leaving: false, closed: false)
}

@Suite struct PhotoEditGeometryTests {
    @Test func thePictureGetsTheRoomBesideThePanelWhenThereIsEnough() {
        #expect(PhotoEditGeometry.pictureWidth(windowWidth: 1600) == 1600 - Theme.settingsW - 2 * Theme.settingsInset)
        // The panel covers the picture of a narrow window.
        #expect(PhotoEditGeometry.pictureWidth(windowWidth: 480) == 480)
        let narrowest = Theme.settingsW + 2 * Theme.settingsInset + PhotoEditGeometry.pictureMinW
        #expect(PhotoEditGeometry.pictureWidth(windowWidth: narrowest) == PhotoEditGeometry.pictureMinW)
        #expect(PhotoEditGeometry.pictureWidth(windowWidth: narrowest - 1) == narrowest - 1)
    }

    @Test func whatIsCutAwayIsDarkenedOnceAndTheRestNotAtAll() {
        let size = CGSize(width: 800, height: 600)
        for frame in [
            CGRect(x: 100, y: 50, width: 300, height: 200), CGRect(origin: .zero, size: size),
            // The picture is zoomed in: the frame goes past the window.
            CGRect(x: -200, y: 100, width: 2000, height: 100), CGRect(x: 900, y: 700, width: 50, height: 50),
        ] {
            let dark = PhotoEditGeometry.outside(size: size, frame: frame)
            #expect(dark.allSatisfy { $0.width >= 0 && $0.height >= 0 }, "\(frame)")
            for x in stride(from: 5.0, to: 800, by: 10) {
                for y in stride(from: 5.0, to: 600, by: 10) {
                    let point = CGPoint(x: x, y: y)
                    #expect(dark.filter { $0.contains(point) }.count == (frame.contains(point) ? 0 : 1), "\(frame) \(point)")
                }
            }
        }
    }

    @Test func theFrameOfTheWholePictureStaysInsideTheBorder() {
        let size = CGSize(width: 800, height: 600)
        let frame = CGRect(x: 0, y: 100, width: 800, height: 400)
        #expect(PhotoEditGeometry.wholeAtTheBorder(frame, size: size, by: 2) == CGRect(x: 2, y: 100, width: 796, height: 400))
        let inside = CGRect(x: 50, y: 60, width: 100, height: 90)
        #expect(PhotoEditGeometry.wholeAtTheBorder(inside, size: size, by: 2) == inside)
    }

    @Test func theFrameHasAHandleAtEachCornerAndEdge() {
        let frame = CGRect(x: 100, y: 100, width: 300, height: 200)
        let arms = PhotoEditGeometry.handleArms(frame, width: 3)
        // Two strokes at each corner, one at each edge.
        #expect(arms.count == 12)
        for arm in arms {
            #expect(arm.from.x == arm.to.x || arm.from.y == arm.to.y)
            let onEdge = [frame.minX, frame.maxX].contains(arm.from.x) || [frame.minY, frame.maxY].contains(arm.from.y)
            #expect(onEdge)
        }
    }

    @Test func pixelsBecomePointsOfTheScreen() {
        #expect(PhotoEditGeometry.points(rect(10, 20, 100.4, 50), scale: 2) == CGRect(x: 5, y: 10, width: 50, height: 25))
        #expect(PhotoEditGeometry.point(3, 4, scale: 1) == CGPoint(x: 3, y: 4))
    }

    @Test func theNameOfAnIconStaysInThePanel() {
        let left = PhotoEditGeometry.tipRect(part: CGRect(x: 18, y: 200, width: 36, height: 36), width: 120)
        #expect(left.minX == Theme.settingsInset && left.maxY < 200)
        let right = PhotoEditGeometry.tipRect(part: CGRect(x: 310, y: 200, width: 36, height: 36), width: 120)
        #expect(right.maxX == Theme.settingsW - Theme.settingsInset)
        // No room above: below.
        #expect(PhotoEditGeometry.tipRect(part: CGRect(x: 100, y: 10, width: 36, height: 36), width: 60).minY > 46)
    }
}

@Suite struct PhotoEditTextTests {
    @Test func everyIconIsItsOwn() {
        let icons: [EditorIcon] = [
            .crop, .light, .color, .curves, .effects, .turnLeft, .turnRight, .mirror, .undo, .redo, .reset, .compare,
        ]
        #expect(Set(icons.map { "\(PhotoEditIcons.symbol($0))" }).count == icons.count)
    }

    @Test func anIconAndAShortenedNameHaveATip() {
        let width = { (text: String) in CGFloat(text.count) * 10 }
        let place = rect(18, 100, 80, 32)
        #expect(!part(1, .button(primary: false, icon: .undo), "Undo", at: place).showsItsName(width: width))
        #expect(part(1, .button(primary: false, icon: nil), "Save", at: place).showsItsName(width: width))
        #expect(!part(1, .button(primary: false, icon: nil), "Save a copy", at: place).showsItsName(width: width))
        #expect(part(1, .segment(selected: false), "16:9", at: place).showsItsName(width: width))
        #expect(!part(1, .segment(selected: false), "Original", at: place).showsItsName(width: width))
        #expect(!part(1, .title, "Edit picture").mayNeedTip)
    }

    @Test func aLongNoteTakesMoreLinesInTheSameWidth() {
        let one = PhotoEditText.noteHeight("Short", width: 320)
        #expect(one > 0)
        #expect(PhotoEditText.noteHeight(String(repeating: "Long words here ", count: 12), width: 320) >= 2 * one - 1)
    }

    @Test func onlyWhatIsNewIsReadAloud() {
        let before = panel([part(1, .note, "Saving", spoken: true), part(2, .label, "Light")])
        let after = panel([part(1, .note, "Saved", spoken: true), part(2, .label, "Color"), part(3, .note, "Hint")])
        #expect(PhotoEditContentView.toSay(before: before, now: before) == [])
        #expect(PhotoEditContentView.toSay(before: before, now: after) == ["Saved"])
    }

    @Test func theMenuItemNeedsAPictureAndHasNoKey() {
        var facts = MenuFacts()
        #expect(!MenuRules.isEnabled(.editPicture, facts))
        facts.hasMedia = true
        for kind in [MediaKind.video, .audio] {
            facts.profile = mediaProfile(kind: kind, duration: 100, image: nil)
            #expect(!MenuRules.isEnabled(.editPicture, facts), "\(kind)")
        }
        facts.profile = mediaProfile(kind: .image, duration: 0, image: nil)
        #expect(MenuRules.isEnabled(.editPicture, facts))
        facts.pip = true
        #expect(!MenuRules.isEnabled(.editPicture, facts))
        #expect(MenuKey.of(.editPicture) == nil)
        #expect(!MenuCommand.editPicture.usesBareKey)
    }

    @Test func eOpensTheEditorOnlyOnAPicture() {
        let command = { (scope: KeyScope) in KeyMap.command(keyCode: 14, characters: "e", modifiers: [], scope: scope) }
        #expect(command(.image) == .editPicture)
        #expect(command(.timed) != .editPicture)
    }
}

/// The parts of the panel as assistive technology finds and uses them.
@MainActor
@Suite struct PhotoEditAccessibilityTests {
    private final class Input: PhotoEditPanelInput {
        var pressed: [Int32] = []
        var values: [Double] = []
        var focused: [Int32] = []
        func panelPressed(at point: CGPoint, doubleClick: Bool) {}
        func panelPointerMoved(to point: CGPoint, inside: Bool) {}
        func panelReleased(at point: CGPoint) {}
        func panelScrolled(by points: CGFloat) {}
        func press(part: Int32) -> Bool { pressed.append(part); return true }
        func setValue(_ value: Double, ofPart part: Int32) -> Bool { values.append(value); return true }
        func focus(part: Int32) -> Bool { focused.append(part); return true }
    }

    private let slider = EditorPartKind.slider(
        fraction: 0.95, origin: 0.5, track: rect(18, 130, 320, 4), range: EditorRange(value: 95, min: -100, max: 100, step: 10))

    @Test func everyPartHasItsNameRoleValueAndAction() throws {
        let view = PhotoEditPanelView(view: panel([
            part(1, .title, "Edit picture"), part(2, .tab(selected: true, icon: .light), "Light"), part(3, slider, "Exposure", value: "+95"),
            part(4, .toggle(on: false, icon: nil), "Compare"), part(5, .button(primary: true, icon: nil), "Save", enabled: false),
        ]))
        let (window, mounted) = mountTestPanel(view)
        defer { _ = window }
        let input = Input()
        mounted.content.input = input
        #expect(mounted.accessibilityLabel() == "Edit picture")
        let elements = try #require(mounted.content.accessibilityChildren() as? [PhotoEditElement])
        #expect(elements.map { $0.accessibilityRole() } == [.staticText, .radioButton, .slider, .checkBox, .button])
        #expect(elements[1].accessibilityLabel() == "Light")
        #expect((elements[1].accessibilityValue() as? NSNumber)?.intValue == 1)
        #expect((elements[2].accessibilityValue() as? NSNumber)?.doubleValue == 95)
        #expect(elements[2].accessibilityValueDescription() == "+95")
        #expect((elements[3].accessibilityValue() as? NSNumber)?.intValue == 0)

        #expect(elements[1].accessibilityPerformPress())
        // A button that is off cannot be pressed, and a text neither.
        #expect(!elements[4].accessibilityPerformPress())
        #expect(!elements[0].accessibilityPerformPress())
        #expect(input.pressed == [2])
        // The last step stops at the end of the range.
        #expect(elements[2].accessibilityPerformIncrement())
        #expect(elements[2].accessibilityPerformDecrement())
        #expect(input.values == [100, 85])
        elements[3].setAccessibilityFocused(true)
        #expect(input.focused == [4])
    }

    @Test func aPartKeepsItsElementWhileItIsThere() throws {
        let content = PhotoEditContentView(view: panel([part(1, .title, "Edit picture"), part(3, slider, "Exposure", value: "+95")]))
        let before = try #require(content.accessibilityChildren() as? [PhotoEditElement])
        content.show(panel([part(3, slider, "Exposure", value: "+90"), part(6, .label, "New")]))
        let after = try #require(content.accessibilityChildren() as? [PhotoEditElement])
        #expect(after.count == 2)
        #expect(after[0] === before[1])
        #expect(after[0].accessibilityValueDescription() == "+90")
    }

    @Test func theCropFrameIsOneElementAndLetsThePointerThrough() {
        let frame = EditorCropFrame(
            id: 40, rect: rect(100, 100, 400, 300), thirds: [], name: "Crop", value: "400 x 300", focused: false, dragged: false)
        let view = CropFrameView(frame: NSRect(x: 0, y: 0, width: 800, height: 600), crop: frame, focusVisible: false)
        var asked = 0
        view.onFocus = { asked += 1 }
        #expect(view.isAccessibilityElement())
        #expect(view.accessibilityLabel() == "Crop")
        #expect(view.accessibilityValue() as? String == "400 x 300")
        #expect(view.hitTest(NSPoint(x: 100, y: 100)) == nil)
        view.setAccessibilityFocused(true)
        #expect(asked == 1)
    }
}

/// The text of the shader of the live preview, checked like the one of the 360 pass.
final class EditPassShaderTests: XCTestCase {
    func testTheShaderOfThePreviewIsValidGLSL() throws {
        XCTAssertNil(try ShaderSourceTests.validate(stage: "frag", source: editPassShader()))
    }
}
