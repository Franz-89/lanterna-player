import AppKit
import LanternaCore

/// The conversion panel in the settings' place. Its content comes from `ConvertController`.
extension SettingsController {
    /// Whether the conversion panel is what the open panel shows.
    var convertOpen: Bool { isOpen && content == .convert }

    /// The height the panel has in the window now.
    var convertHeight: CGFloat { SettingsLayout.panelFrame(client: host?.bounds.size ?? .zero).height }

    /// Shows the conversion panel (over another panel when one is open), as `scene` says. `nil` without a window to show
    /// it in.
    func openConvert(_ scene: ConvertScene) -> ConvertPanelView? {
        guard let host else { return nil }
        presentPanel(
            .convert, in: host, slot: \.convertPanel, make: { ConvertPanelView(scene: scene) }, reset: { $0.reset(scene: scene) })
        return convertPanel
    }
}
