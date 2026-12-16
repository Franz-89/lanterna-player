import XCTest
@testable import Lanterna

final class SubtitleLiftTests: XCTestCase {
    private var clock: CFTimeInterval = 100
    private var sent: [(Double, Double)] = []

    private func make(height: CGFloat = 600) -> SubtitleLift {
        SubtitleLift(
            send: { [unowned self] reserve, h in sent.append((reserve, h)) }, viewHeight: { height },
            link: { _, _ in nil }, now: { [unowned self] in clock })
    }

    func testReserveCoversTheBarItsMarginAndAGap() {
        XCTAssertEqual(SubtitleLift.fullReserve(pip: false), Theme.barH + Theme.barMargin + SubtitleLift.gap)
        XCTAssertEqual(SubtitleLift.fullReserve(pip: true), Theme.pipBarH + Theme.pipBarMargin + SubtitleLift.gap)
        XCTAssertEqual(SubtitleLift.reserve(progress: 0.5, pip: false), Double(SubtitleLift.fullReserve(pip: false)) / 2)
        XCTAssertEqual(SubtitleLift.reserve(progress: 2, pip: true), Double(SubtitleLift.fullReserve(pip: true)))
    }

    func testWithoutADisplayLinkItJumpsToTheEnd() {
        let lift = make()
        lift.setShown(true)
        XCTAssertEqual(lift.progress, 1)
        XCTAssertEqual(sent.last?.0, Double(SubtitleLift.fullReserve(pip: false)))
        XCTAssertEqual(sent.last?.1, 600)
        lift.setShown(false, animated: false)
        XCTAssertEqual(sent.last?.0, 0)
    }

    func testNothingIsSentWhileTheBarStaysHidden() {
        let lift = make()
        lift.viewResized()
        lift.setShown(false, animated: false)
        lift.setPip(false)
        XCTAssertTrue(sent.isEmpty)
    }

    func testPipAndResizeResendOnlyWhenSomethingIsReserved() {
        let lift = make()
        lift.setShown(true, animated: false)
        lift.setPip(true)
        XCTAssertEqual(sent.last?.0, Double(SubtitleLift.fullReserve(pip: true)))
        let count = sent.count
        lift.viewResized()
        XCTAssertEqual(sent.count, count, "same height: nothing new")
    }

    func testAnimationFollowsTheEaseOutOfTheFade() {
        // A lift whose display link exists: steps are driven by hand.
        let lift = SubtitleLift(
            send: { [unowned self] reserve, h in sent.append((reserve, h)) }, viewHeight: { 600 },
            link: { target, selector in NSView().displayLink(target: target, selector: selector) },
            now: { [unowned self] in clock })
        lift.setShown(true)
        clock += Theme.fadeIn / 2
        lift.step()
        XCTAssertEqual(lift.progress, Motion.easeOutCubic(0.5), accuracy: 1e-9)
        clock += Theme.fadeIn
        lift.step()
        XCTAssertEqual(lift.progress, 1)
        XCTAssertEqual(sent.last?.0, Double(SubtitleLift.fullReserve(pip: false)))
        // Hiding brings it back to 0 on the fade-out.
        lift.setShown(false)
        clock += Theme.fadeOut
        lift.step()
        XCTAssertEqual(lift.progress, 0)
        XCTAssertEqual(sent.last?.0, 0)
    }
}
