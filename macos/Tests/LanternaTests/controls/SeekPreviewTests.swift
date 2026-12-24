import AppKit
import LanternaCore
import XCTest
@testable import Lanterna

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

@MainActor
final class SeekTooltipViewTests: XCTestCase {
    func testTheCardHasRoomForTheTextsAndSitsOnWholePoints() {
        let tooltip = SeekTooltipView()
        tooltip.show(text: "12:34", chapter: "Chapter two", withThumb: false, aspect: 1, anchorX: 333.3, barTop: 500, containerWidth: 800)
        let fields = tooltip.subviews.compactMap { $0 as? NSTextField }.filter { !$0.isHidden }
        XCTAssertEqual(fields.map(\.stringValue).sorted(), ["12:34", "Chapter two"])
        for field in fields {
            XCTAssertGreaterThanOrEqual(field.frame.width, field.attributedStringValue.size().width + SeekTooltipView.fieldSlack)
        }
        XCTAssertEqual(tooltip.frame.origin.x, tooltip.frame.origin.x.rounded())
        XCTAssertEqual(tooltip.frame.maxY, 500 - Theme.tooltipGap, accuracy: 0.5)
    }
}
