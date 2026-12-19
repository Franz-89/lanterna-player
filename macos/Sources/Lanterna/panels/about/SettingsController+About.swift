import AppKit
import LanternaCore

extension SettingsController {
    /// The "Informazioni su Lanterna" entries: shows the About panel (over the settings when they are open).
    func openAbout() {
        guard let host else { return }
        if isOpen, content == .about { return }
        panel?.isHidden = true
        shortcutsPanel?.isHidden = true
        playlistPanel?.isHidden = true
        let wasOpen = isOpen
        content = .about
        isOpen = true
        let height = SettingsLayout.panelFrame(client: host.bounds.size).height
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
        let model = AboutPanelModel(version: version, content: AboutContent.load(resources: resources), height: height)
        let view: AboutPanelView
        if let aboutPanel {
            view = aboutPanel
            view.reset(model: model)
        } else {
            view = AboutPanelView(model: model)
            view.onOutcome = { [weak self] in self?.apply($0) }
            host.addSubview(view)
            aboutPanel = view
        }
        view.isHidden = false
        place(view)
        if !wasOpen {
            onOpenChanged?(true)
            animate(to: 1)
        } else {
            onProgress?(CGFloat(progress))
        }
        window.makeFirstResponder(nil)
    }

    func handleAboutKey(_ event: NSEvent) -> Bool {
        guard let about = aboutPanel else { return false }
        switch event.keyCode {
        case 53: close()
        case 48: about.handle(key: .tab(backwards: event.modifierFlags.contains(.shift)))
        case 123: about.handle(key: .left)
        case 124: about.handle(key: .right)
        case 125: about.handle(key: .down)
        case 126: about.handle(key: .up)
        case 49, 36, 76: about.handle(key: .activate)
        case 116: about.handle(scroll: .page(-1))
        case 121: about.handle(scroll: .page(1))
        case 115: about.handle(scroll: .home)
        case 119: about.handle(scroll: .end)
        default: return false
        }
        return true
    }

    private func apply(_ outcome: AboutOutcome) {
        switch outcome {
        case .none: break
        case .close: close()
        case .openLicences:
            if let folder = resources?.appendingPathComponent(AboutContent.folderName, isDirectory: true) { NSWorkspace.shared.open(folder) }
        case .openNotices:
            if let file = resources?.appendingPathComponent(AboutContent.folderName).appendingPathComponent(AboutContent.noticesName),
                FileManager.default.fileExists(atPath: file.path)
            {
                NSWorkspace.shared.open(file)
            }
        }
    }
}
