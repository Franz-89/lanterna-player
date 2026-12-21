import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// The question asked when a low-resolution Insta360 preview is opened and its original is beside it: the rules on
/// the names and the disk, then the real window, controls and player answering the sheet.
@MainActor
final class Insta360FullResolutionTests: XCTestCase {
    private var folder: URL!
    private var clips: NetworkClips!
    private var app: AppFixture?

    private let preview = "LRV_20220625_140410_11_008.lrv"
    private let primary = "VID_20220625_140410_00_008.insv"
    private let twin = "VID_20220625_140410_10_008.insv"

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-lrv-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDown() {
        app?.close()
        try? FileManager.default.removeItem(at: folder)
    }

    private func path(_ name: String) -> String { folder.appendingPathComponent(name).path }

    /// Plain files with the names of a split recording. `real` get the content of a playable clip.
    private func makeRecording(complete: Bool, playable: Bool = false) throws {
        var names = [preview]
        if complete { names += [primary, twin] }
        for name in names {
            if playable {
                try FileManager.default.copyItem(at: clips.served.appendingPathComponent("clip.mp4"), to: folder.appendingPathComponent(name))
            } else {
                FileManager.default.createFile(atPath: path(name), contents: Data())
            }
        }
    }

    // MARK: The rules

    func testOnlyNamesOfPreviewsMayBeOneAndNothingIsReadForOthers() {
        XCTAssertTrue(Insta360FullResolution.mayBePreview("/a/LRV_20220625_140410_11_008.lrv"))
        XCTAssertTrue(Insta360FullResolution.mayBePreview("/a/lrv_20220625_140410_11_008.INSV"))
        XCTAssertFalse(Insta360FullResolution.mayBePreview("/a/VID_20220625_140410_00_008.insv"))
        XCTAssertFalse(Insta360FullResolution.mayBePreview("/a/LRV_clip.mp4"))
        XCTAssertFalse(Insta360FullResolution.mayBePreview("http://host/LRV_20220625_140410_11_008.lrv"), "an address never defers the preload")
        XCTAssertFalse(Insta360FullResolution.mayOffer(for: .single("http://host/LRV_20220625_140410_11_008.lrv")))
    }

    func testThePreviewIsReplacedByItsCompleteOriginalOnly() throws {
        try makeRecording(complete: false)
        XCTAssertNil(Insta360FullResolution.fullResolution(for: .single(path(preview))), "the original is not there")
        FileManager.default.createFile(atPath: path(primary), contents: Data())
        XCTAssertNil(Insta360FullResolution.fullResolution(for: .single(path(preview))), "half of a split recording is not complete")
        FileManager.default.createFile(atPath: path(twin), contents: Data())
        XCTAssertEqual(Insta360FullResolution.fullResolution(for: .single(path(preview))), .single(path(primary)))
        XCTAssertNil(Insta360FullResolution.fullResolution(for: .single(path(primary))), "an original is not a preview")
        XCTAssertNil(Insta360FullResolution.fullResolution(for: .single(path("LRV_20220625_140410_11_009.lrv"))), "a preview that is gone")
    }

    func testOnlyTheEntryThatStartsPlayingIsAskedAbout() throws {
        try makeRecording(complete: true)
        let note = path("notes.txt")
        let other = path("LRV_20220625_150000_11_001.lrv")
        for name in ["notes.txt", "LRV_20220625_150000_11_001.lrv", "VID_20220625_150000_00_001.insv", "VID_20220625_150000_10_001.insv"] {
            FileManager.default.createFile(atPath: path(name), contents: Data())
        }
        // The preview starts: it is replaced where it stands, the rest of the playlist is as it was.
        XCTAssertEqual(
            Insta360FullResolution.fullResolution(for: .playlist([note, path(preview), other])),
            .playlist([note, path(primary), other]))
        // Another preview later in the list is not the one that starts.
        XCTAssertNil(Insta360FullResolution.fullResolution(for: .playlist([path(primary), path(preview)])))
    }

