import XCTest
@testable import Lanterna

private let sampleReadme = """
libmpv for Lanterna, built from unmodified source releases
Component (licence)                                      Source
mpv 0.42.0 (LGPL-2.1-or-later, built with -Dgpl=false)           https://github.com/mpv-player/mpv/archive/v0.42.0.tar.gz
libass 0.17.5 (ISC)                                https://github.com/libass/libass/x.tar.xz
  glslang d1af4663be4afac702c852479b233a93272165b9 (BSD-3-Clause, Apache-2.0, MIT parts)  https://github.com/KhronosGroup/glslang/x.tar.gz
uchardet 0.0.8 (MPL-1.1 / GPL-2.0+ / LGPL-2.1+, used under LGPL-2.1+)  https://www.freedesktop.org/x.tar.xz
libdovi 3.4.0 (MIT; Rust crates dolby_vision, bitvec ... MIT/Apache-2.0)  https://github.com/quietvoid/x.tar.gz
Portions of this software are copyright (C) The FreeType Project (www.freetype.org). All rights reserved.
"""

final class AboutParsingTests: XCTestCase {
    private var components: [AboutComponent] { AboutComponents.parse(sampleReadme) }

    func testOnlyLinesWithAUrlAreComponents() {
        XCTAssertEqual(components.map(\.name), ["mpv", "libass", "glslang", "uchardet", "libdovi"])
    }

    func testNameVersionAndFirstLicence() {
        XCTAssertEqual(components[0], AboutComponent(name: "mpv", version: "0.42.0", licence: "LGPL-2.1-or-later"))
        XCTAssertEqual(components[1].licence, "ISC")
        XCTAssertEqual(components[3].licence, "MPL-1.1 / GPL-2.0+ / LGPL-2.1+")
        XCTAssertEqual(components[4].licence, "MIT")
    }

    func testACommitIdIsShortened() {
        XCTAssertEqual(components[2].version, "d1af466")
        XCTAssertEqual(components[2].licence, "BSD-3-Clause")
    }

    func testDetailAndSpokenText() {
        XCTAssertEqual(components[0].detail, "0.42.0 \u{b7} LGPL-2.1-or-later")
        XCTAssertEqual(components[0].spoken, "mpv, 0.42.0, LGPL-2.1-or-later")
        XCTAssertEqual(AboutComponent(name: "x", version: "", licence: "MIT").detail, "MIT")
        XCTAssertEqual(AboutComponent(name: "x", version: "", licence: "").spoken, "x")
    }

    func testTheBundledReadmeOfTheBuildIsUnderstood() {
        let readme = """
        mpv 0.42.0 (LGPL-2.1-or-later, built with -Dgpl=false)          https://github.com/mpv-player/mpv/archive/refs/tags/v0.42.0.tar.gz
        FFmpeg 9.1 (LGPL-2.1-or-later, no GPL or nonfree parts)    https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz
        FreeType 2.15.0 (FreeType License)                         https://download.savannah.gnu.org/releases/freetype/freetype-2.15.0.tar.xz
        """
        let parsed = AboutComponents.parse(readme)
        XCTAssertEqual(parsed.map(\.name), ["mpv", "FFmpeg", "FreeType"])
        XCTAssertEqual(parsed[1].version, "9.1")
        XCTAssertEqual(parsed[2].licence, "FreeType License")
    }

    func testAnEmptyOrMissingReadmeGivesNoComponents() {
        XCTAssertEqual(AboutComponents.parse(""), [])
    }
}

final class AboutContentTests: XCTestCase {
    private func resources(files: [String]) throws -> URL {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("about-\(UUID().uuidString)")
        let folder = root.appendingPathComponent("Licenses")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        for file in files { try sampleReadme.write(to: folder.appendingPathComponent(file), atomically: true, encoding: .utf8) }
        addTeardownBlock { try? FileManager.default.removeItem(at: root) }
        return root
    }

    func testTheLicencesFolderIsRead() throws {
        let content = AboutContent.load(resources: try resources(files: ["README.txt", "THIRD-PARTY-NOTICES.txt"]))
        XCTAssertEqual(content.components.count, 5)
        XCTAssertTrue(content.hasLicences && content.hasNotices)
    }

    func testWithoutTheNoticesFileOnlyTheFolderButtonIsOffered() throws {
        let content = AboutContent.load(resources: try resources(files: ["README.txt"]))
        XCTAssertTrue(content.hasLicences)
        XCTAssertFalse(content.hasNotices)
    }

    func testAFolderWithoutReadmeStillOpens() throws {
        let content = AboutContent.load(resources: try resources(files: []))
        XCTAssertTrue(content.hasLicences)
        XCTAssertEqual(content.components, [])
    }

