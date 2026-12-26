import CoreGraphics
import Foundation
import ImageIO
import LanternaCore
import OpenGL.GL3
import UniformTypeIdentifiers
import XCTest

@testable import Lanterna

/// The passes of the app (`SpherePass`, `EditPassDrawer`, over the passes of core `SphereGlPass` and `EditGlPass`)
/// on a real OpenGL context: one synthetic picture goes through each, the result is compared with a reference picture
/// kept in `core/tests/fixtures/gl_pass/macos` (`LANTERNA_UPDATE_GOLDEN=1` rewrites them), and the GL state each pass
/// must give back is checked. No video, no sample, no libmpv.
///
/// The first test only reports which pixel formats CGL
/// gives on the machine (the app asks for an accelerated one, which a virtual runner may not have). When no OpenGL
/// context can be made at all, every test here says so in the log and is reported as skipped, not passed.
///
/// The new, the reference and the difference pictures of every comparison are written under `LANTERNA_GL_PARITY_OUT`
/// (else the temporary folder), whether the comparison holds or not.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
final class GLPassTests: XCTestCase {
    private static let targetSize: (width: Int32, height: Int32) = (320, 160)
    private static let surfaceSize: (width: Int32, height: Int32) = (128, 128)
    private static let pictureSize = CGSize(width: 1920, height: 960)
    private static let editPictureSize: (width: UInt32, height: UInt32) = (64, 64)

    /// What a picture may differ from its reference by (as on Linux): no channel by more than 3, and no more than
    /// 0.2 percent of the pixels by more than one step.
    private static let mostDifference = 3
    private static let shareDifferent = 0.002

    private var context: CGLContextObj?
    private var host = ParityHost()

    // MARK: Pixel formats and the context

    /// The ways to ask CGL for a context, the first being what the app asks for.
    private static var attempts: [(name: String, attributes: [CGLPixelFormatAttribute])] {
        let profile: [CGLPixelFormatAttribute] = [
            kCGLPFAOpenGLProfile, CGLPixelFormatAttribute(UInt32(kCGLOGLPVersion_3_2_Core.rawValue)),
        ]
        let colour24: [CGLPixelFormatAttribute] = [kCGLPFADoubleBuffer, kCGLPFAColorSize, CGLPixelFormatAttribute(24)]
        let colour64: [CGLPixelFormatAttribute] = [kCGLPFADoubleBuffer, kCGLPFAColorFloat, kCGLPFAColorSize, CGLPixelFormatAttribute(64)]
        let accelerated: [CGLPixelFormatAttribute] = [kCGLPFAAccelerated]
        // kCGLRendererGenericFloatID: Apple's software renderer.
        let software: [CGLPixelFormatAttribute] = [kCGLPFARendererID, CGLPixelFormatAttribute(0x0002_0400)]
        let end: [CGLPixelFormatAttribute] = [CGLPixelFormatAttribute(0)]
        var list: [(name: String, attributes: [CGLPixelFormatAttribute])] = []
        list.append(("accelerated, 3.2 core, 24-bit colour (as the app asks)", profile + accelerated + colour24 + end))
        list.append(("any renderer, 3.2 core, 24-bit colour", profile + colour24 + end))
        list.append(("Apple software renderer, 3.2 core, 24-bit colour", profile + software + colour24 + end))
        list.append(("accelerated, 3.2 core, 64-bit float colour (the EDR layer)", profile + accelerated + colour64 + end))
        return list
    }

    /// What `CGLChoosePixelFormat` gives for `attributes`: the format, or the reason it gives none.
    private static func choose(_ attributes: [CGLPixelFormatAttribute]) -> (format: CGLPixelFormatObj?, note: String) {
        var format: CGLPixelFormatObj?
        var count: GLint = 0
        let error = CGLChoosePixelFormat(attributes, &format, &count)
        guard error == kCGLNoError, let format else {
            return (nil, "no pixel format (\(String(cString: CGLErrorString(error)))), \(count) virtual screens")
        }
        var renderer: GLint = 0
        CGLDescribePixelFormat(format, 0, kCGLPFARendererID, &renderer)
        return (format, "pixel format, \(count) virtual screens, renderer id 0x\(String(renderer, radix: 16))")
    }