    func testTheQuestionIsTheWindowsOneWithItsButtons() {
        XCTAssertEqual(Insta360FullResolution.text, "\(Strings.text(.insta360FullQuestion))\n\n\(Strings.text(.insta360FullDetail))")
        let alert = ConfirmDialog.makeAlert(Insta360FullResolution.text, buttons: .fullResolution)
        XCTAssertEqual(alert.buttons.map(\.title), [Strings.text(.insta360PlayFull), Strings.text(.insta360KeepPreview)])
        XCTAssertEqual(alert.buttons[0].keyEquivalent, "\r", "playing the original is the default")
        XCTAssertEqual(alert.buttons[1].keyEquivalent, "\u{1b}", "Esc keeps the preview")
    }

    // MARK: On the real window

    private func start() throws -> AppFixture {
        clips = try NetworkClips.make()
        let fixture = try AppFixture()
        app = fixture
        fixture.window.orderFront(nil)
        return fixture
    }

    private func waitForSheet(_ app: AppFixture) -> NSAlert? {
        AppFixture.wait(timeout: 10) { app.delegate.fullResolutionAlert != nil && app.window.attachedSheet != nil }
        return app.delegate.fullResolutionAlert
    }

    private func waitForFile(_ app: AppFixture, _ path: String) -> Bool {
        AppFixture.wait(timeout: 15) { app.controls.hasMedia && app.controls.info?.path == path }
    }

    func testPlayingTheOriginalAsksOnceInASheetAndStartsOnlyTheOriginal() throws {
        let app = try start()
        try makeRecording(complete: true, playable: true)
        app.delegate.open(.single(path(preview)))
        let alert = try XCTUnwrap(waitForSheet(app), "the question did not appear")
        XCTAssertFalse(app.controls.hasMedia, "nothing plays before the answer")
        XCTAssertEqual(alert.buttons.first?.title, Strings.text(.insta360PlayFull))
        alert.buttons[0].performClick(nil)
        XCTAssertTrue(waitForFile(app, path(primary)), "logged: \(app.logged)")
        XCTAssertNil(app.window.attachedSheet)
        XCTAssertNil(app.delegate.fullResolutionAlert)
        XCTAssertFalse(app.controls.info?.insta360Preview ?? true)
    }

    func testKeepingThePreviewPlaysTheFileThatWasOpened() throws {
        let app = try start()
        try makeRecording(complete: true, playable: true)
        app.delegate.open(.single(path(preview)))
        let alert = try XCTUnwrap(waitForSheet(app))
        alert.buttons[1].performClick(nil)
        XCTAssertTrue(waitForFile(app, path(preview)), "logged: \(app.logged)")
    }

    func testAnOrdinaryFileAndAPreviewWithoutOriginalPlayAtOnceWithoutAsking() throws {
        let app = try start()
        try makeRecording(complete: false, playable: true)
        app.delegate.open(.single(path(preview)))
        XCTAssertTrue(waitForFile(app, path(preview)), "logged: \(app.logged)")
        XCTAssertNil(app.window.attachedSheet)
        app.delegate.open(.single(clips.first))
        XCTAssertTrue(waitForFile(app, clips.first))
        XCTAssertNil(app.window.attachedSheet)
    }

    func testASecondFileOpenedWhileTheQuestionIsUpWinsAndTheFirstNeverStarts() throws {
        let app = try start()
        try makeRecording(complete: true, playable: true)
        app.delegate.open(.single(path(preview)))
        _ = try XCTUnwrap(waitForSheet(app))
        let load = app.controls.loadID
        app.delegate.open(.single(clips.first))
        XCTAssertNil(app.delegate.fullResolutionAlert, "the question went with the request it belonged to")
        XCTAssertTrue(waitForFile(app, clips.first), "logged: \(app.logged)")
        XCTAssertEqual(app.controls.loadID ?? 0, (load ?? 0) + 1, "one load: the preview and its original never started")
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        XCTAssertEqual(app.controls.info?.path, clips.first)
        XCTAssertNil(app.window.attachedSheet)
    }

