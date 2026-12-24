import AppKit
import ImageIO
import LanternaCore
import OpenGL.GL3
import XCTest

@testable import Lanterna

/// Screenshots the app draws itself, saved by the real player and renderer (libmpv, OpenGL) and compared with what the
/// video layer draws. No window: the layer draws into a framebuffer of the test.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
@MainActor
final class StillTests: XCTestCase {
    private final class Listener: PlayerListener, @unchecked Sendable {
        private let lock = NSLock()
        private var count = 0
        var loaded: Int { lock.withLock { count } }
        func onStateChanged(state: PlaybackState) {}
        func onFileLoaded(info: MediaInfo) { lock.withLock { count += 1 } }
        func onEndOfFile(reason: EndReason) {}
        func onError(message: String) {}
        func onAddressError(message: String) {}
        func onPlaybackRestarted() {}
        func onTracksChanged(tracks: [Track]) {}
        func onProjectionChanged(projection: Projection) {}
        func onFileSkipped(message: String) {}
        func onSlowPlayback() {}
        func onLogColorsUnavailable(file: String, reason: String) {}
        func onHdrPictureChanged(shown: Bool) {}
        func onPictureRotationSaved(written: Bool) {}
        func onEditReady(failure: EditFailure?) {}
        func onEditSaved(end: EditSaveEnd) {}
        func onEditEnded(reason: EditEnd) {}
        func onFilePreparing(preparing: Bool) {}
        func onModelRefused(feature: String?) {}
    }

    private static let size = (width: 640, height: 400)
    private var player: Player!
    private var renderer: GLRenderer!
    private var layer: GLVideoLayer!
    private var data: URL!
    private let listener = Listener()

