import CoreGraphics
import Foundation
import ImageIO
import LanternaCore
import OpenGL.GL3
import UniformTypeIdentifiers
import XCTest

@testable import Lanterna

/// The Swift passes of the app (`SpherePass`, `EditPassDrawer`) against the passes of the core (`SphereGlPass`,
/// `EditGlPass`, the same ones Linux will run): one synthetic picture goes through the old pass and the new one into
/// framebuffers of the same size, and the pixels are compared. No video, no sample, no libmpv.
///
/// Nobody has a Mac at the desk, so this is what CI says. The first test only reports which pixel formats CGL
/// gives on the machine (the app asks for an accelerated one, which a virtual runner may not have). When no OpenGL
/// context can be made at all, every test here says so in the log and is reported as skipped, not passed.
///
/// The old, the new and the difference pictures of every comparison are written under `LANTERNA_GL_PARITY_OUT`
/// (else the temporary folder), whether the comparison holds or not.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
final class GLPassParityTests: XCTestCase {
    private static let targetSize: (width: Int32, height: Int32) = (320, 160)
    private static let surfaceSize: (width: Int32, height: Int32) = (128, 128)
    private static let pictureSize: (width: UInt32, height: UInt32) = (1920, 960)
    private static let editPictureSize: (width: UInt32, height: UInt32) = (64, 64)

