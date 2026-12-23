import AppKit
import LanternaCore

/// The photo editor as the rest of the app sees it.
extension ControlsController {
    /// The photo editor is open.
    var isEditing: Bool { createdPhotoEdit?.isOpen ?? false }

    /// E on a picture, the bar's button and the Video menu: opens the photo editor, or asks it to close.
    func toggleEditPicture() { photoEdit.toggle() }

    /// For whatever would take the place of the photo editor: another panel, another file, the end of the app. False when
    /// the editor is not open and the caller goes on. True when it is: `next` then runs once the editor has closed, which
    /// can take an answer about unsaved changes, or never when the user stays.
    func leaveEditor(for next: @escaping () -> Void) -> Bool { createdPhotoEdit?.leave(for: next) ?? false }

    func connectPhotoEdit(_ player: PlayerController) {
        player.onPhotoEditReady = { [weak self] failure in self?.createdPhotoEdit?.ready(failure: failure) }
        player.onPhotoEditSaved = { [weak self] end in self?.createdPhotoEdit?.saved(end) }
        player.onPhotoEditEnded = { [weak self] reason in self?.createdPhotoEdit?.ended(reason) }
        player.leaveFirst = { [weak self] next in self?.leaveEditor(for: next) ?? false }
    }

    /// The editor opened or closed: the window offers other things for the file.
    func photoEditChanged() {
        refreshProfile()
        syncBar()
        reschedule()
    }

    /// Whether `location` (in the window) is on a control over the picture.
    func isOverControls(_ location: NSPoint) -> Bool {
        let point = view.convert(location, from: nil)
        return view.isOverBar(point) || view.isOverCompass(point)
    }

    /// The button went down on the picture at `point`, in pixels: whether the editor uses the press.
    func editorTakesPress(at point: ImagePoint) -> Bool { createdPhotoEdit?.picturePressed(at: point) ?? false }

    /// The editor follows the pointer over the picture until the button is up.
    var editorHoldsPicture: Bool { createdPhotoEdit?.holdsPicture ?? false }
}
