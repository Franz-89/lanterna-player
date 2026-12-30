import AppKit
import LanternaCore

extension ControlsController {
    // MARK: Subtitles toggle

    /// The subtitles button and the C key: switches off the tracks showing (both, with a second one), or brings
    /// back the ones shown before (the first track when there is none), and says what happened. A file without tracks
    /// opens the subtitles page of the gear panel when they can be generated.
    func toggleSubtitles() {
        let tracks = info?.tracks.filter { $0.kind == .subtitle } ?? []
        if tracks.isEmpty, !window.isPip, barControls(facts: barModel.facts).contains(where: { $0.control == .subtitles && $0.enabled }) {
            return toggleGear(page: .subtitles, byKeyboard: keyboardActivation)
        }
        guard !tracks.isEmpty, let path = info?.path else { return osd(Strings.noSubtitles) }
        let current = state.subtitleTrack
        let secondary = state.secondarySubtitleTrack
        if let current { lastSubtitleTrack = current }
        let picked = pickToggleSubtitles(
            ids: tracks.map(\.id), currentPrimary: current, currentSecondary: secondary, lastPrimary: lastSubtitleTrack,
            lastSecondary: lastSecondarySubtitleTrack)
        let (first, second) = (picked.primary, picked.secondary)
        if first == nil, second == nil {
            lastSecondarySubtitleTrack = secondary
            if secondary != nil { player?.selectSecondarySubtitle(nil, path: path) {} }
            player?.selectSubtitle(nil)
            return osd(Strings.subtitlesOff)
        }
        lastSecondarySubtitleTrack = nil
        player?.selectSubtitle(first)
        if let second { player?.selectSecondarySubtitle(second, path: path) {} }
        if let first, let track = tracks.first(where: { $0.id == first }) {
            osd(Strings.subtitleTrack(Strings.trackLabel(title: track.title, lang: track.lang, id: first)))
        }
    }
}
