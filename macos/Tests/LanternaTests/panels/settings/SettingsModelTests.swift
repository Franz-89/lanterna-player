import AppKit
import LanternaCore
import XCTest
@testable import Lanterna

final class SettingsModelTests: XCTestCase {
    func testPanelNarrowsTheVideoAreaAndKeepsTheBarUsable() {
        XCTAssertEqual(SettingsLayout.contentWidth(client: 1000, progress: 0), 1000)
        XCTAssertEqual(SettingsLayout.contentWidth(client: 1000, progress: 1), 1000 - 372)
        XCTAssertEqual(SettingsLayout.contentWidth(client: 1000, progress: 0.5), 1000 - 186)
        XCTAssertEqual(SettingsLayout.contentWidth(client: 300, progress: 1), 0)
        XCTAssertEqual(SettingsLayout.barDim(progress: 1), 0.42, accuracy: 1e-9)
        XCTAssertEqual(SettingsLayout.emptyDim(progress: 1), 0.5, accuracy: 1e-9)
    }

    func testPanelSitsOnTheRightWithAnInset() {
        let f = SettingsLayout.panelFrame(client: CGSize(width: 1000, height: 600))
        XCTAssertEqual(f, CGRect(x: 628, y: 12, width: 360, height: 576))
        XCTAssertEqual(SettingsLayout.slide(progress: 1), 0, accuracy: 1e-9)
        XCTAssertEqual(SettingsLayout.slide(progress: 0), 30, accuracy: 1e-9)
    }
}

/// The painted view in a real (offscreen) window: points and accessibility frames agree with the scene.
@MainActor
final class SettingsGeometryTests: XCTestCase {
    private func makeWindow() -> (NSWindow, SettingsPanelView) {
        // The window's content view is not flipped: the panel sits 12 from the top and the right.
        mountTestPanel(SettingsPanelView(bridge: testSettingsBridge()))
    }

    func testAPointInARowIsThatRowInPanelSpace() throws {
        let (window, panel) = makeWindow()
        panel.content.bridge.wheel(x: 0, y: 0, delta: 100)
        panel.content.reload()
        let next = try XCTUnwrap(panel.content.scene.items.first { $0.name.hasSuffix(Strings.nextValue) && $0.name.hasPrefix(Strings.text(.settingAudioLanguage)) })
        let target = NSPoint(x: next.rect.x + next.rect.width / 2, y: next.rect.y + next.rect.height / 2)
        // The panel sits 12 from the top of the window: panel space is flipped, window space is not.
        let inWindow = NSPoint(x: panel.frame.minX + target.x, y: window.contentView!.bounds.height - 12 - target.y)
        let local = panel.content.convert(inWindow, from: nil)
        XCTAssertEqual(local.x, target.x, accuracy: 0.5)
        XCTAssertEqual(local.y, target.y, accuracy: 0.5)
    }

    func testAccessibilityFramesAreNotMirrored() throws {
        let (window, panel) = makeWindow()
        let children = try XCTUnwrap(panel.content.accessibilityChildren() as? [NSAccessibilityElement])
        let top = window.frame.maxY - window.frame.height + window.contentView!.bounds.height  // top edge of the content, screen
        let close = try XCTUnwrap(children.first { $0.accessibilityLabel() == Strings.settingsClose })
        // The close button is drawn 18 below the top of the panel, which is 12 below the window's top.
        XCTAssertEqual(top - close.accessibilityFrame().maxY, 12 + 18, accuracy: 1)
        let volume = try XCTUnwrap(children.first { ($0.accessibilityLabel() ?? "").hasPrefix(Strings.text(.settingVolumeStep)) })
        XCTAssertGreaterThan(close.accessibilityFrame().minY, volume.accessibilityFrame().maxY, "title row above the last row")
    }
}

@MainActor
final class SettingsAccessibilityAndClickTests: XCTestCase {
    private func makePanel() -> (NSWindow, SettingsPanelView, () -> [PanelOutcome]) {
        let (window, panel) = mountTestPanel(SettingsPanelView(bridge: testSettingsBridge()))
        return (window, panel, recordPanelOutcomes(of: panel, \.onOutcome))
    }

    private func event(_ type: NSEvent.EventType, _ window: NSWindow, at point: NSPoint) -> NSEvent {
        NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
    }

    func testChevronsAreOwnEnabledButtonsAndTheValueIsText() throws {
        let (_, panel, outcomes) = makePanel()
        let children = try XCTUnwrap(panel.content.accessibilityChildren() as? [NSAccessibilityElement])
        let audio = children.filter { ($0.accessibilityLabel() ?? "").hasPrefix(Strings.text(.settingAudioLanguage)) }
        XCTAssertEqual(audio.count, 3)
        let previous = try XCTUnwrap(audio.first { $0.accessibilityLabel()!.hasSuffix(Strings.previousValue) })
        let next = try XCTUnwrap(audio.first { $0.accessibilityLabel()!.hasSuffix(Strings.nextValue) })
        let value = try XCTUnwrap(audio.first { $0.accessibilityRole() == .staticText })
        XCTAssertEqual(previous.accessibilityFrame().width, 40, accuracy: 0.5)
        XCTAssertEqual(next.accessibilityFrame().width, 40, accuracy: 0.5)
        XCTAssertEqual(next.accessibilityFrame().minX - value.accessibilityFrame().maxX, 0, accuracy: 0.5)
        XCTAssertEqual(next.accessibilityRole(), .button)
        XCTAssertTrue(previous.isAccessibilityEnabled() && next.isAccessibilityEnabled())
        XCTAssertEqual(value.accessibilityValue() as? String, "Italiano")
        // Pressing through accessibility steps the value, like the pointer does.
        XCTAssertTrue(next.accessibilityPerformPress())
        XCTAssertEqual(outcomes(), [.changed(row: .audioLanguage, index: 1)])
    }

    func testClickingAChevronReportsTheChoiceAndNeverClosesThePanel() throws {
        let (window, panel, outcomes) = makePanel()
        // The next chevron of the audio language row, which starts below the visible part of the panel.
        panel.content.bridge.wheel(x: 0, y: 0, delta: 100)
        panel.content.reload()
        let next = try XCTUnwrap(panel.content.scene.items.first { $0.name.hasSuffix(Strings.nextValue) && $0.name.hasPrefix(Strings.text(.settingAudioLanguage)) })
        let point = NSPoint(
            x: panel.frame.minX + next.rect.x + next.rect.width / 2,
            y: window.contentView!.bounds.height - 12 - (next.rect.y + next.rect.height / 2))
        for _ in 0..<2 {
            panel.content.mouseDown(with: event(.leftMouseDown, window, at: point))
            panel.content.mouseUp(with: event(.leftMouseUp, window, at: point))
        }
        XCTAssertEqual(outcomes().count, 2)
        XCTAssertFalse(outcomes().contains(.close))
        XCTAssertNotNil(panel.superview)
        XCTAssertFalse(panel.isHidden)
    }
}
