import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// The real window, input and player with a big cloud of points, which the core draws in part while the camera is held.
@MainActor
final class ModelDragIntegrationTests: XCTestCase {
    private var window: PlayerWindow!
    private var controls: ControlsController!
    private var controller: PlayerController!
    private var input: InputController!
    private var data: URL!

    override func setUp() async throws {
        _ = NSApplication.shared
        guard FileManager.default.fileExists(atPath: LibMpv.path) else { throw XCTSkip("libmpv is not installed") }
        data = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-model-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: data, withIntermediateDirectories: true)
        let settings = Settings.forTests()
        let options = [("vo", "null"), ("ao", "null")].map { MpvOption(key: $0.0, value: $0.1) }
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
        controls.connect(player: controller)
        controller.onFileLoaded = { [unowned self] info in controls.fileLoaded(info) }
    }

    override func tearDown() async throws {
        controls?.cast.shutdown()
        controls?.speech.shutdown()
        controller?.shutdown()
        if let controls { NotificationCenter.default.removeObserver(controls) }
        window?.close()
        controller = nil
        if let data { try? FileManager.default.removeItem(at: data) }
        input = nil
        controls = nil
        window = nil
        try await Task.sleep(nanoseconds: 150_000_000)
    }

    /// A flat grid of points, more than a moving picture may draw at the least.
    private func cloud() throws -> String {
        let side = 520
        var body = Data(
            """
            ply
            format binary_little_endian 1.0
            element vertex \(side * side)
            property float x
            property float y
            property float z
            end_header

            """.utf8)
        for i in 0..<side * side {
            for value in [Float(i % side), Float(i / side), 0] {
                withUnsafeBytes(of: value.bitPattern.littleEndian) { body.append(contentsOf: $0) }
            }
        }
        let file = data.appendingPathComponent("cloud.ply")
        try body.write(to: file)
        return file.path
    }

    private func mouse(_ type: NSEvent.EventType, x: CGFloat) -> NSEvent {
        NSEvent.mouseEvent(
            with: type, location: NSPoint(x: x, y: 350), modifierFlags: .shift, timestamp: 0, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
    }

    func testTheEndOfAMoveLetsTheWholeCloudComeBack() async throws {
        let path = try cloud()
        controller.open(.single(path), refused: { XCTFail("refused: \($0)") }, failed: { XCTFail("failed: \($0)") })
        let end = Date().addingTimeInterval(10)
        while !(controls.isModelScope && controls.info?.path == path) {
            guard Date() < end else { return XCTFail("the cloud did not load") }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        let player = try XCTUnwrap(controller.player)
        input.mouseDown(mouse(.leftMouseDown, x: 500))
        input.mouseDragged(mouse(.leftMouseDragged, x: 560))
        XCTAssertTrue(player.modelTick(now: ModelRules.now()), "the move is drawn")
        try await Task.sleep(nanoseconds: 250_000_000)
        XCTAssertFalse(player.modelIsAnimating(), "held still: nothing to draw")
        input.mouseUp(mouse(.leftMouseUp, x: 560))
        XCTAssertTrue(player.modelIsAnimating(), "the partial picture is followed by the whole one")
        XCTAssertTrue(player.modelTick(now: ModelRules.now()))
        XCTAssertFalse(player.modelIsAnimating())
    }
}
