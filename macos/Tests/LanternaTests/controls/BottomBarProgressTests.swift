import AppKit
import XCTest
@testable import Lanterna

/// A report that changes only the position keeps the labels true and moves the seek knob only when it shows.
@MainActor
final class BottomBarProgressTests: XCTestCase {
    private func bar() -> BottomBarView {
        let bar = BottomBarView()
        bar.setFrameSize(NSSize(width: 960, height: Theme.barH))
        return bar
    }

    func testTheSeekKnobSkipsAMoveSmallerThanHalfAPoint() {
        let bar = bar()
        var model = BarModel(hasMedia: true, position: 10, duration: 100_000)
        bar.apply(model)
        let before = bar.seek.value
        model.position = 11
        bar.apply(model)
        XCTAssertEqual(bar.seek.value, before, "one second of a very long file is under half a point")
        XCTAssertEqual(bar.elapsed.text, TimeFormat.clock(11))
        model.position = 50_000
        bar.apply(model)
        XCTAssertEqual(bar.seek.value, 0.5, accuracy: 1e-9)
    }

    func testTheRemainingLabelFollowsAPausedSeekInsideOneSecond() {
        let bar = bar()
        var model = BarModel(hasMedia: true, position: 10.9, duration: 100.5, showRemaining: true)
        bar.apply(model)
        model.position = 10.2
        bar.apply(model)
        XCTAssertEqual(bar.total.text, TimeFormat.remaining(duration: 100.5, position: 10.2))
        model.position = 10.9
        bar.apply(model)
        XCTAssertEqual(bar.total.text, TimeFormat.remaining(duration: 100.5, position: 10.9))
    }

    func testAPositionThatIsNotANumberDoesNotCrash() {
        let bar = bar()
        var model = BarModel(hasMedia: true, position: 5, duration: 60)
        bar.apply(model)
        model.position = .nan
        bar.apply(model)
        model.position = .infinity
        bar.apply(model)
    }
}
