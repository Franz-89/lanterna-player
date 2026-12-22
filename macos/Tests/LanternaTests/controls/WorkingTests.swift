import CoreGraphics
import Foundation
import Testing
@testable import Lanterna

@Suite struct WorkingTests {
    private func area(width: CGFloat = 900, height: CGFloat = 600, shown: Bool = false, pip: Bool = false, compact: Bool = false, media: Bool = true) -> CGRect? {
        WorkingGeometry.area(contentWidth: width, height: height, controlsShown: shown, pip: pip, compact: compact, hasMedia: media)
    }

    @Test func theStripSitsAboveTheSubtitlesAndAboveTheBarWhileItIsShown() {
        let hidden = area()!
        #expect(hidden.height == Theme.workingH)
        #expect(hidden.minX == SubtitleLift.gap && hidden.width == 900 - 2 * SubtitleLift.gap)
        #expect(hidden.maxY == 600 - SubtitleLift.gap - Theme.workingSubtitleClearance)
        let shown = area(shown: true)!
        #expect(shown.maxY == 600 - SubtitleLift.fullInset(pip: false) - Theme.workingSubtitleClearance)
        #expect(shown.maxY < hidden.maxY)
    }

    @Test func itDoesNotShowWithoutMediaInThePictureInPictureWindowOrTheCompactLayout() {
        #expect(area(media: false) == nil)
        #expect(area(pip: true) == nil)
        #expect(area(compact: true) == nil)
    }

    @Test func itNeedsAStripWideEnoughAndClearOfTheMessageLine() {
        #expect(area(width: Theme.workingMinW + 2 * SubtitleLift.gap - 1) == nil)
        #expect(area(width: Theme.workingMinW + 2 * SubtitleLift.gap) != nil)
        let top = Theme.osdTopBelowTitle + Theme.osdPillH + SubtitleLift.gap
        let tall = top + SubtitleLift.fullInset(pip: false) + Theme.workingSubtitleClearance + Theme.workingH
        #expect(area(height: tall - 1, shown: true) == nil)
        #expect(area(height: tall, shown: true) != nil)
    }

    @Test func theCapsuleFitsItsTextAndNeverOutgrowsTheStrip() {
        let textX = Theme.workingPadX + Theme.workingSpinner + Theme.workingSpinnerGap
        #expect(WorkingGeometry.pillWidth(textWidth: 100.2, areaWidth: 800) == textX + 101 + Theme.workingPadX + 4)
        #expect(WorkingGeometry.pillWidth(textWidth: 1000, areaWidth: 300) == 300)
    }

    @Test func itStaysAtLeastTheMinimumTimeOnceShown() {
        #expect(WorkingGeometry.hideDelay(shownFor: 0) == Theme.workingMinShow)
        #expect(abs(WorkingGeometry.hideDelay(shownFor: 0.1) - 0.3) < 1e-9)
        #expect(WorkingGeometry.hideDelay(shownFor: 5) == 0)
    }

    @MainActor @Test func theViewTakesNoClicksAndShowsOnlyWhenWantedAndPlaced() {
        let view = WorkingView()
        #expect(view.hitTest(.zero) == nil)
        #expect(!view.isShowing)
        view.place(area: CGRect(x: 8, y: 400, width: 800, height: Theme.workingH))
        #expect(!view.isShowing, "placed but not wanted")
        view.setWanted(true)
        #expect(view.isShowing)
        view.place(area: nil)
        #expect(!view.isShowing && view.isHidden, "no room: gone at once")
        view.place(area: CGRect(x: 8, y: 400, width: 800, height: Theme.workingH))
        #expect(view.isShowing)
    }
}
