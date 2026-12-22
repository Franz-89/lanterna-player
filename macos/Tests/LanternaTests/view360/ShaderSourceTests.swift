import Foundation
import XCTest
@testable import Lanterna

/// The GLSL the 360 pass hands to the GL driver, checked with `glslangValidator` (the Khronos reference
/// front end): a slip in the text otherwise only shows at run time, as a 360 video drawn flat. CI installs
/// `glslang` with Homebrew so the check always runs there; locally it is skipped when the tool is absent.
final class ShaderSourceTests: XCTestCase {
    /// Validator messages for `source` as shader `stage` ("vert" or "frag"); `nil` when it compiles.
    /// Throws `XCTSkip` when the tool is not installed (a failure under CI).
    static func validate(stage: String, source: String) throws -> String? {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-glsl-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appendingPathComponent("shader.\(stage)")
        try source.write(to: file, atomically: true, encoding: .utf8)
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/env")
        process.arguments = ["glslangValidator", file.path]
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = pipe
        try process.run()
        let output = pipe.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        if process.terminationStatus == 0 { return nil }
        let text = String(decoding: output, as: UTF8.self)
        if process.terminationStatus == 127 || text.contains("No such file or directory") {
            if ProcessInfo.processInfo.environment["CI"] != nil {
                throw NSError(domain: "glsl", code: 1, userInfo: [NSLocalizedDescriptionKey: "glslangValidator is not installed (CI must have it)"])
            }
            throw XCTSkip("glslangValidator not installed: shader check skipped")
        }
        return text
    }

    func testTheVertexShaderIsValidGLSL() throws {
        XCTAssertNil(try Self.validate(stage: "vert", source: SpherePass.vertexSource))
    }

    func testTheFragmentShaderIsValidGLSL() throws {
        XCTAssertNil(try Self.validate(stage: "frag", source: SpherePass.fragmentSource))
    }

    func testABrokenShaderIsReported() throws {
        let broken = SpherePass.fragmentSource.replacingOccurrences(of: "fragColor = vec4(sum.rgb / cnt, 1.0);", with: "fragColor = vec4(sum.rgb / cnt, 1.0)")
        XCTAssertNotEqual(broken, SpherePass.fragmentSource)
        XCTAssertNotNil(try Self.validate(stage: "frag", source: broken))
    }

    func testTheEacShaderBranchDefinesAllSixFacesAndModeTwo() {
        XCTAssertTrue(SpherePass.fragmentSource.contains("if (uMode == 2)"))
        XCTAssertTrue(SpherePass.fragmentSource.contains("uniform vec4 uEac;"))
        for expected in [
            "EacFace(vec3(0.0, 0.0, 1.0), vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), 0.0, outer, centre, false)",
            "EacFace(vec3(0.0, 0.0, -1.0), vec3(0.0, 1.0, 0.0), vec3(1.0, 0.0, 0.0), 1.0, outer, centre, false)",
            "EacFace(vec3(1.0, 0.0, 0.0), vec3(0.0, 0.0, -1.0), vec3(0.0, 1.0, 0.0), 0.0, outer + centre, outer, true)",
            "EacFace(vec3(-1.0, 0.0, 0.0), vec3(0.0, 0.0, 1.0), vec3(0.0, 1.0, 0.0), 0.0, 0.0, outer, true)",
            "EacFace(vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0), vec3(1.0, 0.0, 0.0), 1.0, outer + centre, outer, true)",
            "EacFace(vec3(0.0, -1.0, 0.0), vec3(0.0, 0.0, -1.0), vec3(1.0, 0.0, 0.0), 1.0, 0.0, outer, true)",
        ] {
            XCTAssertTrue(SpherePass.fragmentSource.contains(expected), "missing \(expected)")
        }
    }

    func testTheEquirectangularPathMeasuresFromTheMiddleOfThePictureAndAppliesThePose() {
        let source = SpherePass.fragmentSource
        // The middle of the picture shifts the longitude, which wraps back to (-pi, pi]; the latitude shifts too.
        XCTAssertTrue(source.contains("uniform float uOffH, uOffV;"))
        XCTAssertTrue(source.contains("float lon = atan(d.x, d.z) - radians(uOffH);"))
        XCTAssertTrue(source.contains("lon -= 2.0 * PI * ceil((lon - PI) / (2.0 * PI));"))
        XCTAssertTrue(source.contains("float lat = asin(clamp(d.y, -1.0, 1.0)) - radians(uOffV);"))
        // Every ray lookup of the plain path goes through the pose; the footprint angle stays on the unrotated rays.
        XCTAssertTrue(source.contains("vec3 d0 = level(r0);"))
        XCTAssertTrue(source.contains("to_uv(level(ray(pos + o * px, aspect)))"))
        XCTAssertFalse(source.contains("to_uv(ray("))
        XCTAssertTrue(source.contains("float ang = max(acos(clamp(dot(r0, ray(pos + vec2(px.x, 0.0), aspect)), -1.0, 1.0)),"))
    }
}
