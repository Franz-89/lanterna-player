import AppKit
import LanternaCore

extension ControlsController {
    // MARK: Subtitles toggle

    /// The subtitles button and the C key: switches off the track showing, or brings back the one shown before
    /// (the first when there is none), and says what happened.
    func toggleSubtitles() {
        let tracks = info?.tracks.filter { $0.kind == .subtitle } ?? []
        guard !tracks.isEmpty else { return osd(Strings.noSubtitles) }
        let current = state.subtitleTrack
        if let current { lastSubtitleTrack = current }
        let id = SubtitleToggle.next(ids: tracks.map(\.id), current: current, last: lastSubtitleTrack)
        player?.selectSubtitle(id)
        if let id, let track = tracks.first(where: { $0.id == id }) {
            osd(Strings.subtitleTrack(Strings.trackLabel(title: track.title, lang: track.lang, id: id)))
        } else {
            osd(Strings.subtitlesOff)
        }
    }
}
