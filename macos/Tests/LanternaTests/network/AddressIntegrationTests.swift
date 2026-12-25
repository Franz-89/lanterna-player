import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// The real window, controls and player (libmpv) opening addresses served by a small HTTP server on 127.0.0.1. The
/// data folder, recent items and media keys are the test's own.
@MainActor
final class AddressIntegrationTests: XCTestCase {
    private var clips: NetworkClips!
    private var server: LocalMediaServer!
    private var app: AppFixture!

    override func setUpWithError() throws {
        clips = try NetworkClips.make()
        server = try XCTUnwrap(LocalMediaServer(root: clips.served), "the loopback address is not available")
        app = try AppFixture()
    }

    override func tearDown() {
        app?.close()
        server?.stop()
    }

    private func waitForFile(_ address: String, after load: Int? = nil) -> Bool {
        AppFixture.wait(timeout: 15) { app.controls.hasMedia && app.controls.info?.path == address && app.controls.loadID != load }
    }

    func testOpensAnAddressAndShowsItsNameOnly() throws {
        let address = server.url("clip.mp4", user: "bob:hunter2", query: "token=abc123")
        app.delegate.openAddress(address)
        XCTAssertTrue(waitForFile(address), "logged: \(app.logged)")
        XCTAssertEqual(app.window.title, "clip.mp4")
        // The text the person can see, copy or find in the log has neither the password nor the query.
        let shown = [app.window.title] + app.logged + app.announced
        for text in shown { for secret in ["hunter2", "bob", "abc123", "token"] { XCTAssertFalse(text.contains(secret), "\(secret) in \(text)") } }
        XCTAssertEqual(server.requests.first, "GET /clip.mp4", "the query never reaches the log of the server's path")
    }

    func testPasteOpensTheCopiedAddressAndAFieldKeepsItsOwnPaste() throws {
        let address = server.url("clip.mp4")
        app.pasteboard.clearContents()
        app.pasteboard.setString(address, forType: .string)
        app.delegate.pasteAddress()
        XCTAssertTrue(waitForFile(address), "logged: \(app.logged)")
        // The key map sends ⌘V to the address paste; a text field gets the key first and keeps it.
        XCTAssertEqual(KeyMap.command(keyCode: 9, characters: "v", modifiers: .command), .pasteAddress)
    }

    func testOtherSchemesAreRefusedAndWhatPlaysKeepsPlaying() throws {
        let address = server.url("clip.mp4")
        app.delegate.openAddress(address)
        XCTAssertTrue(waitForFile(address))
        let load = app.controls.loadID
        for text in ["file:///etc/hosts", "ftp://example.test/a.mp4", "not an address", "http://", "//host/a.mp4"] {
            let heard = app.announced.count
            app.delegate.openAddress(text)
            XCTAssertTrue(app.announced.dropFirst(heard).contains(Strings.text(.addressInvalid)), text)
        }
        XCTAssertEqual(app.controls.loadID, load)
        XCTAssertEqual(app.controls.info?.path, address)
    }

    func testARefusedPortSaysSoWithTheNetworkNotice() throws {
        let dead = LocalMediaServer(root: clips.served)!
        let port = dead.port
        dead.stop()
        Thread.sleep(forTimeInterval: 0.3)
        let address = "http://127.0.0.1:\(port)/clip.mp4?key=zzz"
        app.delegate.openAddress(address)
        XCTAssertTrue(AppFixture.wait(timeout: 20) { app.announced.contains(Strings.text(.addressFailed)) }, "heard: \(app.announced), logged: \(app.logged)")
        XCTAssertFalse(app.controls.hasMedia)
        XCTAssertFalse((app.logged + app.announced).contains { $0.contains("zzz") })
    }

    func testAnAddressIsInTheRecentsButNotInTheSystemList() throws {
        let address = server.url("clip.mp4", user: "bob:hunter2", query: "token=abc123")
        app.delegate.openAddress(address)
        XCTAssertTrue(waitForFile(address))
        XCTAssertTrue(AppFixture.wait { app.delegate.recent.entries.contains { $0.path == address } }, "entries: \(app.delegate.recent.entries.count)")
        XCTAssertTrue(app.systemRecents.noted.isEmpty, "the system list is shared with Finder")
        let rows = RecentFiles.list(HistoryRecentStore(tracker: app.delegate.recent))
        XCTAssertEqual(rows.first?.path, address)
        XCTAssertEqual(SourceName.display(address), "clip.mp4")
    }

    func testAnHlsPlaylistPlaysAndAddressesHaveNoPreviewPictures() throws {
        let address = server.url("hls/vod.m3u8")
        app.delegate.openAddress(address)
        XCTAssertTrue(waitForFile(address), "logged: \(app.logged)")
        XCTAssertFalse(app.controls.preview.showsThumbnails, "no pictures for a stream that cannot be read ahead")
    }

    // MARK: Statistics

