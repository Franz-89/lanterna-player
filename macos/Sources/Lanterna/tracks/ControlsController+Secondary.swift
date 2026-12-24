import AppKit
import LanternaCore

extension ControlsController {
    // MARK: Second subtitle and synchronization (what the core remembers for the file)

    /// Reads the second subtitle's delay and position and whether a synchronized copy is in use; the delay of the
    /// first subtitle too, which a synchronization resets.
    func reloadSubtitlePreferences() {
        guard let info, let player else { return }
        player.readSubtitlePreferences(path: info.path) { [weak self] prefs in self?.apply(prefs, path: info.path) }
        let editsAtRead = delayEdits
        player.readFilePreferences(path: info.path) { [weak self] prefs in
            // The file may have changed while the answer was on its way.
            guard let self, self.info?.path == info.path, delayEdits == editsAtRead else { return }
            subtitleDelay = prefs.subDelay ?? 0
        }
    }

    func apply(_ prefs: SubtitlePreferences, path: String) {
        guard info?.path == path else { return }
        secondaryDelay = prefs.secondaryDelay ?? 0
        secondaryPosition = prefs.secondaryPosition
        canUndoSync = prefs.canUndoSync
        refreshGear(force: true)
    }

    /// Forgets the second subtitle's settings and the synchronization of the file that went.
    func resetSubtitlePreferences() {
        secondaryDelay = 0
        secondaryPosition = nil
        canUndoSync = false
        lastSecondarySubtitleTrack = nil
    }

    // MARK: The second track

    /// Selects the second subtitle track (`nil`: off).
    func chooseSecondarySubtitle(_ id: Int64?) {
        guard hasMedia, profile.subtitles, let info, let player else { return }
        lastSecondarySubtitleTrack = nil
        player.selectSecondarySubtitle(id, path: info.path) { [weak self] in self?.refreshGear(force: true) }
    }

    /// "Show the original too": the original of the translation on screen becomes the second track, or goes.
    func toggleOriginalSubtitle(_ original: Int64) {
        guard speech.translationOriginal == original else { return }
        chooseSecondarySubtitle(state.secondarySubtitleTrack == original ? nil : original)
    }

    /// The second track's delay: a step in milliseconds, or back to 0 with `nil`.
    func changeSecondaryDelay(step: Int?) {
        guard hasMedia, profile.subtitles, let info, let player else { return }
        player.changeSecondaryDelay(step: step, path: info.path) { [weak self] prefs in self?.apply(prefs, path: info.path) }
    }

    func changeSecondaryPosition(_ position: UInt8) {
        guard hasMedia, profile.subtitles, let info, let player else { return }
        player.setSecondaryPosition(position, path: info.path) { [weak self] prefs in self?.apply(prefs, path: info.path) }
    }

    // MARK: What the menus show

    /// The second subtitle for the menus and the gear panel.
    var secondaryMenuState: SecondaryMenuState {
        let original = speech.translationOriginal.flatMap { id in
            info?.tracks.contains { $0.kind == .subtitle && $0.id == id } == true ? id : nil
        }
        return SecondaryMenuState(
            current: state.secondarySubtitleTrack, original: original, delay: secondaryDelay, position: secondaryPosition)
    }

    var syncMenuState: SyncMenuState {
        SyncMenuState(enabled: subtitleSync.isAvailable, progress: subtitleSync.progress, undo: canUndoSync)
    }
}
