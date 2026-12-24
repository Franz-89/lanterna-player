import AppKit
import UniformTypeIdentifiers

/// The open panel's "file type" menu for a panel that asks for one kind of file: that kind, then "All files".
/// Without it the panel greys out any file whose extension the system does not know; the menu lets the user pick it
/// anyway, as the file dialogs of the other apps do.
final class FileTypePopUp: NSObject {
    let view: NSView
    private let button = NSPopUpButton(frame: .zero, pullsDown: false)
    private let types: [UTType]
    private unowned let panel: NSOpenPanel

    /// `kindTitle` names the wanted files ("Subtitle files"); `types` are the ones the panel offers first.
    init(panel: NSOpenPanel, kindTitle: String, types: [UTType]) {
        self.panel = panel
        self.types = types
        let label = NSTextField(labelWithString: Strings.openFilterLabel)
        button.addItems(withTitles: [kindTitle, Strings.allFiles])
        let container = NSStackView(views: [label, button])
        container.orientation = .horizontal
        container.spacing = 8
        container.edgeInsets = NSEdgeInsets(top: 8, left: 0, bottom: 8, right: 0)
        view = container
        super.init()
        button.target = self
        button.action = #selector(changed)
        changed()
    }

    /// The panel with this menu as its accessory view; keep the returned object alive while the panel is open.
    static func attach(to panel: NSOpenPanel, kindTitle: String, types: [UTType]) -> FileTypePopUp {
        let popUp = FileTypePopUp(panel: panel, kindTitle: kindTitle, types: types)
        panel.accessoryView = popUp.view
        panel.isAccessoryViewDisclosed = true
        return popUp
    }

    /// The types the panel lets through for the selected entry; empty means every file.
    var selectedTypes: [UTType] { button.indexOfSelectedItem == 1 ? [] : types }

    @objc private func changed() {
        panel.allowedContentTypes = selectedTypes
    }
}
