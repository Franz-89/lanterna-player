import AppKit
import LanternaCore

/// What the panels of the core ask of the app: the height a note takes. The core asks while it holds the panel, so this
/// never calls a panel back. Not named `PanelHostImpl`: the generated bindings already have a class of that name.
final class PanelTextMeasure: PanelHost, @unchecked Sendable {
    func noteHeight(text: String, width: Double) -> Double {
        Double(PhotoEditText.noteHeight(text, width: CGFloat(width)))
    }
}
