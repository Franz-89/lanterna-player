import LanternaCore
import XCTest
@testable import Lanterna

@MainActor
final class SliderViewTests: XCTestCase {
    private func slider() -> SliderView {
        let s = SliderView(trackHeight: 4, trackHoverHeight: 6, label: "test")
        s.frame = CGRect(x: 0, y: 0, width: 96, height: 28)
        s.value = 1
        return s
    }

    func testClickMovesTheDrawnValueAndItStaysAfterRelease() {
        let s = slider()
        s.begin(at: 0.66)
        s.end(at: 0.66)
        XCTAssertEqual(s.value, 0.66, accuracy: 1e-9)
        XCTAssertFalse(s.isDragging)
    }

    func testDragFollowsThePointer() {
        let s = slider()
        var seen: [Double] = []
        s.onChange = { seen.append($0) }
        s.begin(at: 1)
        s.move(to: 0.5)
        XCTAssertEqual(s.value, 0.5, accuracy: 1e-9)
        s.move(to: 0.2)
        s.end(at: 0.2)
        XCTAssertEqual(s.value, 0.2, accuracy: 1e-9)
        XCTAssertEqual(seen, [0.5, 0.2])
    }

    func testBarKeepsTheDraggedValueWhenTheSameModelArrivesAfterTheDrag() {
        let bar = BottomBarView()
        bar.setFrameSize(NSSize(width: 960, height: Theme.barH))
        var model = BarModel(hasMedia: true, duration: 60, volume: 100)
        bar.apply(model)
        // The slider holds the volume as a fraction of its 0...130 range.
        XCTAssertEqual(bar.volume.value, 100 / volumeLimit(casting: false), accuracy: 1e-9)
        let dragged = volumeAt(width: bar.volume.trackWidth, fraction: 0.4, dragging: false) / volumeLimit(casting: false)
        bar.volume.begin(at: 0.4)
        model.volume = 66
        bar.apply(model)           // arrives while dragging: must not pull the slider back
        bar.volume.end(at: 0.4)
        bar.apply(model)           // identical model after the drag
        XCTAssertEqual(bar.volume.value, dragged, accuracy: 1e-9)
        model.volume = 40          // a later change from the player is shown
        bar.apply(model)
        XCTAssertEqual(bar.volume.value, 40 / volumeLimit(casting: false), accuracy: 1e-9)
    }
}
