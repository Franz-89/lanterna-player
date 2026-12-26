import AppKit
import LanternaCore

/// The open panel's "file type" menu: all media, one entry per kind of media, every file. Native panels offer such a
/// menu as an accessory view; choosing an entry changes which files the panel lets through.
final class FilterPopUp: NSObject {
    let view: NSView
    private let button = NSPopUpButton(frame: .zero, pullsDown: false)
    private unowned let panel: NSOpenPanel
    private let filters: [MediaFiles.Filter]

    init(panel: NSOpenPanel, filters: [MediaFiles.Filter] = MediaFiles.filters()) {
        self.panel = panel
        self.filters = filters
        let label = NSTextField(labelWithString: Strings.openFilterLabel)
        button.addItems(withTitles: filters.map(\.title))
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

    @objc private func changed() {
        let filter = filters[max(button.indexOfSelectedItem, 0)]
        panel.allowedContentTypes = filter.contentTypes
    }
}
