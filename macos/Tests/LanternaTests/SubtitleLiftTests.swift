import XCTest
@testable import Lanterna

final class SubtitleLiftTests: XCTestCase {
    private var clock: CFTimeInterval = 100
    private var sent: [(UInt32?, UInt32)] = []

    private func make(height: CGFloat = 600, scale: CGFloat = 2, link: Bool = false) -> SubtitleLift {
        SubtitleLift(
            send: { [unowned self] inset, h in sent.append((inset, h)) }, viewMetrics: { (height, scale) },
            link: { target, selector in link ? NSView().displayLink(target: target, selector: selector) : nil },
            now: { [unowned self] in clock })
    }

    private func full(pip: Bool = false, scale: CGFloat = 2) -> UInt32 {
        UInt32((SubtitleLift.fullInset(pip: pip) * scale).rounded())
    }

    func testInsetCoversTheBarItsMarginAndAGapInBackingPixels() {
        XCTAssertEqual(SubtitleLift.gap, 8)
        XCTAssertEqual(SubtitleLift.fullInset(pip: false), Theme.barH + Theme.barMargin + SubtitleLift.gap)
        XCTAssertEqual(SubtitleLift.fullInset(pip: true), Theme.pipBarH + Theme.pipBarMargin + SubtitleLift.gap)
        XCTAssertEqual(SubtitleLift.inset(progress: 1, pip: false, scale: 2), full())
        XCTAssertEqual(SubtitleLift.inset(progress: 0.5, pip: false, scale: 1), UInt32((SubtitleLift.fullInset(pip: false) / 2).rounded()))
        XCTAssertEqual(SubtitleLift.inset(progress: 2, pip: true, scale: 2), full(pip: true))
        XCTAssertNil(SubtitleLift.inset(progress: 0, pip: false, scale: 2))
        XCTAssertNil(SubtitleLift.inset(progress: -1, pip: false, scale: 2))
    }

    func testWithoutADisplayLinkItJumpsToTheEnd() {
        let lift = make()
        lift.setShown(true)
        XCTAssertEqual(lift.progress, 1)
        XCTAssertEqual(sent.last?.0, full())
        XCTAssertEqual(sent.last?.1, 1200, "the view height is in backing pixels")
        lift.setShown(false, animated: false)
        XCTAssertEqual(sent.count, 2)
        XCTAssertNil(sent.last?.0, "nil once the bar is gone")
    }

    func testNothingIsSentWhileTheBarStaysHidden() {
        let lift = make()
        lift.viewResized()
        lift.setShown(false, animated: false)
        lift.setPip(false)
        XCTAssertTrue(sent.isEmpty)
    }

    func testPipAndResizeResendOnlyWhenSomethingChanges() {
        let lift = make()
        lift.setShown(true, animated: false)
        lift.setPip(true)
        XCTAssertEqual(sent.last?.0, full(pip: true))
        let count = sent.count
        lift.viewResized()
        XCTAssertEqual(sent.count, count, "same height and inset: nothing new")
    }

    func testAnimationFollowsTheEaseOutOfTheFadeAndSkipsRepeatedValues() {
        let lift = make(link: true)
        lift.setShown(true)
        clock += Theme.fadeIn / 2
        lift.step()
        XCTAssertEqual(lift.progress, Motion.easeOutCubic(0.5), accuracy: 1e-9)
        let mid = sent.count
        lift.step()
        XCTAssertEqual(sent.count, mid, "same time, same rounded value: not sent again")
        clock += Theme.fadeIn
        lift.step()
        XCTAssertEqual(lift.progress, 1)
        XCTAssertEqual(sent.last?.0, full())
        // Hiding brings it back to nothing on the fade-out.
        lift.setShown(false)
        clock += Theme.fadeOut
        lift.step()
        XCTAssertEqual(lift.progress, 0)
        XCTAssertNil(sent.last?.0)
    }
}
