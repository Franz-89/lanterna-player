import LanternaCore
import XCTest
@testable import Lanterna

final class ArtworkGeneratorTests: XCTestCase {
    func testAMissIsRemembered() {
        var cache = MissCache(limit: 3)
        XCTAssertFalse(cache.contains("/a.mp3"))
        cache.insert("/a.mp3")
        XCTAssertTrue(cache.contains("/a.mp3"))
    }

    func testTheOldestMissIsForgottenPastTheLimit() {
        var cache = MissCache(limit: 2)
        for name in ["/a", "/b", "/c"] { cache.insert(name) }
        XCTAssertFalse(cache.contains("/a"))
        XCTAssertTrue(cache.contains("/b"))
        XCTAssertTrue(cache.contains("/c"))
        cache.insert("/c")
        XCTAssertTrue(cache.contains("/b"), "a repeated file does not push another one out")
    }

    func testThePeriodicSaveFollowsTheClockPassedIn() {
        XCTAssertFalse(RecentTracker.saveDue(last: nil, now: 1000))
        XCTAssertFalse(RecentTracker.saveDue(last: 100, now: 100 + RecentTracker.saveEvery - 1))
        XCTAssertTrue(RecentTracker.saveDue(last: 100, now: 100 + RecentTracker.saveEvery))
    }

    func testTheSubtitlePickerOffersTheCoreList() {
        XCTAssertTrue(SubtitleFiles.extensions.contains("smi"))
        XCTAssertEqual(Set(SubtitleFiles.extensions), Set(subtitleExtensions()))
    }
}
