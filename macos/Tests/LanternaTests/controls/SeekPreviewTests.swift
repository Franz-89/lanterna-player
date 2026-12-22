import AppKit
import LanternaCore
import XCTest
@testable import Lanterna

final class TooltipMathTests: XCTestCase {
    func testAspectFitKeepsTheAspectInsideTheBox() {
        let fit = TooltipMath.aspectFit(source: CGSize(width: 1920, height: 1080), in: CGSize(width: 208, height: 118))
        XCTAssertEqual(fit.width, 208, accuracy: 0.01)
        XCTAssertEqual(fit.height, 117, accuracy: 0.01)
        let tall = TooltipMath.aspectFit(source: CGSize(width: 1080, height: 1920), in: CGSize(width: 208, height: 118))
        XCTAssertEqual(tall.height, 118, accuracy: 0.01)
        XCTAssertEqual(tall.width, 66.375, accuracy: 0.01)
        XCTAssertEqual(TooltipMath.aspectFit(source: .zero, in: CGSize(width: 10, height: 10)), .zero)
    }

    func testThumbSizeIsCappedByWidthHeightAndRoom() {
        XCTAssertEqual(TooltipMath.thumbSize(aspect: 16.0 / 9.0).height, 117, accuracy: 0.01)
        let tall = TooltipMath.thumbSize(aspect: 0.5625)
        XCTAssertEqual(tall.height, 118, accuracy: 0.01)
        XCTAssertEqual(tall.width, 118 * 0.5625, accuracy: 0.01)
        XCTAssertEqual(TooltipMath.thumbSize(aspect: 0).width, 208, accuracy: 0.01)
        // Little room above the bar: 100 - 14 - 32 - 7 - 8 = 39 high.
        XCTAssertEqual(TooltipMath.thumbSize(aspect: 16.0 / 9.0, barTop: 100).height, 39, accuracy: 0.01)
    }

    func testSizes() {
        let pill = TooltipMath.size(textWidth: 40, withThumb: false, aspect: 1.78)
        XCTAssertEqual(pill.size, CGSize(width: 72, height: 32))
        XCTAssertFalse(pill.thumb)
        let card = TooltipMath.size(textWidth: 40, withThumb: true, aspect: 16.0 / 9.0)
        XCTAssertTrue(card.thumb)
        XCTAssertEqual(card.size.width, 222, accuracy: 0.01)
        XCTAssertEqual(card.size.height, 7 + 117 + 32, accuracy: 0.01)
        XCTAssertLessThanOrEqual(card.size.width, Theme.tooltipMaxW)
        // No room for a thumbnail: only the caption.
        XCTAssertFalse(TooltipMath.size(textWidth: 40, withThumb: true, aspect: 1.78, barTop: 50).thumb)
    }

    func testAChapterGrowsTheTextBlockAndTheCard() {
        XCTAssertEqual(TooltipMath.textBlock(hasChapter: false), Theme.tooltipCaptionH)
        XCTAssertEqual(TooltipMath.textBlock(hasChapter: true), 48)
        let plain = TooltipMath.thumbSize(aspect: 16.0 / 9.0)
        XCTAssertEqual(TooltipMath.thumbSize(aspect: 16.0 / 9.0, hasChapter: true), plain, "room is not the limit here")
        // Little room above the bar: the taller text block leaves 16 less points for the picture.
        XCTAssertEqual(TooltipMath.thumbSize(aspect: 16.0 / 9.0, barTop: 100, hasChapter: true).height, 23, accuracy: 0.01)

        let card = TooltipMath.size(textWidth: 40, chapterWidth: 100, withThumb: true, aspect: 16.0 / 9.0)
        XCTAssertTrue(card.thumb)
        XCTAssertEqual(card.size.height, 7 + 117 + 48, accuracy: 0.01)
        XCTAssertLessThanOrEqual(card.size.width, Theme.tooltipMaxW)
        // Without a picture a chapter makes a two-line card as wide as its name needs.
        let pill = TooltipMath.size(textWidth: 40, chapterWidth: 100, withThumb: false, aspect: 1.78)
        XCTAssertFalse(pill.thumb)
        XCTAssertEqual(pill.size, CGSize(width: 124, height: 50))
        let capped = TooltipMath.size(textWidth: 40, chapterWidth: 5000, withThumb: false, aspect: 1.78)
        XCTAssertEqual(capped.size.width, Theme.tooltipCaptionMaxW)
        // No room for a picture even with only the caption: the card has no thumbnail.
        XCTAssertFalse(TooltipMath.size(textWidth: 40, chapterWidth: 100, withThumb: true, aspect: 1.78, barTop: 50).thumb)
    }

    func testFrameIsCentredAboveTheBarAndKeptInsideTheWindow() {
        let size = CGSize(width: 100, height: 30)
        let mid = TooltipMath.frame(anchorX: 400, size: size, barTop: 500, containerWidth: 800)
        XCTAssertEqual(mid, CGRect(x: 350, y: 456, width: 100, height: 30))
        XCTAssertEqual(TooltipMath.frame(anchorX: 0, size: size, barTop: 500, containerWidth: 800).minX, 8)
        XCTAssertEqual(TooltipMath.frame(anchorX: 800, size: size, barTop: 500, containerWidth: 800).maxX, 792)
        XCTAssertEqual(TooltipMath.frame(anchorX: 50, size: size, barTop: 20, containerWidth: 800).minY, 0)
        // A window narrower than the tooltip: it starts at the inset.
        XCTAssertEqual(TooltipMath.frame(anchorX: 50, size: size, barTop: 500, containerWidth: 90).minX, 8)
    }
}