    /// What two passes may differ by: the same driver compiles the same text and gets the same values, so the pictures
    /// are expected to be identical. One step of a channel is allowed, and no more than 0.1 percent of the values.
    private static let mostDifference = 1
    private static let shareDifferent = 0.001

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
            print("GL PARITY: context from \"\(attempt.name)\": \(renderer), \(version)")
            return
        }
        print("GL PARITY: NO OPENGL CONTEXT CAN BE MADE ON THIS MACHINE: the old and the new passes were not compared")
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
            var line = "GL PARITY PROBE: \(attempt.name): \(note)"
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
            print("GL PARITY PROBE: NO OPENGL CONTEXT CAN BE MADE ON THIS MACHINE")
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

    /// Writes RGBA pixels (rows from the bottom) as a PNG, top row first.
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

    /// Saves the old, the new and the difference picture (times 32), then fails the test unless they agree.
    private func assertSame(_ name: String, width: Int32, height: Int32, old: [UInt8], new: [UInt8]) {
        let (w, h) = (Int(width), Int(height))
        let folder = outputFolder()
        writePNG(old, width: w, height: h, to: folder.appendingPathComponent("\(name)-old.png"))
        writePNG(new, width: w, height: h, to: folder.appendingPathComponent("\(name)-new.png"))
        var difference = [UInt8](repeating: 255, count: old.count)
        var most = 0, unequal = 0
        for i in 0..<old.count {
            let d = abs(Int(old[i]) - Int(new[i]))
            most = max(most, d)
            if d != 0 { unequal += 1 }
            if i % 4 != 3 { difference[i] = UInt8(min(d * 32, 255)) }
        }
        writePNG(difference, width: w, height: h, to: folder.appendingPathComponent("\(name)-diff.png"))
        let share = Double(unequal) / Double(max(old.count, 1))
        print("GL PARITY: \(name): most \(most), share \(share)")
        XCTAssertLessThanOrEqual(most, Self.mostDifference, "\(name): the new pass differs from the old one")
        XCTAssertLessThanOrEqual(share, Self.shareDifferent, "\(name): the new pass differs from the old one")
        // Two blank pictures are equal too: the picture must show something.
        let colours = Set(stride(from: 0, to: new.count, by: 4).map { [new[$0] >> 4, new[$0 + 1] >> 4, new[$0 + 2] >> 4] })
        XCTAssertGreaterThanOrEqual(colours.count, 2, "\(name): the picture shows nothing")
    }

    // MARK: The sphere pass

    private func oldSphere(_ check: GlSphereCheck, float: Bool) -> [UInt8]? {
        let (width, height) = Self.targetSize
        var canvas = Canvas(width: width, height: height)
        defer { canvas.free() }
        let pass = SpherePass()
        defer { pass.free() }
        let fallback = CGSize(width: Int(Self.pictureSize.width), height: Int(Self.pictureSize.height))
        guard pass.prepare(video: SpherePass.sourceSize(projection: check.projection, fallback: fallback), float: float) else {
            return nil
        }
        paintCells(into: pass.framebuffer, width: pass.size.width, height: pass.size.height)
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), canvas.framebuffer)
        pass.draw(SpherePass.Parameters(view: check.view, projection: check.projection, level: true), width: width, height: height)
        return canvas.read()
    }

    private func newSphere(_ check: GlSphereCheck, float: Bool) throws -> [UInt8] {
        let (width, height) = Self.targetSize
        var canvas = Canvas(width: width, height: height)
        defer { canvas.free() }
        let pass = try SphereGlPass(host: host)
        defer { pass.release() }
        let offscreen = try pass.prepare(
            projection: check.projection, videoWidth: Self.pictureSize.width, videoHeight: Self.pictureSize.height,
            targetWidth: width, targetHeight: height, halfFloat: float)
        paintCells(into: offscreen.fbo, width: offscreen.width, height: offscreen.height)
        try pass.draw(
            view: check.view, projection: check.projection, level: true, target: canvas.framebuffer, width: width,
            height: height)
        return canvas.read()
    }

    func testTheNewSpherePassDrawsWhatTheOldOneDoes() throws {
        try makeContext()
        for check in glCheckSpheres() {
            // The picture of the EDR layer is half float: one view of each kind of picture is also drawn that way.
            for float in [false, true] where !float || check.name == "equirect" || check.name == "dual-fisheye" {
                let name = "sphere-\(check.name)\(float ? "-float" : "")-macos"
                guard let old = oldSphere(check, float: float) else {
                    print("GL PARITY: \(name): this context has no \(float ? "half-float" : "8-bit") offscreen picture, not compared")
                    continue
                }
                do {
                    let new = try newSphere(check, float: float)
                    assertSame(name, width: Self.targetSize.width, height: Self.targetSize.height, old: old, new: new)
                } catch {
                    XCTFail("\(name): the new pass failed where the old one worked: \(error)")
                }
            }
        }
    }

    // MARK: The edit pass

    private func oldEdit(_ name: String, float: Bool) throws -> [UInt8]? {
        let (width, height) = Self.surfaceSize
        var canvas = Canvas(width: width, height: height)
        defer { canvas.free() }
        let data = try glCheckEditData(
            name: name, pictureWidth: Self.editPictureSize.width, pictureHeight: Self.editPictureSize.height,
            surfaceWidth: UInt32(width), surfaceHeight: UInt32(height))
        let drawer = EditPassDrawer()
        defer { drawer.free() }
        guard let pass = drawer.prepare(pass: data, float: float) else { return nil }
        paintCells(into: drawer.framebuffer, width: drawer.size.width, height: drawer.size.height)
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), canvas.framebuffer)
        drawer.draw(pass, width: width, height: height)
        return canvas.read()
    }

    private func newEdit(_ name: String, float: Bool) throws -> [UInt8] {
        let (width, height) = Self.surfaceSize
        var canvas = Canvas(width: width, height: height)
        defer { canvas.free() }
        let pass = try EditGlPass(host: host)
        defer { pass.release() }
        let offscreen = try pass.prepare(
            name: name, pictureWidth: Self.editPictureSize.width, pictureHeight: Self.editPictureSize.height,
            surfaceWidth: UInt32(width), surfaceHeight: UInt32(height), halfFloat: float)
        paintCells(into: offscreen.fbo, width: offscreen.width, height: offscreen.height)
        try pass.draw(target: canvas.framebuffer, width: width, height: height)
        return canvas.read()
    }

    func testTheNewEditPassDrawsWhatTheOldOneDoes() throws {
        try makeContext()
        for name in glCheckEdits() {
            for float in [false, true] where !float || name == "colours" {
                let label = "edit-\(name)\(float ? "-float" : "")-macos"
                do {
                    guard let old = try oldEdit(name, float: float) else {
                        print("GL PARITY: \(label): this context has no \(float ? "half-float" : "8-bit") offscreen picture, not compared")
                        continue
                    }
                    let new = try newEdit(name, float: float)
                    assertSame(label, width: Self.surfaceSize.width, height: Self.surfaceSize.height, old: old, new: new)
                } catch {
                    XCTFail("\(label): \(error)")
                }
            }
        }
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