    override func setUp() async throws {
        guard FileManager.default.fileExists(atPath: LibMpv.path) else { throw XCTSkip("libmpv is not installed") }
        data = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-still-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: data, withIntermediateDirectories: true)
        player = try Player(
            libmpvPath: LibMpv.path, dataDir: data.path, renderApi: true, mpvOptions: [MpvOption(key: "ao", value: "null")],
            settings: Settings.forTests(), listener: listener)
        renderer = GLRenderer()
        do { try renderer.attach(player: player) } catch { throw XCTSkip("no OpenGL here: \(error)") }
        makeLayer()
    }

    override func tearDown() async throws {
        renderer?.detach()
        player?.shutdown()
        if let data { try? FileManager.default.removeItem(at: data) }
    }

    private func makeLayer() {
        layer = (renderer.makeLayer() as! GLVideoLayer)
        layer.contentsScale = 1
        layer.bounds = CGRect(x: 0, y: 0, width: Self.size.width, height: Self.size.height)
    }

    /// Opens a file of the sample set (`LANTERNA_SAMPLES`, else `samples/`), paused a little after its start.
    private func open(_ name: String) throws {
        var samples = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { samples.deleteLastPathComponent() }
        samples.appendPathComponent("samples")
        if let other = ProcessInfo.processInfo.environment["LANTERNA_SAMPLES"] { samples = URL(fileURLWithPath: other) }
        let file = samples.appendingPathComponent(name)
        guard FileManager.default.fileExists(atPath: file.path) else { throw XCTSkip("samples/\(name) is missing") }
        let before = listener.loaded
        try player.open(path: file.path)
        XCTAssertTrue(AppFixture.wait(timeout: 20) { self.listener.loaded > before })
        try player.setPaused(paused: true)
        draw(for: 0.8)
    }

    /// Draws the layer's picture again and again for `time` seconds.
    private func draw(for time: TimeInterval) {
        let end = Date(timeIntervalSinceNow: time)
        AppFixture.wait(timeout: time + 1) {
            _ = self.shown()
            return Date() >= end
        }
    }

    /// What the layer shows, rows from the top.
    private func shown() -> StillPicture {
        let (width, height) = (Int32(Self.size.width), Int32(Self.size.height))
        let context = renderer.context!
        CGLSetCurrentContext(context)
        defer { CGLSetCurrentContext(nil) }
        var framebuffer: GLuint = 0, buffer: GLuint = 0
        glGenRenderbuffers(1, &buffer)
        glBindRenderbuffer(GLenum(GL_RENDERBUFFER), buffer)
        glRenderbufferStorage(GLenum(GL_RENDERBUFFER), GLenum(GL_RGBA8), width, height)
        glGenFramebuffers(1, &framebuffer)
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
        glFramebufferRenderbuffer(GLenum(GL_FRAMEBUFFER), GLenum(GL_COLOR_ATTACHMENT0), GLenum(GL_RENDERBUFFER), buffer)
        layer.draw(inCGLContext: context, pixelFormat: renderer.pixelFormat!, forLayerTime: 0, displayTime: nil)
        var picture = StillPicture(width: Int(width), height: Int(height), pixels: Data(count: Int(width * height) * 4))
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
        picture.pixels.withUnsafeMutableBytes {
            glReadPixels(0, 0, width, height, GLenum(GL_RGBA), GLenum(GL_UNSIGNED_BYTE), $0.baseAddress)
        }
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), 0)
        glDeleteFramebuffers(1, &framebuffer)
        glDeleteRenderbuffers(1, &buffer)
        picture.flip()
        return picture
    }

    /// Takes a screenshot as the app does, off the main thread, and reads the file back.
    private func screenshot(_ name: String = #function) throws -> StillPicture {
        let path = data.appendingPathComponent("shot-\(UUID().uuidString).png").path
        final class Result: @unchecked Sendable { var done = false; var error: Error? }
        let result = Result(), player = player!
        DispatchQueue.global().async {
            var failure: Error?
            do { try player.screenshot(path: path) } catch { failure = error }
            let caught = failure
            DispatchQueue.main.async { result.error = caught; result.done = true }
        }
        XCTAssertTrue(AppFixture.wait(timeout: 20) { result.done })
        if let error = result.error { throw error }
        if let folder = ProcessInfo.processInfo.environment["LANTERNA_STILLS_DIR"] {
            let copy = URL(fileURLWithPath: folder).appendingPathComponent("\(name.prefix { $0 != "(" }).png")
            try? FileManager.default.removeItem(at: copy)
            try FileManager.default.copyItem(atPath: path, toPath: copy.path)
        }
        return try XCTUnwrap(Self.read(path))
    }

    private static func read(_ path: String) -> StillPicture? {
        guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
            let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
        else { return nil }
        return pixels(of: image, width: image.width, height: image.height)
    }

    private static func pixels(of image: CGImage, width: Int, height: Int) -> StillPicture? {
        var picture = StillPicture(width: width, height: height, pixels: Data(count: width * height * 4))
        // The image's own colour space: the values as they are in the file.
        picture.pixels.withUnsafeMutableBytes {
            let context = CGContext(
                data: $0.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                space: image.colorSpace!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
            context?.interpolationQuality = .none
            context?.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        }
        return picture
    }

    /// Mean difference of the colour channels, in 8-bit steps.
    private func difference(_ a: StillPicture, _ b: StillPicture) -> Double {
        guard a.width == b.width, a.height == b.height else { return .infinity }
        var sum = 0
        for i in 0..<a.pixels.count where i % 4 != 3 { sum += abs(Int(a.pixels[i]) - Int(b.pixels[i])) }
        return Double(sum) / Double(a.pixels.count / 4 * 3)
    }

    private func check360(_ name: String, test: String) throws {
        try open(name)
        XCTAssertTrue(player.projection().isSphere)
        // Not straight ahead: a picture upside down or mirrored would differ.
        try player.setView(yaw: 40, pitch: 25, fov: 90)
        draw(for: 0.3)
        let before = shown()
        let still = try screenshot(test)
        XCTAssertLessThan(difference(still, before), 1, "not the view on screen")
        var turned = still
        turned.flip()
        XCTAssertGreaterThan(difference(turned, before), 5)
        draw(for: 0.3)
        XCTAssertLessThan(difference(shown(), before), 0.01, "the layer changed")
    }

    func testTheViewOfAnEquirectangularVideo() throws {
        try check360("360-equirect-mono-audio.mp4", test: #function)
    }

    func testTheViewOfAGoProMax() throws {
        try check360("gopro-max/GS010001.360", test: #function)
    }

    func testAPlayingSphereIsSavedAtTheLayersSize() throws {
        try open("360-equirect-mono-audio.mp4")
        try player.setPaused(paused: false)
        for _ in 0..<3 {
            draw(for: 0.2)
            let still = try screenshot()
            XCTAssertEqual(still.width, Self.size.width)
            XCTAssertEqual(still.height, Self.size.height)
        }
    }

    func testLogColoursAreInTheFileAtTheSourceSize() throws {
        try open("h264-1080p.mp4")
        let plain = try screenshot(#function + "-plain")
        XCTAssertEqual(plain.width, 1920)
        let table = data.appendingPathComponent("invert.cube")
        let corners = [1, 0].flatMap { b in [1, 0].flatMap { g in [1, 0].map { r in "\(r) \(g) \(b)" } } }
        try ("LUT_3D_SIZE 2\n" + corners.joined(separator: "\n") + "\n").write(to: table, atomically: true, encoding: .utf8)
        XCTAssertNil(player.setLogColors(generation: player.fileGeneration(), id: "lut:\(table.path)"))
        draw(for: 0.4)
        let before = shown()
        let converted = try screenshot(#function)
        XCTAssertEqual(converted.width, 1920)
        XCTAssertEqual(converted.height, 1080)
        var opposite = plain
        for i in 0..<opposite.pixels.count where i % 4 != 3 { opposite.pixels[i] = 255 - opposite.pixels[i] }
        XCTAssertLessThan(difference(converted, opposite), 3)
        draw(for: 0.3)
        XCTAssertLessThan(difference(shown(), before), 0.01, "the layer changed")
    }

    func testTheLogProfileOfAFileTaggedHLGStaysSDROnAnHDRScreen() throws {
        try open("slog3_like_10s.mp4")
        XCTAssertNil(player.setLogColors(generation: player.fileGeneration(), id: "slog3"))
        draw(for: 0.4)
        let ordinary = try screenshot(#function)
        // As on an HDR screen, before the renderer has seen that the picture is SDR now.
        for option in HDRPolicy.mpvOptions(.edr(peakNits: 1600)) { try player.setMpvProperty(name: option.key, value: option.value) }
        draw(for: 0.3)
        XCTAssertLessThan(difference(try screenshot(#function), ordinary), 0.5)
        for option in HDRPolicy.mpvOptions(.edr(peakNits: 1600)) {
            XCTAssertEqual(try player.mpvProperty(name: option.key), option.value)
        }
    }

    /// Off, then a conversion, on the last frame of an HDR file: no other frame follows that could put a wrong
    /// output right.
    func testLogColoursChangedAtTheEndOfAnHDRFileSwitchTheOutput() throws {
        renderer.onLayerChange = { [unowned self] in makeLayer() }
        renderer.fileLoaded(hasVideo: true, headroom: 16)
        try open("hevc10-hdr10-2160p.mp4")
        try player.setMpvProperty(name: "time-pos", value: "14.7")
        try player.setPaused(paused: false)
        let end = Date(timeIntervalSinceNow: 20)
        while try player.mpvProperty(name: "eof-reached") != "yes" {
            guard Date() < end else { return XCTFail("the end did not come") }
            draw(for: 0.1)
        }
        for _ in 0..<2 {
            try changeLogColors("off")
            XCTAssertTrue(renderer.currentOutput.isEDR)
            try changeLogColors("slog3")
            XCTAssertEqual(renderer.currentOutput, .sdr)
            XCTAssertEqual(try player.mpvProperty(name: "target-trc"), "auto")
        }
    }

    /// The steps of the app after a choice in the menu (`PlayerController.setLogColors`).
    private func changeLogColors(_ id: String) throws {
        final class Result: @unchecked Sendable { var done = false; var reason: String? }
        let result = Result(), player = player!
        DispatchQueue.global().async {
            let reason = player.setLogColors(generation: player.fileGeneration(), id: id)
            player.waitForLogColors()
            DispatchQueue.main.async { result.reason = reason; result.done = true }
        }
        while !result.done { draw(for: 0.02) }
        XCTAssertNil(result.reason)
        renderer.logColorsChanged()
        draw(for: 1)
    }

    func testNobodyWaitsForADetachedRenderer() throws {
        try open("360-equirect-mono-audio.mp4")
        let path = data.appendingPathComponent("late.png").path
        final class Result: @unchecked Sendable { let done = DispatchSemaphore(value: 0); var failed = false }
        let result = Result(), player = player!
        DispatchQueue.global().async {
            do { try player.screenshot(path: path) } catch { result.failed = true }
            result.done.signal()
        }
        // The main thread is busy quitting: it never comes to draw.
        Thread.sleep(forTimeInterval: 0.2)
        renderer.detach()
        XCTAssertEqual(result.done.wait(timeout: .now() + 2), .success)
        XCTAssertTrue(result.failed)
        XCTAssertFalse(FileManager.default.fileExists(atPath: path))
    }
}
