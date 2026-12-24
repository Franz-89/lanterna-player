import XCTest
@testable import Lanterna

@MainActor
final class AccessibilityTests: XCTestCase {
    private var window: NSWindow!
    private var controls: ControlsView!
    private var bar: BottomBarView { controls.bottomBar }

    override func setUp() {
        window = NSWindow(contentRect: NSRect(x: 120, y: 90, width: 1000, height: 700), styleMask: [.titled], backing: .buffered, defer: true)
        controls = ControlsView()
        controls.frame = NSRect(x: 0, y: 0, width: 1000, height: 700)
        window.contentView?.addSubview(controls)
        bar.apply(BarModel(hasMedia: true, position: 83, duration: 296, paused: true, volume: 50, hasSubtitles: true), force: true)
    }

    override func tearDown() {
        Announcer.sink = nil
    }

    func testEveryBarControlIsAnElementWithARoleAndAnItalianLabel() {
        let expected: [(NSView, NSAccessibility.Role, String)] = [
            (bar.previous, .button, "File precedente"), (bar.playPause, .button, "Riproduci"), (bar.next, .button, "File successivo"),
            (bar.elapsed, .button, "Tempo trascorso"), (bar.seek, .slider, "Posizione"), (bar.total, .button, "Durata"),
            (bar.mute, .button, "Disattiva audio"), (bar.volume, .slider, "Volume"), (bar.subtitles, .button, "Sottotitoli"),
            (bar.fullscreen, .button, "Schermo intero"),
        ]
        for (view, role, label) in expected {
            XCTAssertTrue(view.isAccessibilityElement(), label)
            XCTAssertEqual(view.accessibilityRole(), role, label)
            XCTAssertEqual(view.accessibilityLabel(), label)
        }
    }

    func testStatesSwitchTheLabels() {
        bar.apply(BarModel(hasMedia: true, position: 1, duration: 10, paused: false, volume: 50, muted: true, subtitlesOn: true, fullscreen: true, showRemaining: true))
        XCTAssertEqual(bar.playPause.accessibilityLabel(), "Pausa")
        XCTAssertEqual(bar.mute.accessibilityLabel(), "Riattiva audio")
        XCTAssertEqual(bar.fullscreen.accessibilityLabel(), "Esci dallo schermo intero")
        XCTAssertEqual(bar.total.accessibilityLabel(), "Tempo rimanente")
        XCTAssertEqual(bar.subtitles.accessibilityValue() as? String, "attivi")
        XCTAssertEqual(bar.volume.accessibilityValueDescription(), "0 per cento")
    }

    func testTheMotionButtonSaysWhatItDoesAndWhetherTheClipPlays() {
        bar.apply(BarModel(hasMedia: true, canMotion: true), force: true)
        XCTAssertEqual(bar.motion.accessibilityLabel(), Strings.text(.motionPlay))
        XCTAssertTrue(bar.motion.isEnabled)
        XCTAssertFalse(bar.motion.isActive)
        bar.apply(BarModel(hasMedia: true, canMotion: true, motionOn: true))
        XCTAssertEqual(bar.motion.accessibilityLabel(), Strings.text(.motionStop))
        XCTAssertTrue(bar.motion.isActive)
    }

    func testTimesAreValuesOfTheirLabels() {
        XCTAssertEqual(bar.elapsed.accessibilityValue() as? String, "1:23")
        XCTAssertEqual(bar.total.accessibilityValue() as? String, "4:56")
    }

    func testDisabledControlsReportIt() {
        bar.apply(BarModel(), force: true)
        XCTAssertFalse(bar.playPause.isAccessibilityEnabled())
        XCTAssertFalse(bar.seek.isAccessibilityEnabled())
        XCTAssertFalse(bar.seek.accessibilityPerformIncrement())
    }

    func testSeekBarIsASliderInSecondsWithASpokenValue() {
        XCTAssertEqual(bar.seek.accessibilityValue() as? Double ?? -1, 83, accuracy: 1e-6)
        XCTAssertEqual(bar.seek.accessibilityMinValue() as? Double, 0)
        XCTAssertEqual(bar.seek.accessibilityMaxValue() as? Double, 296)
        XCTAssertEqual(bar.seek.accessibilityValueDescription(), "1:23 di 4:56")
    }

    func testVolumeSliderIsInPercent() {
        XCTAssertEqual(bar.volume.accessibilityValue() as? Double ?? -1, 50, accuracy: 1e-6)
        XCTAssertEqual(bar.volume.accessibilityMaxValue() as? Double, 130)
        XCTAssertEqual(bar.volume.accessibilityValueDescription(), "50 per cento")
    }

    func testIncrementDecrementAndSetValueReachTheOwner() {
        var steps: [Int] = []
        var sets: [Double] = []
        bar.seek.onAccessibilityStep = { steps.append($0) }
        bar.seek.onAccessibilitySet = { sets.append($0) }
        XCTAssertTrue(bar.seek.accessibilityPerformIncrement())
        XCTAssertTrue(bar.seek.accessibilityPerformDecrement())
        bar.seek.setAccessibilityValue(NSNumber(value: 148))   // seconds, half of 296
        bar.seek.setAccessibilityValue(NSNumber(value: 9999))  // clamped
        XCTAssertEqual(steps, [1, -1])
        XCTAssertEqual(sets, [0.5, 1])
    }

    func testPressActivatesButtonsButNotDisabledOnes() {
        var played = 0
        bar.playPause.onClick = { played += 1 }
        XCTAssertTrue(bar.playPause.accessibilityPerformPress())
        XCTAssertEqual(played, 1)
        bar.apply(BarModel(), force: true)
        XCTAssertFalse(bar.playPause.accessibilityPerformPress())
        XCTAssertEqual(played, 1)
    }

