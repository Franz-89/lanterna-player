import AppKit
import LanternaCore

extension ControlsController {
    /// Reads the playlist position and the shuffle state back from the core, and shows them in the panel if open.
    /// `tellSeries`: the series features hear of the new playlist (not when a file just loaded: they get it with the file).
    func syncPlaylist(tellSeries: Bool = true) {
        guard let player else { return }
        shuffled = player.isShuffled
        if settingsPanel?.playlistOpen == true, let list = player.playlist() {
            folder = (list.index, list.paths.count)
            settingsPanel?.updatePlaylist(paths: list.paths, current: list.index)
        } else {
            folder = player.folderPosition()
        }
        if tellSeries { series.playlistChanged() }
        syncBar()
    }

    /// ⌘P and the menu item: opens the playlist panel, or closes it when it is open.
    func togglePlaylist() {
        guard !window.isPip, hasMedia, let list = player?.playlist(), !list.paths.isEmpty else { return }
        if leaveEditor(for: { [weak self] in self?.togglePlaylist() }) { return }
        closeGear()
        overlay().togglePlaylist(paths: list.paths, current: list.index)
    }

    /// A row of the playlist panel was chosen.
    func playPlaylistItem(index: Int, path: String) {
        if leaveEditor(for: { [weak self] in self?.playPlaylistItem(index: index, path: path) }) { return }
        player?.playPlaylistItem(index: index, path: path, resume: state.eofReached) { [weak self] in
            self?.showError(Strings.cannotOpen)
        }
    }
}
