import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// A notice wider than its room wraps onto up to three lines, as on Windows and Linux.
@MainActor
final class NoticeWrapTests: XCTestCase {
    private let language = Strings.language

    override func tearDown() { Strings.setLanguage(language) }

    private func view(width: CGFloat = 1000, height: CGFloat = 700) -> ControlsView {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: height), styleMask: [.titled], backing: .buffered, defer: true)
        let controls = ControlsView()
        controls.frame = NSRect(x: 0, y: 0, width: width, height: height)
        window.contentView?.addSubview(controls)
        controls.videoArea.hasMedia = true
        return controls
    }

    /// The glass behind the text and the text, found by their frames: the capsule is the first sublayer.
    private func glassFrame(_ osd: OSDView) -> CGRect { osd.layer!.sublayers!.first!.frame }
    private func field(_ osd: OSDView) -> NSTextField { osd.subviews.compactMap { $0 as? NSTextField }.first! }

    private let longText = String(repeating: "Questo video non si può aprire perché manca la seconda metà della registrazione. ", count: 6)

    func testTheNumbersAreTheWindowsOnes() {
        XCTAssertEqual(NoticeLayout.maxLines, 3)
        XCTAssertEqual(NoticeLayout.lineHeight, 24)
        XCTAssertEqual([1, 2, 3].map { NoticeLayout.pillHeight(lines: $0) }, [44, 68, 92])
        XCTAssertEqual(NoticeLayout.pillHeight(lines: 0), 44)
        XCTAssertEqual(NoticeLayout.pillHeight(lines: 9), 92, "never more than three lines")
        XCTAssertEqual([1, 2, 3].map { NoticeLayout.extraHeight(lines: $0) }, [0, 24, 48])
        XCTAssertEqual([1, 2, 3].map { NoticeLayout.textTop(lines: $0) }, [10, 10, 10])
    }

    func testAShortNoticeIsExactlyAsBefore() {
        let controls = view()
        controls.showOSD("Volume 40 %")
        XCTAssertEqual(controls.osd.lines, 1)
        XCTAssertEqual(controls.osd.frame.height, Theme.osdH)
        XCTAssertEqual(glassFrame(controls.osd).height, Theme.osdPillH)
        XCTAssertEqual(controls.osd.extraHeight, 0)
        XCTAssertEqual(field(controls.osd).maximumNumberOfLines, 1)
    }

    func testALongNoticeWrapsGrowsTheCapsuleAndNeverPassesTheLimits() {
        let controls = view()
        controls.showOSD(longText, severity: .warning)
        let osd = controls.osd
        XCTAssertEqual(osd.lines, 3, "the text is far longer than three lines")
        XCTAssertEqual(glassFrame(osd).height, 92)
        XCTAssertEqual(glassFrame(osd).width, Theme.osdW)
        XCTAssertEqual(osd.pillWidth, Theme.osdW)
        XCTAssertEqual(field(osd).maximumNumberOfLines, 3)
        XCTAssertEqual(field(osd).frame.height, 72)
        XCTAssertEqual(field(osd).frame.minY, 10)
        XCTAssertEqual(field(osd).frame.width, NoticeSeverity.warning.textWidth(pill: Theme.osdW))
        XCTAssertGreaterThanOrEqual(osd.frame.height, 92)
        XCTAssertEqual(osd.extraHeight, 48)
    }

    func testATextOfTwoLinesTakesTwo() {
        let controls = view()
        let font = Theme.osdFont
        let room = NoticeSeverity.info.textWidth(pill: Theme.osdW)
        let words = String(repeating: "parola ", count: 20)
        let wanted = NoticeLayout.lineCount(words, font: font, width: room)
        XCTAssertEqual(wanted, 2)
        controls.showOSD(words)
        XCTAssertEqual(controls.osd.lines, 2)
        XCTAssertEqual(glassFrame(controls.osd).height, 68)
    }

    func testASmallWindowNarrowsTheCapsuleAndWrapsMore() {
        let controls = view(width: 420, height: 300)
        controls.showOSD("Impossibile aprire il file: la cartella non è raggiungibile in questo momento")
        XCTAssertLessThanOrEqual(controls.osd.pillWidth, 420 - 16)
        XCTAssertGreaterThan(controls.osd.lines, 1)
        let pill = glassFrame(controls.osd)
        let spot = controls.osd.frame.origin
        XCTAssertGreaterThanOrEqual(controls.osd.frame.minX + pill.minX, 0)
        XCTAssertLessThanOrEqual(controls.osd.frame.minX + pill.maxX, 420)
        XCTAssertEqual(spot.y, Theme.osdTop, "clear of the title, nothing else over the video yet")
    }

    func testTheCastLineStaysUnderATallNoticeAndComesBackWhenItIsGone() throws {
        let controls = view()
        controls.setCastStatus("TV soggiorno")
        let before = controls.castStatus.frame.minY
        controls.showOSD(longText, hold: 0.05)
        XCTAssertEqual(controls.castStatus.frame.minY, before + 48)
        XCTAssertTrue(AppFixture.wait(timeout: 3) { controls.osd.lines == 1 })
        XCTAssertEqual(controls.castStatus.frame.minY, before)
    }

    func testInPictureInPictureTheCapsuleKeepsItsOwnTopAndTheCastLineMovesDown() {
        let controls = view(width: 480, height: 270)
        controls.setPip(true)
        controls.setCastStatus("TV")
        let before = controls.castStatus.frame.minY
        controls.showOSD(longText)
        XCTAssertEqual(controls.osd.frame.minY, Theme.pipOsdTop)
        XCTAssertEqual(controls.castStatus.frame.minY, before + NoticeLayout.extraHeight(lines: controls.osd.lines))
        XCTAssertLessThanOrEqual(controls.osd.pillWidth, 480 - 16)
    }

    func testOverTheStartScreenATallNoticeRisesClearOfTheLantern() {
        let controls = view(width: 900, height: 400)
        controls.videoArea.hasMedia = false
        controls.showOSD(String(repeating: "parola ", count: 20))
        XCTAssertEqual(controls.osd.lines, 2)
        let tall = NoticeLayout.pillHeight(lines: controls.osd.lines)
        let clear = (400 - Theme.emptyH) / 2 + Theme.lanternTop - tall - 8
        XCTAssertEqual(controls.osd.frame.minY, min(Theme.osdTop, max(clear, 6)))
        XCTAssertLessThan(controls.osd.frame.minY, Theme.osdTop, "it rose")
        XCTAssertLessThanOrEqual(controls.osd.frame.minY + tall, (400 - Theme.emptyH) / 2 + Theme.lanternTop - 8 + 0.01)
    }

    func testVoiceOverHearsTheWholeTextAndThePillIsNotRead() throws {
        let app = try AppFixture()
        defer { app.close() }
        app.controls.osd(longText, severity: .error)
        XCTAssertEqual(app.announced.last, longText, "the announcement is the full text, not the three lines")
        XCTAssertEqual(app.controls.view.osd.accessibilityChildren()?.count, 0)
    }

    /// The longest real notice in German, Russian and Japanese, and one too long for three lines, drawn to PNG when
    /// `LANTERNA_RENDER_DIR` names a folder: for looking at, not for asserting.
    func testRenderTheLongestNoticesToPNG() throws {
        let directory = ProcessInfo.processInfo.environment["LANTERNA_RENDER_DIR"]
        for lang in [Lang.de, .ru, .ja, .en] {
            Strings.setLanguage(lang)
            let texts = [("preview", Strings.insta360Preview), ("over", String(repeating: Strings.insta360Preview + " ", count: 3))]
            for (name, text) in texts {
                let controls = view(width: 1000, height: 260)
                controls.showOSD(text, severity: .warning)
                XCTAssertLessThanOrEqual(controls.osd.lines, 3)
                guard let directory else { continue }
                controls.osd.alphaValue = 1
                let host = controls.osd
                let rep = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
                host.cacheDisplay(in: host.bounds, to: rep)
                try rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: directory).appendingPathComponent("notice-\(lang.code)-\(name).png"))
            }
        }
    }

    func testTheTextIsWrappedAtTheWidthTheCellReallyHas() {
        let font = Theme.osdFont
        let textWidth = ceil(NSAttributedString(string: "Impossibile aprire", attributes: [.font: font]).size().width)
        XCTAssertGreaterThan(NoticeLayout.cellInset, 0)
        // A room between the text and the text plus the cell's insets: the cell cuts it, so it takes two lines.
        let room = textWidth + NoticeLayout.cellInset / 2
        let osd = OSDView()
        osd.show("Impossibile aprire", maxWidth: room + 2 * Theme.osdPadX)
        XCTAssertEqual(osd.lines, 2)
        osd.show("Impossibile aprire", maxWidth: textWidth + NoticeLayout.cellInset + 2 * Theme.osdPadX)
        XCTAssertEqual(osd.lines, 1)
    }

    /// Every notice of the catalog (OSD messages and errors), in the ten languages and with and without an icon,
    /// is laid out off screen: the label has the room its text needs (one point of slack), and a notice that fits
    /// in three lines is never cut or ended with an ellipsis.
    func testNoNoticeIsCutInAnyLanguage() {
        let placeholder = try! NSRegularExpression(pattern: "\\{[a-z_0-9]+\\}")
        for lang in Lang.allCases {
            Strings.setLanguage(lang)
            let texts = Strings.allTexts.filter { $0.key.contains("osd") || $0.key.hasPrefix("error") || $0.key.hasPrefix("mac_error") }
            XCTAssertGreaterThan(texts.count, 20, lang.code)
            for (key, raw) in texts.sorted(by: { $0.key < $1.key }) {
                let text = placeholder.stringByReplacingMatches(in: raw, range: NSRange(raw.startIndex..., in: raw), withTemplate: "12")
                for severity in [NoticeSeverity.info, .warning, .error] {
                    let osd = OSDView()
                    osd.show(text, severity: severity)
                    let field = osd.field
                    let cell = try! XCTUnwrap(field.cell)
                    let needed = cell.cellSize(forBounds: NSRect(x: 0, y: 0, width: field.frame.width, height: .greatestFiniteMagnitude))
                    let label = "\(lang.code) \(key) \(severity)"
                    XCTAssertLessThanOrEqual(osd.lines, NoticeLayout.maxLines, label)
                    XCTAssertLessThanOrEqual(needed.height, field.frame.height + 1, "\(label): cut in height")
                    if osd.lines == 1 {
                        let wide = cell.cellSize(forBounds: NSRect(x: 0, y: 0, width: 100_000, height: field.frame.height))
                        XCTAssertLessThanOrEqual(wide.width, field.frame.width + 1, "\(label): the text needs more width than it has")
                    }
                }
            }
        }
    }
}
