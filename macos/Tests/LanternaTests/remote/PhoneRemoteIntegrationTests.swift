import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// The real window, controls, input and player, with this process acting as the phone: it fetches the page with
/// `URLSession` from the address the panel shows (the session serves this Mac only, so nothing depends on the network
/// the test runs on) and posts the commands a browser would.
@MainActor
final class PhoneRemoteIntegrationTests: XCTestCase {
    private var window: PlayerWindow!
    private var controls: ControlsController!
    private var controller: PlayerController!
    private var input: InputController!
    private var ran: [MenuAction] = []
    private var data: URL!
    private let session = URLSession(configuration: .ephemeral)

    override func setUp() async throws {
        _ = NSApplication.shared
        guard FileManager.default.fileExists(atPath: LibMpv.path) else { throw XCTSkip("libmpv is not installed") }
        let samples = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("samples")
        guard FileManager.default.fileExists(atPath: samples.appendingPathComponent("multi-audio-subs.mkv").path) else {
            throw XCTSkip("samples/multi-audio-subs.mkv is missing")
        }
        sampleFolder = samples
        data = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-remote-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: data, withIntermediateDirectories: true)
        let settings = Settings.forTests()
        let options = [("vo", "null"), ("ao", "null"), ("pause", "yes")].map { MpvOption(key: $0.0, value: $0.1) }
        controller = try PlayerController(settings: settings) { listener in
            try Player(
                libmpvPath: LibMpv.path, dataDir: data.path, renderApi: false, mpvOptions: options, settings: settings,
                listener: listener)
        }
        window = PlayerWindow()
        window.setContentSize(NSSize(width: 1000, height: 700))
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 1000, height: 700))
        window.contentView = root
        controls = ControlsController(window: window)
        controls.view.frame = root.bounds
        root.addSubview(controls.view)
        input = InputController(window: window, controls: controls, player: { [weak self] in self?.controller })
        window.input = input
        controls.gearSource = GearSource(state: { MenuState() }, run: { [weak self] in self?.ran.append($0) })
        controls.connect(player: controller)
        controller.onFileLoaded = { [unowned self] info in controls.fileLoaded(info) }
        controls.phoneRemote.thisMacOnly = true
        controls.phoneRemote.ask = { $0(true) }
    }

    override func tearDown() async throws {
        controls?.createdPhoneRemote?.shutdown()
        controls?.closeGear()
        controls?.cast.shutdown()
        controls?.speech.shutdown()
        controller?.shutdown()
        // The controls may outlive the test inside the player's callbacks: they must not follow a window that is gone.
        if let controls { NotificationCenter.default.removeObserver(controls) }
        window?.close()
        controller = nil
        if let data { try? FileManager.default.removeItem(at: data) }
        input = nil
        controls = nil
        window = nil
        // Let the player's last callbacks, queued on the main thread, run before the next test starts.
        try await Task.sleep(nanoseconds: 150_000_000)
    }

    private var sampleFolder: URL!

    private func open(_ name: String) async throws {
        let path = sampleFolder.appendingPathComponent(name).path
        controller.open(.single(path), refused: { XCTFail("refused: \($0)") }, failed: { XCTFail("failed: \($0)") })
        try await until("the file loads") { self.controls.hasMedia && self.controls.info?.path == path }
    }

    private func until(_ what: String, timeout: TimeInterval = 10, _ condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(timeout)
        while !condition() {
            if Date() > end { XCTFail("timed out waiting for: \(what)"); throw CancellationError() }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    // MARK: The phone

    private var base: URL { URL(string: controls.phoneRemote.session!.address)! }

    private func fetch(_ path: String, from url: URL? = nil) async throws -> (Data, Int) {
        let root = url ?? base
        let target = path.isEmpty ? root : URL(string: path, relativeTo: root)!.absoluteURL
        let (body, response) = try await session.data(from: target)
        return (body, (response as! HTTPURLResponse).statusCode)
    }

    private func send(_ json: String) async throws -> Int {
        var request = URLRequest(url: URL(string: "command", relativeTo: base)!.absoluteURL)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = Data(json.utf8)
        let (_, response) = try await session.data(for: request)
        return (response as! HTTPURLResponse).statusCode
    }

    /// The panel the menu item opens, switched on.
    private func switchOn() async throws {
        controls.showPhoneRemote()
        try await until("the remote starts") { self.controls.phoneRemote.isOn }
    }

    /// Opens the state stream like the page does; `next()` gives the following state the phone is told.
    private func stream() async throws -> AsyncLineSequence<URLSession.AsyncBytes>.AsyncIterator {
        let (bytes, response) = try await session.bytes(from: URL(string: "events", relativeTo: base)!.absoluteURL)
        XCTAssertEqual((response as? HTTPURLResponse)?.statusCode, 200)
        return bytes.lines.makeAsyncIterator()
    }

    private func state(_ lines: inout AsyncLineSequence<URLSession.AsyncBytes>.AsyncIterator) async throws -> [String: Any] {
        while let line = try await lines.next() {
            if line.hasPrefix("data: "), let object = try JSONSerialization.jsonObject(with: Data(line.dropFirst(6).utf8)) as? [String: Any] {
                return object
            }
        }
        XCTFail("the stream ended")
        return [:]
    }

    // MARK: Tests

    func testNothingListensUntilTheUserOpensThePanel() {
        // The setup made the controller (to serve this Mac only) but nothing was started: no bridge object, no session.
        XCTAssertNil(controls.phoneRemote.remote)
        XCTAssertFalse(controls.phoneRemote.isOn || controls.phoneRemote.isStarting)
        XCTAssertFalse(controls.settingsOpen)
    }

    func testThePanelShowsTheQrCodeTheAddressTheCodeAndTheTurnOffButton() async throws {
        try await switchOn()
        let remote = controls.phoneRemote
        XCTAssertTrue(controls.settingsPanel?.remoteOpen ?? false)
        let scene = try XCTUnwrap(controls.settingsPanel?.panel?.content.scene)
        func named(_ key: Key) -> PanelItem? { scene.items.first { $0.name == Strings.text(key) } }
        let address = remote.session!.address
        XCTAssertEqual(named(.remoteCopy)?.value, address)
        XCTAssertFalse(address.contains("?") || address.contains("@"))
        XCTAssertTrue(address.hasPrefix("http://127.0.0.1:"))
        XCTAssertEqual(named(.remoteStop)?.value, Strings.text(.remoteNoPhones))
        XCTAssertEqual(named(.remoteCode)?.value, remote.session!.code)
        // The picture is the one of the address shown.
        let picture = scene.items.compactMap { item -> (UInt32, [Bool])? in
            if case .qr(let size, let modules) = item.kind { (size, modules) } else { nil }
        }.first
        XCTAssertEqual(picture?.0, 33)
        XCTAssertEqual(remote.session!.qr!.modules, picture?.1)
        XCTAssertEqual(address, "http://127.0.0.1:\(base.port!)/r/\(remote.session!.code)/")
        XCTAssertEqual(scene.items.first { $0.focused }?.name, Strings.text(.remoteCopy), "opens on copy, not on turn off")
    }

    func testThePageIsServedAndAWrongCodeIsRefused() async throws {
        try await switchOn()
        let (page, status) = try await fetch("")
        XCTAssertEqual(status, 200)
        XCTAssertTrue(String(decoding: page, as: UTF8.self).contains("<html"))
        let (config, _) = try await fetch("config")
        XCTAssertTrue(String(decoding: config, as: UTF8.self).contains(Strings.text(.remoteTitle)))
        let wrong = URL(string: "http://127.0.0.1:\(base.port!)/r/00000000000000000000000000000000/")!
        let (_, refused) = try await fetch("", from: wrong)
        XCTAssertEqual(refused, 404)
    }

    func testStateStreamsToThePhoneAndCommandsDrivePlayback() async throws {
        try await open("multi-audio-subs.mkv")
        try await switchOn()
        var lines = try await stream()
        var first = try await state(&lines)
        XCTAssertEqual(first["media"] as? Bool, true)
        XCTAssertEqual(first["paused"] as? Bool, true)
        XCTAssertEqual(first["volume_max"] as? Double, 130)
        XCTAssertNil(first["path"])
        XCTAssertEqual(controls.phoneRemote.clients, ["127.0.0.1"])
        XCTAssertTrue(controls.phoneRemote.isPolling, "the refresh runs while a phone is connected")
        // Play.
        var status = try await send(#"{"command":"play_pause"}"#)
        XCTAssertEqual(status, 204)
        try await until("playing") { self.controls.localState.paused == false }
        first = try await state(&lines)
        // Seek.
        status = try await send(#"{"command":"seek_to","value":3.0}"#)
        XCTAssertEqual(status, 204)
        try await until("seeked") { self.controls.localState.position >= 2.9 }
        // Volume goes through the bar's path, which also moves the slider's state.
        status = try await send(#"{"command":"volume","value":40.0}"#)
        XCTAssertEqual(status, 204)
        try await until("volume") { self.controls.localState.volume == 40 }
        try await until("volume at the player") { self.controller.currentState()?.volume == 40 }
        // Mute, then the same again.
        _ = try await send(#"{"command":"mute"}"#)
        try await until("muted") { self.controller.currentState()?.muted == true }
        // Out-of-range and unknown commands never reach the player.
        let refused = try await send(#"{"command":"volume","value":900.0}"#)
        XCTAssertEqual(refused, 400)
        let unknown = try await send(#"{"command":"quit"}"#)
        XCTAssertEqual(unknown, 400)
    }

    func testTracksSpeedAndFullScreenUseTheMenuActions() async throws {
        try await open("multi-audio-subs.mkv")
        try await switchOn()
        let tracks = controls.info?.tracks ?? []
        let audio = tracks.first { $0.kind == .audio }!.id, subtitle = tracks.first { $0.kind == .subtitle }!.id
        _ = try await send(#"{"command":"audio","value":\#(audio)}"#)
        _ = try await send(#"{"command":"subtitle","value":\#(subtitle)}"#)
        _ = try await send(#"{"command":"subtitle","value":null}"#)
        _ = try await send(#"{"command":"speed","value":1.5}"#)
        // A track that is not in the file is ignored.
        _ = try await send(#"{"command":"audio","value":9999}"#)
        try await until("the actions") { self.ran.count == 4 }
        XCTAssertEqual(ran, [.audio(audio), .subtitle(subtitle), .subtitle(nil), .speed(1.5)])
        try await Task.sleep(nanoseconds: 200_000_000)
        XCTAssertEqual(ran.count, 4)
    }

    func testNextFileStepsThePlaylistAndDropsTheRestOfTheBatch() async throws {
        try await open("multi-audio-subs.mkv")
        try await switchOn()
        guard controls.canStep(forward: true) else { throw XCTSkip("no other media file next to the sample") }
        let before = controller.folderPosition()?.index
        _ = try await send(#"{"command":"next"}"#)
        try await until("the playlist moved on") { self.controller.folderPosition()?.index == (before ?? 0) + 1 }
    }

    func testTurningOffClosesThePortAndANewStartHasANewCode() async throws {
        try await switchOn()
        let remote = controls.phoneRemote
        let old = remote.session!
        var lines = try await stream()
        _ = try await state(&lines)
        remote.perform(.remoteStop)
        XCTAssertFalse(remote.isOn)
        XCTAssertFalse(controls.settingsPanel?.remoteOpen ?? true, "turning off closes the panel")
        let url = URL(string: old.address)!
        try await until("the port is closed") {
            var closed = false
            let socket = socket(AF_INET, SOCK_STREAM, 0)
            var address = sockaddr_in(
                sin_len: UInt8(MemoryLayout<sockaddr_in>.size), sin_family: sa_family_t(AF_INET), sin_port: UInt16(url.port!).bigEndian,
                sin_addr: in_addr(s_addr: inet_addr("127.0.0.1")), sin_zero: (0, 0, 0, 0, 0, 0, 0, 0))
            let result = withUnsafePointer(to: &address) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(socket, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
            }
            closed = result != 0
            Darwin.close(socket)
            return closed
        }
        try await switchOn()
        XCTAssertNotEqual(remote.session!.code, old.code)
    }

    func testQuittingClosesTheSessionBeforeTheAppGoes() async throws {
        try await switchOn()
        let url = URL(string: controls.phoneRemote.session!.address)!
        controls.phoneRemote.shutdown()
        XCTAssertFalse(controls.phoneRemote.isOn)
        do {
            _ = try await session.data(from: url)
            XCTFail("the old link still answers")
        } catch {}
        // Nothing starts again after the quit.
        controls.showPhoneRemote()
        try await Task.sleep(nanoseconds: 200_000_000)
        XCTAssertFalse(controls.phoneRemote.isOn)
    }

    func testClosingThePanelKeepsTheSessionAndNoTimerRunsWithoutAPhone() async throws {
        try await switchOn()
        controls.settingsPanel?.close()
        XCTAssertTrue(controls.phoneRemote.isOn)
        XCTAssertFalse(controls.phoneRemote.isPolling)
        let (_, status) = try await fetch("")
        XCTAssertEqual(status, 200)
    }

    func testAnswerCancelLeavesNothingListeningAndEachStartAsks() async throws {
        var asked = 0
        controls.phoneRemote.ask = { answer in asked += 1; answer(false) }
        controls.showPhoneRemote()
        XCTAssertEqual(asked, 1)
        XCTAssertNil(controls.phoneRemote.remote, "no bridge object, so no socket")
        XCTAssertFalse(controls.phoneRemote.isOn || controls.phoneRemote.isStarting)
        controls.phoneRemote.ask = { answer in asked += 1; answer(true) }
        try await switchOn()
        XCTAssertEqual(asked, 2)
        // The panel opened again on the running session does not ask.
        controls.settingsPanel?.close()
        controls.showPhoneRemote()
        XCTAssertEqual(asked, 2)
        XCTAssertTrue(controls.settingsPanel?.remoteOpen ?? false)
        // Turned off, the next start asks again.
        controls.phoneRemote.stop()
        controls.showPhoneRemote()
        XCTAssertEqual(asked, 3)
    }

    func testWhileASheetIsOpenOnlyPlayPauseSeekVolumeAndMuteAct() async throws {
        try await open("multi-audio-subs.mkv")
        try await switchOn()
        let tracks = controls.info?.tracks ?? []
        let audio = tracks.first { $0.kind == .audio }!.id
        let sheet = NSAlert()
        sheet.messageText = "question"
        sheet.beginSheetModal(for: window, completionHandler: { _ in })
        XCTAssertNotNil(window.attachedSheet)
        _ = try await send(#"{"command":"audio","value":\#(audio)}"#)
        _ = try await send(#"{"command":"subtitle","value":null}"#)
        _ = try await send(#"{"command":"speed","value":1.5}"#)
        _ = try await send(#"{"command":"fullscreen"}"#)
        _ = try await send(#"{"command":"skip"}"#)
        _ = try await send(#"{"command":"next"}"#)
        let before = controller.folderPosition()?.index
        _ = try await send(#"{"command":"volume","value":33.0}"#)
        try await until("volume still acts") { self.controls.localState.volume == 33 }
        _ = try await send(#"{"command":"play_pause"}"#)
        try await until("play still acts") { self.controls.localState.paused == false }
        try await Task.sleep(nanoseconds: 300_000_000)
        XCTAssertTrue(ran.isEmpty, "tracks and speed are dropped: \(ran)")
        XCTAssertEqual(controller.folderPosition()?.index, before, "next is dropped")
        XCTAssertFalse(window.styleMask.contains(.fullScreen))
        window.endSheet(sheet.window)
    }

    func testTheMenuEntryIsCheckedWhileOnAndOffInPictureInPicture() async throws {
        var state = MenuState()
        XCTAssertFalse(MenuModel.playback(state).contains { if case .item(.phoneRemote, _, _, _, _, true, _) = $0 { true } else { false } })
        state.remoteOn = true
        state.pip = true
        guard case .item(.phoneRemote, let title, _, nil, _, true, false)? = MenuModel.playback(state).last else {
            return XCTFail("the entry is the last of Playback, checked and disabled in Picture-in-Picture")
        }
        XCTAssertEqual(title, Strings.text(.remoteMenu))
        XCTAssertFalse(MenuRules.isEnabled(.phoneRemote, MenuFacts(pip: true)))
        XCTAssertTrue(MenuRules.isEnabled(.phoneRemote, MenuFacts()))
    }
}