    /// Makes a context current on this thread: the first of `attempts` that gives one. Skips the test when none does.
    private func makeContext() throws {
        for attempt in Self.attempts.prefix(3) {
            let (format, _) = Self.choose(attempt.attributes)
            guard let format else { continue }
            var created: CGLContextObj?
            CGLCreateContext(format, nil, &created)
            guard let created else { continue }
            CGLSetCurrentContext(created)
            context = created
            let renderer = Self.string(GLenum(GL_RENDERER)), version = Self.string(GLenum(GL_VERSION))
            print("GL PASS: context from \"\(attempt.name)\": \(renderer), \(version)")
            return
        }
        print("GL PASS: NO OPENGL CONTEXT CAN BE MADE ON THIS MACHINE: no pass was drawn")
        throw XCTSkip("no OpenGL context can be made here: nothing was compared")
    }

    private static func string(_ name: GLenum) -> String {
        glGetString(name).map { String(cString: $0) } ?? "?"
    }

    override func tearDown() {
        if context != nil { CGLSetCurrentContext(nil) }
        if let context { CGLDestroyContext(context) }
        context = nil
    }

    /// Prints what CGL gives with and without the accelerated flag and with Apple's software renderer.
    func testProbePixelFormats() throws {
        var madeOne = false
        for attempt in Self.attempts {
            let (format, note) = Self.choose(attempt.attributes)
            var line = "GL PASS PROBE: \(attempt.name): \(note)"
            if let format {
                var created: CGLContextObj?
                let error = CGLCreateContext(format, nil, &created)
                if let created {
                    CGLSetCurrentContext(created)
                    line += "; context made: \(Self.string(GLenum(GL_RENDERER))), \(Self.string(GLenum(GL_VERSION)))"
                    CGLSetCurrentContext(nil)
                    CGLDestroyContext(created)
                    madeOne = true
                } else {
                    line += "; no context (\(String(cString: CGLErrorString(error))))"
                }
            }
            print(line)
        }
        if !madeOne {
            print("GL PASS PROBE: NO OPENGL CONTEXT CAN BE MADE ON THIS MACHINE")
            throw XCTSkip("no OpenGL context can be made here")
        }
    }

    // MARK: Pictures

    private struct Canvas {
        var framebuffer: GLuint = 0
        var texture: GLuint = 0
        let width: Int32
        let height: Int32

        init(width: Int32, height: Int32) {
            self.width = width
            self.height = height
            glGenTextures(1, &texture)
            glBindTexture(GLenum(GL_TEXTURE_2D), texture)
            glTexImage2D(GLenum(GL_TEXTURE_2D), 0, GL_RGBA8, width, height, 0, GLenum(GL_RGBA), GLenum(GL_UNSIGNED_BYTE), nil)
            glGenFramebuffers(1, &framebuffer)
            glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
            glFramebufferTexture2D(GLenum(GL_FRAMEBUFFER), GLenum(GL_COLOR_ATTACHMENT0), GLenum(GL_TEXTURE_2D), texture, 0)
            glBindTexture(GLenum(GL_TEXTURE_2D), 0)
        }

        /// The pixels, rows from the bottom as OpenGL has them.
        func read() -> [UInt8] {
            var pixels = [UInt8](repeating: 0, count: Int(width * height) * 4)
            glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
            glPixelStorei(GLenum(GL_PACK_ALIGNMENT), 1)
            glReadPixels(0, 0, width, height, GLenum(GL_RGBA), GLenum(GL_UNSIGNED_BYTE), &pixels)
            return pixels
        }

