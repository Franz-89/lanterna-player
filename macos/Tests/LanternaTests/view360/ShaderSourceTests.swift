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
}
