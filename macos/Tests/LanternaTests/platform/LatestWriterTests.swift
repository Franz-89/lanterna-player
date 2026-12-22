import XCTest

@testable import Lanterna

final class LatestWriterTests: XCTestCase {
    private final class Log: @unchecked Sendable {
        private let lock = NSLock()
        private var values: [Int] = []
        func add(_ v: Int) { lock.lock(); values.append(v); lock.unlock() }
        var all: [Int] { lock.lock(); defer { lock.unlock() }; return values }
    }

    func testTheLastValueIsOnDiskAfterAFlushAndTheMainThreadDoesNotWrite() {
        let log = Log()
        let writer = LatestWriter<Int>(label: "test.writer") { value in
            XCTAssertFalse(Thread.isMainThread)
            Thread.sleep(forTimeInterval: 0.01)
            log.add(value)
        }
        for i in 1...50 { writer.submit(i) }
        writer.flush()
        XCTAssertEqual(log.all.last, 50, "the newest value is never lost")
        XCTAssertLessThan(log.all.count, 50, "values that arrive while one waits replace it")
    }

    func testAFlushWithNothingPendingReturns() {
        let writer = LatestWriter<Int>(label: "test.empty") { _ in XCTFail("nothing to write") }
        writer.flush()
    }

    func testTheAudioWidthIsReadOnceAndTheLastWidthSurvivesAFlush() throws {
        let dir = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("audio-width-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let remembered = RememberedAudioWidth(directory: dir)
        XCTAssertNil(remembered.width())
        remembered.save(500)
        remembered.save(640)
        XCTAssertEqual(remembered.width(), 640, "kept in memory, no second read")
        remembered.flush()
        XCTAssertEqual(AudioWidthStore.load(from: dir), 640)
    }
}
