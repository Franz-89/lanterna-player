import XCTest
@testable import Lanterna

/// What the files and addresses given on the command line open: the same preparation as Finder and drops.
final class CommandLineRequestTests: XCTestCase {
    private func makeFiles(_ names: [String]) throws -> [String] {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-cli-\(UUID())", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return try names.map { name in
            let url = dir.appendingPathComponent(name)
            try Data().write(to: url)
            return url.path
        }
    }

    func testNothingOpensNothing() {
        XCTAssertNil(MediaFiles.request(fromArguments: []))
    }

    func testOneFileWithAFileThatIsNotMediaKeepsItsFolderAsThePlaylist() throws {
        let paths = try makeFiles(["a.mp4", "notes.txt"])
        XCTAssertEqual(MediaFiles.request(fromArguments: paths), .single(paths[0]))
    }

    func testSeveralMediaFilesMakeAPlaylist() throws {
        let paths = try makeFiles(["a.mkv", "b.mkv"])
        XCTAssertEqual(MediaFiles.request(fromArguments: paths), .playlist(paths))
    }

    func testAnAddressOpensOnItsOwn() {
        XCTAssertEqual(MediaFiles.request(fromArguments: ["https://example.com/a.mp4", "https://example.com/b.mp4"]), .single("https://example.com/a.mp4"))
    }

    func testAnAddressAmongFilesIsLeftOut() throws {
        let paths = try makeFiles(["a.mkv", "b.mkv"])
        XCTAssertEqual(MediaFiles.request(fromArguments: [paths[0], "https://example.com/x.mp4", paths[1]]), .playlist(paths))
    }

    func testFilesWinOverAnAddressThatComesFirst() throws {
        let paths = try makeFiles(["a.mkv", "b.mkv"])
        XCTAssertEqual(MediaFiles.request(fromArguments: ["https://example.com/x.mp4"] + paths), .playlist(paths))
    }

    func testWhatIsLeftOutComesBackAsANotice() throws {
        let paths = try makeFiles(["a.mkv"])
        XCTAssertNil(MediaFiles.notice(fromArguments: paths))
        XCTAssertNotNil(MediaFiles.notice(fromArguments: paths + ["https://example.com/x.mp4"]))
        XCTAssertNotNil(MediaFiles.notice(fromArguments: ["https://example.com/a.mp4", "https://example.com/b.mp4"]))
    }
}