    func testASecondPreviewReplacesTheFirstQuestion() throws {
        let app = try start()
        try makeRecording(complete: true, playable: true)
        for name in ["LRV_20220625_150000_11_001.lrv", "VID_20220625_150000_00_001.insv", "VID_20220625_150000_10_001.insv"] {
            try FileManager.default.copyItem(at: clips.served.appendingPathComponent("clip.mp4"), to: folder.appendingPathComponent(name))
        }
        app.delegate.open(.single(path(preview)))
        let first = try XCTUnwrap(waitForSheet(app))
        app.delegate.open(.single(path("LRV_20220625_150000_11_001.lrv")))
        XCTAssertTrue(AppFixture.wait { app.delegate.fullResolutionAlert != nil && app.delegate.fullResolutionAlert !== first })
        XCTAssertFalse(app.controls.hasMedia, "the second preview is asked about, not played at once")
        XCTAssertNotNil(app.window.attachedSheet)
        app.delegate.fullResolutionAlert?.buttons[0].performClick(nil)
        XCTAssertTrue(waitForFile(app, path("VID_20220625_150000_00_001.insv")), "logged: \(app.logged)")
    }

    func testAPreviewThatArrivesBeforeThePlayerIsReadyAsksAfterwards() throws {
        let app = try start()
        try makeRecording(complete: true, playable: true)
        let player = app.delegate.controller
        app.delegate.controller = nil
        app.delegate.open(.single(path(preview)))
        XCTAssertEqual(app.delegate.pendingFile, .single(path(preview)))
        XCTAssertNil(app.window.attachedSheet)
        app.delegate.controller = player
        if let file = app.delegate.pendingFile { app.delegate.open(file) }
        let alert = try XCTUnwrap(waitForSheet(app))
        alert.buttons[0].performClick(nil)
        XCTAssertTrue(waitForFile(app, path(primary)), "logged: \(app.logged)")
    }

    func testAnotherRouteStartingAFileEndsAQuestionAndALookupThatWait() throws {
        let app = try start()
        try makeRecording(complete: true, playable: true)
        app.delegate.open(.single(clips.first))
        XCTAssertTrue(waitForFile(app, clips.first))
        // The lookup has not come back yet when the folder step starts.
        app.delegate.open(.single(path(preview)))
        app.delegate.controller?.stepFile(forward: true)
        RunLoop.main.run(until: Date().addingTimeInterval(0.6))
        XCTAssertNil(app.delegate.fullResolutionAlert)
        XCTAssertNil(app.window.attachedSheet, "the dropped lookup asks nothing")
        // A question already on screen goes when a playlist item starts.
        app.delegate.open(.single(path(preview)))
        _ = try XCTUnwrap(waitForSheet(app))
        app.delegate.controller?.playPlaylistItem(index: 0, path: clips.first, resume: false, failed: {})
        XCTAssertNil(app.delegate.fullResolutionAlert)
        XCTAssertTrue(AppFixture.wait { app.window.attachedSheet == nil })
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        XCTAssertNotEqual(app.controls.info?.path, path(preview))
        XCTAssertNotEqual(app.controls.info?.path, path(primary))
    }

    func testQuittingEndsTheQuestionAndNothingStartsAfterwards() throws {
        let app = try start()
        try makeRecording(complete: true, playable: true)
        app.delegate.open(.single(path(preview)))
        _ = try XCTUnwrap(waitForSheet(app))
        app.delegate.applicationWillTerminate(Notification(name: NSApplication.willTerminateNotification))
        XCTAssertNil(app.delegate.fullResolutionAlert)
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        XCTAssertFalse(app.controls.hasMedia)
    }
}
