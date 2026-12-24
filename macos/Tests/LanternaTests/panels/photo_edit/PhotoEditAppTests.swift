import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// The photo editor in the real app: it takes its place beside the picture and gives everything back when it goes.
@MainActor
final class PhotoEditAppTests: XCTestCase {
    private var app: AppFixture!
    private var folder: URL!

    override func setUpWithError() throws {
        guard FileManager.default.fileExists(atPath: LibMpv.path) else { throw XCTSkip("libmpv is not installed") }
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-photo-edit-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        app = try AppFixture()
        for name in ["a.png", "b.png"] {
            let bitmap = try XCTUnwrap(NSBitmapImageRep(
                bitmapDataPlanes: nil, pixelsWide: 640, pixelsHigh: 320, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
                isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
            try XCTUnwrap(bitmap.representation(using: .png, properties: [:])).write(to: folder.appendingPathComponent(name))
        }
        app.delegate.open(.single(folder.appendingPathComponent("a.png").path))
        XCTAssertTrue(AppFixture.wait(timeout: 15) { self.app.controls.imageViewState != nil })
        app.window.setContentSize(NSSize(width: 1024, height: 512))
    }

    override func tearDown() {
        app?.close()
        app = nil
        if let folder { try? FileManager.default.removeItem(at: folder) }
    }

    private func openEditor() {
        app.controls.toggleEditPicture()
        XCTAssertTrue(AppFixture.wait(timeout: 15) { self.app.controls.isEditing }, "\(app.logged)")
    }

    func testTheEditorTakesItsPlaceAndGivesItBack() throws {
        let controls = app.controls
        let picture = try XCTUnwrap(controls.pictureView)
        let whole = picture.frame
        XCTAssertTrue(controls.profile.rotate)
        openEditor()
        XCTAssertEqual(controls.settingsPanel?.photoEditOpen, true)
        XCTAssertEqual(picture.frame.width, CGFloat(editPictureWidth(windowWidth: Double(whole.width))))
        XCTAssertLessThan(picture.frame.width, whole.width)
        XCTAssertFalse(controls.profile.rotate)
        XCTAssertTrue(controls.bar.edit.isActive)

        // Nothing was changed: it closes without a question.
        controls.toggleEditPicture()
        XCTAssertTrue(AppFixture.wait { !controls.isEditing })
        XCTAssertEqual(controls.settingsPanel?.photoEditOpen, false)
        XCTAssertEqual(picture.frame, whole)
        XCTAssertTrue(controls.profile.rotate)
        XCTAssertFalse(controls.bar.edit.isActive)
    }

    func testAnotherPanelWaitsForTheEditorToClose() {
        openEditor()
        app.controls.toggleImageInfo()
        XCTAssertTrue(AppFixture.wait { self.app.controls.settingsPanel?.imageInfoOpen == true })
        XCTAssertFalse(app.controls.isEditing)
    }

    func testAnotherFileClosesTheEditor() {
        openEditor()
        let load = app.controls.loadID
        XCTAssertTrue(AppFixture.wait { self.app.controls.canStep(forward: true) })
        app.controls.stepFile(forward: true)
        XCTAssertTrue(AppFixture.wait(timeout: 15) { self.app.controls.loadID != load })
        XCTAssertFalse(app.controls.isEditing)
        XCTAssertFalse(app.controls.settingsOpen)
    }
}
