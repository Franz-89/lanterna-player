import XCTest

@testable import Lanterna

final class OpenRefusalTests: XCTestCase {
    func testAFolderIsRefused() {
        let folder = NSTemporaryDirectory()
        XCTAssertNotNil(MediaFiles.refusal(for: .single(folder)))
        XCTAssertNotNil(MediaFiles.refusal(for: .playlist([folder])))
    }

    func testAVanishedPathIsRefused() {
        XCTAssertNotNil(MediaFiles.refusal(for: .single("/definitely/not/here.mkv")))
    }

    func testARegularFileIsNotRefused() throws {
        let file = NSTemporaryDirectory() + "open-refusal-\(UUID().uuidString).mkv"
        try Data().write(to: URL(fileURLWithPath: file))
        defer { try? FileManager.default.removeItem(atPath: file) }
        XCTAssertNil(MediaFiles.refusal(for: .single(file)))
        XCTAssertNil(MediaFiles.refusal(for: .playlist(["/definitely/not/here.mkv", file])))
    }
}