    func testADevelopmentBuildHasNoLicencesAtAll() throws {
        let empty = FileManager.default.temporaryDirectory.appendingPathComponent("about-\(UUID().uuidString)")
        XCTAssertEqual(AboutContent.load(resources: empty), AboutContent())
        XCTAssertEqual(AboutContent.load(resources: nil), AboutContent())
    }
}

final class AboutModelTests: XCTestCase {
    private func model(
        _ components: [AboutComponent] = AboutComponents.parse(sampleReadme), licences: Bool = true, notices: Bool = true, height: CGFloat = 776
    ) -> AboutPanelModel {
        AboutPanelModel(
            version: "0.1.0", content: AboutContent(components: components, hasLicences: licences, hasNotices: notices), height: height)
    }

    func testButtonsAndListFollowTheWindowsLayout() {
        let m = model()
        XCTAssertEqual(m.rect(of: .licences), CGRect(x: 24, y: 250, width: 312, height: 40))
        XCTAssertEqual(m.rect(of: .notices), CGRect(x: 24, y: 298, width: 312, height: 40))
        XCTAssertEqual(m.layout.separatorY, 352)
        XCTAssertEqual(m.layout.listY, 396)
        XCTAssertEqual(m.itemRect(1).minY, 396 + 44)
        XCTAssertEqual(m.versionRect, CGRect(x: 24, y: 186, width: 312, height: 22))
    }

    func testAMissingButtonLeavesNoGap() {
        let m = model(notices: false)
        XCTAssertNil(m.rect(of: .notices))
        XCTAssertEqual(m.layout.separatorY, 304)
        XCTAssertEqual(model(licences: false, notices: false).stops, [.close])
    }

    func testWithoutComponentsTheListIsOneNote() {
        let m = model([])
        XCTAssertEqual(m.itemTexts, [Strings.aboutNoLicences])
        XCTAssertEqual(m.itemH, 30)
    }

    func testFocusStartsOnTheFirstButtonAndTabWraps() {
        var m = model()
        XCTAssertEqual(m.focus, .licences)
        XCTAssertEqual(m.key(.tab(backwards: false)), .none)
        XCTAssertEqual(m.focus, .notices)
        _ = m.key(.tab(backwards: false))
        XCTAssertEqual(m.focus, .close)
        _ = m.key(.left)
        XCTAssertEqual(m.focus, .notices)
        XCTAssertTrue(m.focusVisible)
        XCTAssertEqual(model(licences: false, notices: false).focus, .close)
    }

    func testReturnAndSpaceActivateTheFocusedPart() {
        var m = model()
        XCTAssertEqual(m.key(.activate), .openLicences)
        _ = m.key(.right)
        XCTAssertEqual(m.key(.activate), .openNotices)
        _ = m.key(.right)
        XCTAssertEqual(m.key(.activate), .close)
    }

    func testClickingHidesTheFocusRingAndAsksForTheAction() {
        var m = model()
        m.focusVisible = true
        XCTAssertEqual(m.click(.notices), .openNotices)
        XCTAssertFalse(m.focusVisible)
        XCTAssertEqual(m.focus, .notices)
    }

    func testArrowsScrollByALineWithinTheLimits() {
        var m = model(height: 300)
        XCTAssertGreaterThan(m.maxScroll, 0)
        _ = m.key(.up)
        XCTAssertEqual(m.scroll, 0)
        _ = m.key(.down)
        XCTAssertEqual(m.scroll, 48)
        m.scrollKey(.end)
        XCTAssertEqual(m.scroll, m.maxScroll)
        _ = m.key(.down)
        XCTAssertEqual(m.scroll, m.maxScroll)
        m.scrollKey(.page(-1))
        XCTAssertEqual(m.scroll, m.maxScroll - (300 - 76 - 8 - 48))
        m.scrollKey(.home)
        XCTAssertEqual(m.scroll, 0)
    }

    func testATallWindowNeedsNoScroll() {
        XCTAssertEqual(model(height: 2000).maxScroll, 0)
        var m = model(height: 400)
        m.scrollKey(.end)
        m.setHeight(2000)
        XCTAssertEqual(m.scroll, 0)
    }

    func testFocusingAScrolledAwayButtonBringsItBack() {
        var m = model(height: 300)
        m.scrollKey(.end)
        for _ in 0..<3 { _ = m.key(.tab(backwards: false)) }  // notices, close, licences
        let r = m.rect(of: .licences)!
        XCTAssertEqual(m.focus, .licences)
        XCTAssertGreaterThanOrEqual(r.minY, Theme.settingsHeaderH)
    }