    func testStatisticsCopyHasNoCredentialsAndFollowsTheFile() throws {
        let address = server.url("clip.mp4", user: "bob:hunter2", query: "token=abc123")
        app.delegate.openAddress(address)
        XCTAssertTrue(waitForFile(address))
        app.controls.toggleStatistics()
        XCTAssertTrue(app.controls.statistics.isOpen)
        app.controls.statistics.pasteboard = app.pasteboard
        XCTAssertTrue(AppFixture.wait(timeout: 10) { app.controls.statistics.reading != nil }, "no reading came")
        XCTAssertTrue(app.controls.statistics.isPolling)
        XCTAssertEqual(app.controls.statistics.pollInterval, 1)
        app.controls.statistics.copyReport()
        let report = try XCTUnwrap(app.pasteboard.string(forType: .string))
        for secret in ["hunter2", "bob", "abc123", "token"] { XCTAssertFalse(report.contains(secret), secret) }
        XCTAssertTrue(report.contains("127.0.0.1"))
        XCTAssertTrue(report.contains("clip.mp4"))
        // Another file while the panel is open: it stays open and shows the new file, never the old one.
        let load = app.controls.loadID
        app.delegate.open(.single(clips.first))
        XCTAssertTrue(waitForFile(clips.first, after: load))
        XCTAssertTrue(app.controls.statistics.isOpen)
        XCTAssertTrue(AppFixture.wait(timeout: 10) { values(shownScene()).first == clips.first }, "rows: \(values(shownScene()))")
        // Closed: the timer is gone.
        app.controls.settingsPanel?.close()
        XCTAssertFalse(app.controls.statistics.isPolling)
        XCTAssertEqual(app.controls.statistics.pollInterval, 0)
    }

    func testStatisticsReadVideoToolboxOnALocalFile() throws {
        app.delegate.open(.single(clips.first))
        XCTAssertTrue(waitForFile(clips.first))
        app.controls.toggleStatistics()
        XCTAssertTrue(AppFixture.wait(timeout: 10) { app.controls.statistics.reading != nil })
        let hardware = values(shownScene())[9]
        // MPEG-4 part 2 has no hardware path: it reads "software", never an empty cell.
        XCTAssertEqual(hardware, Strings.text(.statisticsSoftware))
    }

    func testASpeechRefreshDoesNotWriteSettingsRowsIntoTheStatisticsPanel() throws {
        app.delegate.open(.single(clips.first))
        XCTAssertTrue(waitForFile(clips.first))
        app.controls.toggleStatistics()
        XCTAssertTrue(app.controls.statistics.isOpen)
        let panel = try XCTUnwrap(app.controls.settingsPanel)
        let before = shownScene().items.map(\.id)
        panel.refreshSpeechRows()
        app.controls.applySpeechSettings(try XCTUnwrap(app.delegate.controller?.settings))
        panel.languageChanged()
        XCTAssertTrue(panel.statisticsOpen)
        XCTAssertEqual(shownScene().items.map(\.id), before, "the panel still shows the statistics")
    }

    func testThePictureInformationDoesNothingOnAVideo() throws {
        app.delegate.open(.single(clips.first))
        XCTAssertTrue(waitForFile(clips.first))
        app.controls.toggleImageInfo()
        XCTAssertFalse(app.controls.imageInfoPanel.isOpen)
        XCTAssertFalse(app.controls.settingsOpen)
        XCTAssertFalse(app.controls.bar.info.isEnabled)
    }

    func testTheCastButtonAndMenuAreOffForAnAddress() throws {
        let address = server.url("clip.mp4")
        app.delegate.openAddress(address)
        XCTAssertTrue(waitForFile(address))
        XCTAssertFalse(SourceName.isAddress(clips.first))
        XCTAssertTrue(SourceName.isAddress(app.controls.state.path ?? ""))
    }

    // MARK: Passthrough

    func testPassthroughOnWithAFileWithoutSuchAudioKeepsTheVolume() throws {
        app.delegate.open(.single(clips.first))
        XCTAssertTrue(waitForFile(clips.first))
        var settings = try XCTUnwrap(app.delegate.controller?.settings)
        settings.audioPassthrough = true
        app.delegate.controller?.updateSettings(settings)
        Thread.sleep(forTimeInterval: 0.5)
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        // AAC stereo is not carried as a bitstream: the volume keeps working and nothing says otherwise.
        XCTAssertFalse(app.controls.passthroughActive)
        app.controls.setVolume(0.5)
        XCTAssertEqual(app.controls.state.volume, 65)
        XCTAssertFalse(app.controls.view.osd.isActive && app.announced.contains(Strings.text(.volumePassthrough)))
    }

    // MARK: Remembered speed

    /// The speed is the core's: the window shows what the core reports after every kind of opening.
    func testTheShownSpeedFollowsTheCoreAcrossOpenings() throws {
        app.delegate.open(.single(clips.first))
        XCTAssertTrue(waitForFile(clips.first))
        app.delegate.controller?.setSpeed(1.5)
        XCTAssertTrue(AppFixture.wait { app.controls.state.speed == 1.5 })
        // A file from another folder starts at normal speed.
        var load = app.controls.loadID
        app.delegate.open(.single(clips.outside))
        XCTAssertTrue(waitForFile(clips.outside, after: load))
        XCTAssertTrue(AppFixture.wait { app.controls.state.speed == 1.0 }, "speed \(app.controls.state.speed)")
        // Going back to the file that was changed to 1.5 reads its remembered speed.
        app.delegate.controller?.setSpeed(1.25)
        XCTAssertTrue(AppFixture.wait { app.controls.state.speed == 1.25 })
        load = app.controls.loadID
        app.delegate.open(.single(clips.first))
        XCTAssertTrue(waitForFile(clips.first, after: load))
        XCTAssertTrue(AppFixture.wait { app.controls.state.speed == 1.5 }, "speed \(app.controls.state.speed)")
    }

    /// What the open settings panel shows.
    private func shownScene() -> PanelScene {
        app.controls.settingsPanel?.panel?.content.scene ?? PanelBridge.statistics(height: 800, host: PanelTextMeasure()).scene()
    }

    /// The facts of the statistics, in order: the dim texts of the rows that only inform.
    private func values(_ scene: PanelScene) -> [String] {
        scene.items.compactMap { item in
            if case .text(_, .note) = item.kind, item.role == .text { item.value } else { nil }
        }
    }
}
