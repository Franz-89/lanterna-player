import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// The picture bar in the real app: its buttons follow the 360 view, and the gear takes the place of a panel.
@MainActor
final class PictureBarTests: XCTestCase {
    private var app: AppFixture!
    private var folder: URL!

    override func setUpWithError() throws {
        guard FileManager.default.fileExists(atPath: LibMpv.path) else { throw XCTSkip("libmpv is not installed") }
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-picture-bar-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        app = try AppFixture()
        let picture = folder.appendingPathComponent("flat.png")
        let bitmap = try XCTUnwrap(NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: 640, pixelsHigh: 320, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
            isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        try XCTUnwrap(bitmap.representation(using: .png, properties: [:])).write(to: picture)
        app.delegate.open(.single(picture.path))
        XCTAssertTrue(AppFixture.wait(timeout: 15) { self.app.controls.imageViewState != nil })
    }

    override func tearDown() {
        app?.close()
        app = nil
        if let folder { try? FileManager.default.removeItem(at: folder) }
    }

    func testZoomAndRotationGoOffInThe360ViewAndComeBack() {
        let bar = app.controls.bar
        app.controls.syncBar()
        XCTAssertTrue(bar.zoom.isEnabled)
        XCTAssertTrue(bar.rotate.isEnabled)

        app.controls.look.choose(.equirectangular(stereo: .mono))
        XCTAssertTrue(AppFixture.wait { self.app.controls.look.is360 })
        XCTAssertFalse(bar.zoom.isEnabled)
        XCTAssertFalse(bar.rotate.isEnabled)

        app.controls.look.choose(nil)
        XCTAssertTrue(AppFixture.wait { !self.app.controls.look.is360 })
        XCTAssertTrue(AppFixture.wait { bar.zoom.isEnabled && bar.rotate.isEnabled })
    }

    func testTheGearTakesThePlaceOfTheInformationPanel() {
        app.window.setContentSize(NSSize(width: 1024, height: 512))
        app.controls.showControls()
        app.controls.toggleImageInfo()
        XCTAssertTrue(app.controls.settingsOpen)
        app.controls.toggleGear()
        XCTAssertTrue(app.controls.gearOpen)
        XCTAssertFalse(app.controls.settingsOpen)
        // The bar moves while the panel slides out: the gear stays above it.
        for progress in [1, 0.5, 0] as [CGFloat] {
            app.controls.settingsPanel?.onProgress?(progress)
            XCTAssertEqual(gearPanel?.frame.maxX ?? 0, app.controls.view.barFrame().maxX, accuracy: 1, "at \(progress)")
        }

        app.controls.toggleImageInfo()
        XCTAssertTrue(app.controls.settingsOpen)
        XCTAssertTrue(AppFixture.wait { !self.app.controls.gearOpen })
    }

    private var gearPanel: NSView? {
        func find(_ view: NSView?) -> NSView? {
            guard let view else { return nil }
            return view is GearPanelView ? view : view.subviews.lazy.compactMap(find).first
        }
        return find(app.window.contentView)
    }
}