    func testButtonsScrolledUnderTheHeaderAreNotClickable() {
        var m = model(height: 400)
        let before = m.rect(of: .licences)!
        XCTAssertEqual(m.hit(before.midX, before.midY), .licences)
        m.scrollBy(m.maxScroll)
        let after = m.rect(of: .licences)!
        XCTAssertLessThan(after.minY, Theme.settingsHeaderH)
        XCTAssertNil(m.hit(after.midX, Theme.settingsHeaderH - 5))
        let close = AboutPanelModel.closeRect
        XCTAssertEqual(m.hit(close.midX, close.midY), .close)
    }
}

@MainActor
final class AboutViewTests: XCTestCase {
    private func makePanel() -> (NSWindow, AboutPanelView, () -> [AboutOutcome]) {
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 1000, height: 800), styleMask: [.titled], backing: .buffered, defer: true)
        let content = AboutContent(components: AboutComponents.parse(sampleReadme), hasLicences: true, hasNotices: true)
        let panel = AboutPanelView(model: AboutPanelModel(version: "0.1.0", content: content, height: 776))
        panel.frame = NSRect(x: 628, y: 12, width: 360, height: 776)
        window.contentView!.addSubview(panel)
        panel.layoutSubtreeIfNeeded()
        var seen: [AboutOutcome] = []
        panel.onOutcome = { seen.append($0) }
        return (window, panel, { seen })
    }

    func testThePanelIsAGroupWithTheAboutLabel() {
        let (_, panel, _) = makePanel()
        XCTAssertTrue(panel.isAccessibilityElement())
        XCTAssertEqual(panel.accessibilityRole(), .group)
        XCTAssertEqual(panel.accessibilityLabel(), "Informazioni su Lanterna")
    }

    func testTheTreeHasTheButtonsTheVersionAndOneTextPerComponent() throws {
        let (_, panel, _) = makePanel()
        let children = try XCTUnwrap(panel.content.accessibilityChildren() as? [NSAccessibilityElement])
        let buttons = children.filter { $0.accessibilityRole() == .button }.map { $0.accessibilityLabel() }
        XCTAssertEqual(buttons, ["Chiudi informazioni", "Apri le licenze", "Note sulle terze parti"])
        let texts = children.filter { $0.accessibilityRole() == .staticText }.map { $0.accessibilityLabel() ?? "" }
        XCTAssertEqual(texts.first, "Versione 0.1.0")
        XCTAssertEqual(texts.count, 1 + 5)
        XCTAssertEqual(texts[1], "mpv, 0.42.0, LGPL-2.1-or-later")
        XCTAssertTrue(children.allSatisfy { $0.isAccessibilityEnabled() })
    }

    func testAccessibilityFramesAreNotMirrored() throws {
        let (window, panel, _) = makePanel()
        let children = try XCTUnwrap(panel.content.accessibilityChildren() as? [NSAccessibilityElement])
        let top = window.frame.maxY - window.frame.height + window.contentView!.bounds.height
        let close = try XCTUnwrap(children.first { $0.accessibilityLabel() == Strings.aboutClose })
        XCTAssertEqual(top - close.accessibilityFrame().maxY, 12 + 18, accuracy: 1)
        let licences = try XCTUnwrap(children.first { $0.accessibilityLabel() == Strings.aboutOpenLicences })
        XCTAssertEqual(top - licences.accessibilityFrame().maxY, 12 + 250, accuracy: 1)
        XCTAssertEqual(licences.accessibilityFrame().width, 312, accuracy: 0.5)
    }

    func testPressingThroughAccessibilityAsksForTheAction() throws {
        let (_, panel, outcomes) = makePanel()
        let children = try XCTUnwrap(panel.content.accessibilityChildren() as? [NSAccessibilityElement])
        let notices = try XCTUnwrap(children.first { $0.accessibilityLabel() == Strings.aboutOpenNotices })
        XCTAssertTrue(notices.accessibilityPerformPress())
        XCTAssertEqual(outcomes(), [.openNotices])
    }

    func testKeysReachTheModelThroughTheView() {
        let (_, panel, outcomes) = makePanel()
        panel.handle(key: .right)
        panel.handle(key: .activate)
        XCTAssertEqual(outcomes(), [.openNotices])
        panel.handle(scroll: .end)
        XCTAssertEqual(panel.model.scroll, panel.model.maxScroll)
    }

    func testTheContextMenuEndsWithAbout() {
        var s = MenuState()
        s.aboutEnabled = true
        guard case .item(let action, let title, _, let enabled, _)? = MenuModel.contextMenu(s).last else { return XCTFail("no item") }
        XCTAssertEqual(action, .openAbout)
        XCTAssertEqual(title, "Informazioni su Lanterna")
        XCTAssertTrue(enabled)
        let before = MenuModel.contextMenu(s).dropLast().last
        guard case .item(.openSettings, _, _, _, _)? = before else { return XCTFail("settings must come right before") }
    }
}