        mutating func free() {
            glDeleteFramebuffers(1, &framebuffer)
            glDeleteTextures(1, &texture)
        }
    }

    /// Paints the synthetic picture into `framebuffer` as mpv draws it: four columns and two rows of the colours of the
    /// core (`glCheckCells`), the first row of the framebuffer being the top of the picture.
    private func paintCells(into framebuffer: GLuint, width: Int32, height: Int32) {
        let cells = glCheckCells()
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
        glEnable(GLenum(GL_SCISSOR_TEST))
        for (index, rgb) in cells.enumerated() {
            let (column, row) = (Int32(index % 4), Int32(index / 4))
            let (x0, x1) = (column * width / 4, (column + 1) * width / 4)
            let (y0, y1) = (row * height / 2, (row + 1) * height / 2)
            glScissor(x0, y0, x1 - x0, y1 - y0)
            glClearColor(
                GLfloat((rgb >> 16) & 255) / 255, GLfloat((rgb >> 8) & 255) / 255, GLfloat(rgb & 255) / 255, 1)
            glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
        }
        glDisable(GLenum(GL_SCISSOR_TEST))
    }

    // MARK: Comparing

    private func outputFolder() -> URL {
        let folder = ProcessInfo.processInfo.environment["LANTERNA_GL_PARITY_OUT"].map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-gl-parity")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }

    /// The references, found from this file as other tests find the repository's files.
    private func referenceFolder() -> URL {
        URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("core/tests/fixtures/gl_pass/macos")
    }

    /// Writes RGBA pixels (rows from the bottom) as a PNG, top row first. The samples are written as they are, in the
    /// device colour space, and `readPNG` takes them back as they are: no colour management is in between.
    private func writePNG(_ pixels: [UInt8], width: Int, height: Int, to url: URL) {
        var topFirst = [UInt8]()
        topFirst.reserveCapacity(pixels.count)
        for row in stride(from: height - 1, through: 0, by: -1) {
            topFirst += pixels[(row * width * 4)..<((row + 1) * width * 4)]
        }
        let space = CGColorSpaceCreateDeviceRGB()
        guard let provider = CGDataProvider(data: Data(topFirst) as CFData),
            let image = CGImage(
                width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4, space: space,
                bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue), provider: provider, decode: nil,
                shouldInterpolate: false, intent: .defaultIntent),
            let destination = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)
        else { return }
        CGImageDestinationAddImage(destination, image, nil)
        CGImageDestinationFinalize(destination)
    }

    /// The samples of a PNG as RGBA with the rows from the bottom, as `Canvas.read` gives them (alpha 255). They are
    /// the decoded samples of the file, taken from the image's own data without drawing it anywhere, so no colour
    /// conversion can touch them. Nil when the file is missing or not 8 bits a channel.
    private func readPNG(_ url: URL) -> (width: Int, height: Int, pixels: [UInt8])? {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
            let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
            image.bitsPerComponent == 8, image.bitsPerPixel == 24 || image.bitsPerPixel == 32,
            let data = image.dataProvider?.data as Data?
        else { return nil }
        let step = image.bitsPerPixel / 8
        let (width, height) = (image.width, image.height)
        guard data.count >= image.bytesPerRow * (height - 1) + width * step else { return nil }
        var pixels = [UInt8](repeating: 255, count: width * height * 4)
        for row in 0..<height {
            let target = height - 1 - row
            for x in 0..<width {
                let from = row * image.bytesPerRow + x * step + data.startIndex
                let to = (target * width + x) * 4
                pixels[to] = data[from]
                pixels[to + 1] = data[from + 1]
                pixels[to + 2] = data[from + 2]
            }
        }
        return (width, height, pixels)
    }

    /// Saves the new, the reference and the difference picture (times 32), then fails the test unless the new one agrees
    /// with the reference `name`. `LANTERNA_UPDATE_GOLDEN` set rewrites the reference first.
    private func assertMatchesReference(_ name: String, width: Int32, height: Int32, new: [UInt8]) {
        let (w, h) = (Int(width), Int(height))
        let folder = outputFolder()
        let path = referenceFolder().appendingPathComponent("\(name).png")
        writePNG(new, width: w, height: h, to: folder.appendingPathComponent("\(name)-new.png"))
        if ProcessInfo.processInfo.environment["LANTERNA_UPDATE_GOLDEN"] != nil {
            try? FileManager.default.createDirectory(at: referenceFolder(), withIntermediateDirectories: true)
            writePNG(new, width: w, height: h, to: path)
        }
        guard let reference = readPNG(path) else {
            XCTFail("\(name): no reference picture at \(path.path); LANTERNA_UPDATE_GOLDEN=1 writes it")
            return
        }
        XCTAssertTrue(reference.width == w && reference.height == h, "\(name): the reference has another size")
        guard reference.pixels.count == new.count else { return }
        writePNG(reference.pixels, width: w, height: h, to: folder.appendingPathComponent("\(name)-reference.png"))
        var difference = [UInt8](repeating: 255, count: new.count)
        var most = 0, over = 0
        for pixel in stride(from: 0, to: new.count, by: 4) {
            var worst = 0
            for channel in 0..<3 {
                let d = abs(Int(reference.pixels[pixel + channel]) - Int(new[pixel + channel]))
                worst = max(worst, d)
                difference[pixel + channel] = UInt8(min(d * 32, 255))
            }
            most = max(most, worst)
            if worst > 1 { over += 1 }
        }
        writePNG(difference, width: w, height: h, to: folder.appendingPathComponent("\(name)-diff.png"))
        let share = Double(over) / Double(max(new.count / 4, 1))
        print("GL PASS: \(name): most \(most), share \(share)")
        XCTAssertLessThanOrEqual(most, Self.mostDifference, "\(name): the picture differs from its reference")
        XCTAssertLessThanOrEqual(share, Self.shareDifferent, "\(name): the picture differs from its reference")
        // Two blank pictures are equal too: the picture must show something.
        let colours = Set(stride(from: 0, to: new.count, by: 4).map { [new[$0] >> 4, new[$0 + 1] >> 4, new[$0 + 2] >> 4] })
        XCTAssertGreaterThanOrEqual(colours.count, 2, "\(name): the picture shows nothing")
    }

    // MARK: GL state

    /// What a pass must give back: the bindings and switches it touches.
    private struct State: Equatable {
        var framebuffer: [GLint]
        var viewport: [GLint]
        var program: [GLint]
        var vertexArray: [GLint]
        var activeTexture: [GLint]
        var textures: [[GLint]]
        var switches: [Bool]
    }

    private static func integers(_ name: Int32, count: Int = 1) -> [GLint] {
        var values = [GLint](repeating: 0, count: max(count, 4))
        glGetIntegerv(GLenum(name), &values)
        return Array(values.prefix(count))
    }

    private static func state() -> State {
        let active = integers(GL_ACTIVE_TEXTURE)
        var textures: [[GLint]] = []
        for unit in 0..<3 {
            glActiveTexture(GLenum(GL_TEXTURE0 + Int32(unit)))
            textures.append(integers(GL_TEXTURE_BINDING_2D))
        }
        glActiveTexture(GLenum(active[0]))
        return State(
            framebuffer: integers(GL_FRAMEBUFFER_BINDING), viewport: integers(GL_VIEWPORT, count: 4),
            program: integers(GL_CURRENT_PROGRAM), vertexArray: integers(GL_VERTEX_ARRAY_BINDING), activeTexture: active,
            textures: textures,
            switches: [GL_BLEND, GL_DEPTH_TEST, GL_SCISSOR_TEST, GL_CULL_FACE].map { glIsEnabled(GLenum($0)) != 0 })
    }

    /// Puts the context in a state unlike the passes' own; the objects live as long as the context.
    private static func disturb(_ canvas: Canvas) {
        var texture: GLuint = 0, vertexArray: GLuint = 0
        glGenTextures(1, &texture)
        glActiveTexture(GLenum(GL_TEXTURE1))
        glBindTexture(GLenum(GL_TEXTURE_2D), texture)
        glActiveTexture(GLenum(GL_TEXTURE2))
        glGenVertexArrays(1, &vertexArray)
        glBindVertexArray(vertexArray)
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), canvas.framebuffer)
        glViewport(3, 5, 7, 9)
        glEnable(GLenum(GL_BLEND))
        glEnable(GLenum(GL_SCISSOR_TEST))
        glEnable(GLenum(GL_CULL_FACE))
        glScissor(0, 0, 4, 4)
    }

    // MARK: The sphere pass

    private func sphere(_ check: GlSphereCheck, float: Bool) -> [UInt8]? {
        let (width, height) = Self.targetSize
        var canvas = Canvas(width: width, height: height)
        defer { canvas.free() }
        let pass = SpherePass(host: host)
        defer { pass.free() }
        guard pass.prepare(projection: check.projection, video: Self.pictureSize, target: (width, height), float: float) else {
            return nil
        }
        paintCells(into: pass.framebuffer, width: pass.size.width, height: pass.size.height)
        pass.draw(
            view: check.view, projection: check.projection, level: true, target: canvas.framebuffer, width: width,
            height: height)
        return canvas.read()
    }

    func testEveryViewOfTheSpherePassMatchesItsReference() throws {
        try makeContext()
        for check in glCheckSpheres() {
            // The picture of the EDR layer is half float: one view of each kind of picture is also drawn that way.
            for float in [false, true] where !float || check.name == "equirect" || check.name == "dual-fisheye" {
                let name = "sphere-\(check.name)\(float ? "-float" : "")"
                guard let new = sphere(check, float: float) else {
                    print("GL PASS: \(name): this context has no \(float ? "half-float" : "8-bit") offscreen picture, not compared")
                    XCTAssertTrue(float, "\(name): the pass could not be made")
                    continue
                }
                assertMatchesReference(name, width: Self.targetSize.width, height: Self.targetSize.height, new: new)
            }
        }
    }

    func testTheSpherePassOfTheAppKnowsWhenItsPictureIsEmpty() throws {
        try makeContext()
        let (width, height) = Self.targetSize
        let check = glCheckSpheres()[0]
        let pass = SpherePass(host: host)
        defer { pass.free() }
        XCTAssertTrue(pass.prepare(projection: check.projection, video: Self.pictureSize, target: (width, height)))
        XCTAssertTrue(pass.isEmpty, "a new picture holds nothing")
        pass.filled()
        XCTAssertTrue(pass.prepare(projection: check.projection, video: Self.pictureSize, target: (width, height)))
        XCTAssertFalse(pass.isEmpty, "the same size and format keep the picture")
        XCTAssertTrue(pass.prepare(projection: check.projection, video: CGSize(width: 960, height: 480), target: (width, height)))
        XCTAssertTrue(pass.isEmpty, "another size makes a new picture")
        pass.filled()
        pass.free()
        XCTAssertEqual(pass.framebuffer, 0)
        XCTAssertTrue(pass.prepare(projection: check.projection, video: CGSize(width: 960, height: 480), target: (width, height)))
        XCTAssertTrue(pass.isEmpty, "a picture made after a free holds nothing")
    }

    func testTheSpherePassGivesTheGlStateBack() throws {
        try makeContext()
        let (width, height) = Self.targetSize
        let check = glCheckSpheres()[0]
        var canvas = Canvas(width: width, height: height)
        defer { canvas.free() }
        Self.disturb(canvas)
        let before = Self.state()
        let pass = SpherePass(host: host)
        XCTAssertTrue(pass.prepare(projection: check.projection, video: Self.pictureSize, target: (width, height)))
        XCTAssertEqual(Self.state(), before, "after prepare")
        paintCells(into: pass.framebuffer, width: pass.size.width, height: pass.size.height)
        let middle = Self.state()
        pass.draw(
            view: check.view, projection: check.projection, level: true, target: canvas.framebuffer, width: width,
            height: height)
        XCTAssertEqual(Self.state(), middle, "after draw")
        // The offscreen framebuffer paintCells left bound is deleted by the free: bind another one first.
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), canvas.framebuffer)
        let beforeFree = Self.state()
        pass.free()
        XCTAssertEqual(Self.state(), beforeFree, "after free")
    }

    // MARK: The edit pass

    private func edit(_ name: String, float: Bool) -> [UInt8]? {
        let (width, height) = Self.surfaceSize
        var canvas = Canvas(width: width, height: height)
        defer { canvas.free() }
        let drawer = EditPassDrawer(host: host)
        defer { drawer.free() }
        let made: GlOffscreen
        do {
            made = try drawer.pass.prepareCheck(
                host: host, name: name, pictureWidth: Self.editPictureSize.width, pictureHeight: Self.editPictureSize.height,
                surfaceWidth: UInt32(width), surfaceHeight: UInt32(height), halfFloat: float)
        } catch { return nil }
        drawer.accept(made)
        paintCells(into: drawer.framebuffer, width: drawer.size.width, height: drawer.size.height)
        drawer.draw(target: canvas.framebuffer, width: width, height: height)
        return canvas.read()
    }

    func testEveryEditOfTheEditPassMatchesItsReference() throws {
        try makeContext()
        for name in glCheckEdits() {
            for float in [false, true] where !float || name == "colours" {
                let label = "edit-\(name)\(float ? "-float" : "")"
                guard let new = edit(name, float: float) else {
                    print("GL PASS: \(label): this context has no \(float ? "half-float" : "8-bit") offscreen picture, not compared")
                    XCTAssertTrue(float, "\(label): the pass could not be made")
                    continue
                }
                assertMatchesReference(label, width: Self.surfaceSize.width, height: Self.surfaceSize.height, new: new)
            }
        }
    }

    func testTheEditPassGivesTheGlStateBack() throws {
        try makeContext()
        let (width, height) = Self.surfaceSize
        var canvas = Canvas(width: width, height: height)
        defer { canvas.free() }
        Self.disturb(canvas)
        let before = Self.state()
        let drawer = EditPassDrawer(host: host)
        let made = try drawer.pass.prepareCheck(
            host: host, name: try XCTUnwrap(glCheckEdits().first), pictureWidth: Self.editPictureSize.width,
            pictureHeight: Self.editPictureSize.height, surfaceWidth: UInt32(width), surfaceHeight: UInt32(height),
            halfFloat: false)
        drawer.accept(made)
        XCTAssertEqual(Self.state(), before, "after prepare")
        paintCells(into: drawer.framebuffer, width: drawer.size.width, height: drawer.size.height)
        let middle = Self.state()
        drawer.draw(target: canvas.framebuffer, width: width, height: height)
        XCTAssertEqual(Self.state(), middle, "after draw")
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), canvas.framebuffer)
        let beforeFree = Self.state()
        drawer.free()
        XCTAssertEqual(Self.state(), beforeFree, "after free")
    }
}

/// Resolves OpenGL functions for the passes of the core, as the renderer does.
private final class ParityHost: RenderHost, @unchecked Sendable {
    private let library = dlopen("/System/Library/Frameworks/OpenGL.framework/OpenGL", RTLD_LAZY)

    func getProcAddress(name: String) -> UInt64 {
        guard let symbol = dlsym(library, name) else { return 0 }
        return UInt64(UInt(bitPattern: symbol))
    }

    func onFrameReady() {}

    func saveStill(still: Still, path: String) -> Bool { false }
}