@MainActor
final class ThumbnailLoaderTests: XCTestCase {
    private func pump(_ seconds: TimeInterval) {
        let e = expectation(description: "wait")
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { e.fulfill() }
        wait(for: [e], timeout: seconds + 2)
    }

    func testBurstOfRequestsFetchesOnlyTheLast() {
        let fetched = LockedBox<[Double]>([])
        let loader = ThumbnailLoader<Double>(debounce: 0.03, queue: DispatchQueue(label: "t")) { s in
            fetched.update { $0.append(s) }
            return s
        }
        var got: [Double] = []
        loader.onImage = { got.append($0) }
        for s in [1.0, 2, 3, 4] { loader.request(seconds: s) }
        pump(0.3)
        XCTAssertEqual(fetched.value, [4])
        XCTAssertEqual(got, [4])
    }

    func testCancelDropsPendingAndRunningResults() {
        let started = expectation(description: "the fetch is running")
        let release = DispatchSemaphore(value: 0)
        let queue = DispatchQueue(label: "t")
        let loader = ThumbnailLoader<Double>(debounce: 0.03, queue: queue) { s in
            started.fulfill()
            release.wait()
            return s
        }
        var got: [Double] = []
        loader.onImage = { got.append($0) }
        loader.request(seconds: 1)
        wait(for: [started], timeout: 10)
        loader.cancel()
        release.signal()
        queue.sync {}  // the fetch is over: its result, if any, is on its way to the main queue
        pump(0.1)
        XCTAssertEqual(got, [])
    }

    func testNewestResultWinsOverAnOlderOneStillRunning() {
        let firstStarted = expectation(description: "the first fetch is running")
        let releaseFirst = DispatchSemaphore(value: 0)
        let loader = ThumbnailLoader<Double>(debounce: 0.01, queue: DispatchQueue(label: "t")) { s in
            if s == 1 {
                firstStarted.fulfill()
                releaseFirst.wait()
            }
            return s
        }
        var got: [Double] = []
        let secondArrived = expectation(description: "the second image is delivered")
        loader.onImage = {
            got.append($0)
            if $0 == 2 { secondArrived.fulfill() }
        }
        loader.request(seconds: 1)
        wait(for: [firstStarted], timeout: 10)
        loader.request(seconds: 2)
        releaseFirst.signal()
        // The queue is serial: the first result has been handed to the main thread before the second.
        wait(for: [secondArrived], timeout: 10)
        XCTAssertEqual(got, [2])
    }

    func testUnsupportedStopsFurtherRequestsUntilReset() {
        let count = LockedBox(0)
        let loader = ThumbnailLoader<Double>(debounce: 0.01, queue: DispatchQueue(label: "t")) { _ in
            count.update { $0 += 1 }
            throw ThumbnailFailure.unsupported
        }
        var unsupported = 0
        loader.onUnsupported = { unsupported += 1 }
        loader.request(seconds: 1)
        pump(0.15)
        loader.request(seconds: 2)
        pump(0.15)
        XCTAssertEqual(count.value, 1)
        XCTAssertEqual(unsupported, 1)
        XCTAssertTrue(loader.isUnsupported)
        loader.reset()
        XCTAssertFalse(loader.isUnsupported)
    }

    func testAFailedFrameDoesNotStopLaterOnes() {
        let loader = ThumbnailLoader<Double>(debounce: 0.01, queue: DispatchQueue(label: "t")) { s in
            if s == 1 { throw ThumbnailFailure.failed }
            return s
        }
        var got: [Double] = []
        loader.onImage = { got.append($0) }
        loader.request(seconds: 1)
        pump(0.15)
        loader.request(seconds: 2)
        pump(0.15)
        XCTAssertEqual(got, [2])
        XCTAssertFalse(loader.isUnsupported)
    }
}

final class LockedBox<T>: @unchecked Sendable {
    private let lock = NSLock()
    private var _value: T
    init(_ v: T) { _value = v }
    var value: T { lock.withLock { _value } }
    func update(_ body: (inout T) -> Void) { lock.withLock { body(&_value) } }
}

final class TooltipFieldSlackTests: XCTestCase {
    func testChapterCardKeepsRoomForTheTextFieldAroundTheName() {
        let name: CGFloat = 80 + TooltipMath.fieldSlack
        let card = TooltipMath.size(textWidth: 30, chapterWidth: name, withThumb: false, aspect: 16.0 / 9.0).size
        // The name's field is the card minus 12 on each side: it must be at least as wide as the name measured.
        XCTAssertGreaterThanOrEqual(card.width - 24, name)
        XCTAssertGreaterThan(TooltipMath.fieldSlack, 0)
    }
}