    func testFramesAreInScreenSpace() {
        for view in [bar.playPause, bar.seek, bar.volume, bar.fullscreen] as [NSView] {
            let expected = window.convertToScreen(view.convert(view.bounds, to: nil))
            let frame = view.accessibilityFrame()
            XCTAssertEqual(frame.origin.x, expected.origin.x, accuracy: 0.5)
            XCTAssertEqual(frame.origin.y, expected.origin.y, accuracy: 0.5)
            XCTAssertEqual(frame.size.width, expected.size.width, accuracy: 0.5)
            XCTAssertEqual(frame.size.height, expected.size.height, accuracy: 0.5)
        }
        // The bar is at the bottom of the window: in screen space (origin at the bottom) its frame is the lowest.
        let windowFrame = window.contentView!.convert(window.contentView!.bounds, to: nil)
        let bottom = window.convertToScreen(windowFrame).minY
        XCTAssertLessThan(bar.playPause.accessibilityFrame().minY, bottom + 100)
        XCTAssertLessThan(bar.playPause.accessibilityFrame().minY, controls.topBar.convert(controls.topBar.bounds, to: nil).height + 700)
    }

    func testControlsStayInTheTreeWhileHidden() {
        XCTAssertFalse(controls.isShown)
        XCTAssertFalse(bar.isHidden)
        XCTAssertTrue(bar.playPause.isAccessibilityElement())
        XCTAssertTrue(bar.seek.isAccessibilityElement())
    }

    func testVideoAreaIsLabelledWithTheTitle() {
        let area = controls.videoArea
        XCTAssertFalse(area.isAccessibilityElement())  // nothing open
        area.hasMedia = true
        area.title = "Il mio video"
        XCTAssertTrue(area.isAccessibilityElement())
        XCTAssertEqual(area.accessibilityLabel(), "Video: Il mio video")
        XCTAssertEqual(area.accessibilityFrame(), window.convertToScreen(controls.convert(controls.bounds, to: nil)))
        XCTAssertNil(area.hitTest(NSPoint(x: 10, y: 10)))
        XCTAssertTrue(controls.subviews.first === area)
    }

    func testBarWakesTheControlsWhenAssistiveTechnologyFocusesIt() {
        var woken = 0
        bar.onAccessibilityFocus = { woken += 1 }
        bar.playPause.setAccessibilityFocused(true)
        bar.seek.setAccessibilityFocused(true)
        bar.playPause.setAccessibilityFocused(false)
        XCTAssertEqual(woken, 2)
    }

    func testAnnouncementsGoThroughTheSink() {
        var said: [String] = []
        Announcer.sink = { said.append($0) }
        Announcer.say("Volume 40 %", from: controls)
        XCTAssertEqual(said, ["Volume 40 %"])
    }

    func testControlsStayWhileVoiceOverRuns() {
        var s = AutoHide.Situation(controlsVisible: true, hasMedia: true, idle: 10)
        XCTAssertEqual(AutoHide.decide(s), .hide)
        s.assistiveTechnology = true
        XCTAssertEqual(AutoHide.decide(s), .stay)
    }
}

@MainActor
final class AccessibilityTreeTests: XCTestCase {
    /// Every accessibility element under the window, in reading order, as AppKit computes it.
    private func tree(_ window: NSWindow) -> [(role: NSAccessibility.Role?, label: String?, depth: Int)] {
        var out: [(NSAccessibility.Role?, String?, Int)] = []
        func walk(_ node: Any, _ depth: Int) {
            guard let el = node as? NSAccessibilityProtocol else { return }
            out.append((el.accessibilityRole(), el.accessibilityLabel() ?? el.accessibilityValue() as? String, depth))
            for child in el.accessibilityChildren() ?? [] { walk(child, depth + 1) }
        }
        walk(window, 0)
        return out
    }

    func testTreeHasOneElementPerControlTheTitleOnceAndTheVideoArea() {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 700), styleMask: [.titled], backing: .buffered, defer: true)
        let controls = ControlsView()
        controls.frame = NSRect(x: 0, y: 0, width: 1000, height: 700)
        window.contentView?.addSubview(controls)
        controls.topBar.title = "Il mio video"
        controls.videoArea.title = "Il mio video"
        controls.videoArea.hasMedia = true
        controls.bottomBar.apply(BarModel(hasMedia: true, position: 5, duration: 60), force: true)
        controls.osd.show("Volume 40 %", hold: 1, maxWidth: 400)
        let nodes = tree(window)
        let dump = nodes.map { "\(String(repeating: " ", count: $0.depth))\($0.role?.rawValue ?? "-") \($0.label ?? "")" }.joined(separator: "\n")
        XCTAssertTrue(nodes.contains { $0.label == "Video: Il mio video" }, dump)
        XCTAssertFalse(nodes.contains { $0.role == .image }, dump)
        XCTAssertEqual(nodes.filter { $0.label?.contains("Il mio video") == true }.count, 1, dump)  // the title, once, in the video area
        // Buttons and sliders have no children: one element each.
        for view in [controls.bottomBar.playPause, controls.bottomBar.mute, controls.bottomBar.elapsed, controls.bottomBar.total] as [NSView] {
            XCTAssertEqual(view.accessibilityChildren()?.count ?? 0, 0, dump)
        }
        let texts = nodes.filter { $0.role == .staticText }
        XCTAssertEqual(texts.count, 0, dump)  // the times are buttons; no title copies, OSD, tooltip or time texts
    }
}
