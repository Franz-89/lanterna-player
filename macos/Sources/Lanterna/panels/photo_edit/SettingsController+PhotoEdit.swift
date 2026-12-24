import AppKit
import LanternaCore

/// The photo editor in the settings' place. Its content comes from `PhotoEditController`.
extension SettingsController {
    /// Whether the photo editor is what the open panel shows.
    var photoEditOpen: Bool { isOpen && content == .photoEdit }

    /// The height the panel has in the window now.
    var photoEditHeight: CGFloat { SettingsLayout.panelFrame(client: host?.bounds.size ?? .zero).height }

    /// Shows the photo editor (over another panel when one is open), as `view` says. `nil` without a window to show it in.
    func openPhotoEdit(_ view: EditorView) -> PhotoEditPanelView? {
        guard let host else { return nil }
        presentPanel(
            .photoEdit, in: host, slot: \.photoEditPanel, make: { PhotoEditPanelView(view: view) }, reset: { $0.reset(view: view) })
        return photoEditPanel
    }
}
