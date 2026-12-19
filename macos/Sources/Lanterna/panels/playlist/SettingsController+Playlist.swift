import AppKit
import LanternaCore

extension SettingsController {
    /// Ctrl+P (⌘P) and the Playlist menu item: shows the playlist, or closes it when it is shown.
    func togglePlaylist(paths: [String], current: Int) {
        if isOpen, content == .playlist { close() } else { openPlaylist(paths: paths, current: current) }
    }

    /// Shows the playlist panel (over the settings, About or shortcuts panel when open); it takes the settings' place.
    func openPlaylist(paths: [String], current: Int) {
        guard let host, !paths.isEmpty else { return }
        if isOpen, content == .playlist { return }
        panel?.isHidden = true
        aboutPanel?.isHidden = true
        shortcutsPanel?.isHidden = true
        let wasOpen = isOpen
        content = .playlist
        isOpen = true
        let client = host.bounds.size
        let model = PlaylistPanelModel(
            width: PlaylistPanelModel.width(forClient: client.width), height: SettingsLayout.panelFrame(client: client).height,
            paths: paths, current: current)
        let view: PlaylistPanelView
        if let playlistPanel {
            view = playlistPanel
            view.reset(model: model)
        } else {
            view = PlaylistPanelView(model: model)
            view.onOutcome = { [weak self] in self?.apply($0) }
            host.addSubview(view)
            playlistPanel = view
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

    /// The playlist or the playing file changed while the panel is open.
    func updatePlaylist(paths: [String], current: Int) {
        guard playlistOpen else { return }
        playlistPanel?.update(paths: paths, current: current)
    }

    /// Arrows and Page keys move through the files, Home and End go to the ends, Esc closes. Return and Space
    /// play the row only once the focus ring is showing: before that Space keeps toggling pause.
    func handlePlaylistKey(_ event: NSEvent) -> Bool {
        guard let list = playlistPanel else { return false }
        let key: PlaylistKey
        switch event.keyCode {
        case 53:
            if !event.isARepeat { close() }
            return true
        case 126: key = .line(-1)
        case 125: key = .line(1)
        case 116: key = .page(-1)
        case 121: key = .page(1)
        case 115: key = .home
        case 119: key = .end
        case 48: key = .tab(backwards: event.modifierFlags.contains(.shift))
        case 49, 36, 76:
            guard list.model.focusVisible else { return false }
            if event.isARepeat { return true }
            key = .activate
        default: return false
        }
        if event.isARepeat, case .tab = key { return true }
        list.handle(key: key)
        return true
    }

    private func apply(_ outcome: PlaylistOutcome) {
        switch outcome {
        case .none: break
        case .close: close()
        case .play(let index, let path): onPlayPlaylistItem?(index, path)
        }
    }
}
