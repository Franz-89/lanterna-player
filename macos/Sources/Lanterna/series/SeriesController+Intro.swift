import AppKit
import LanternaCore

extension SeriesController {
    /// The open file as the intro search sees it. The audio track is the player's only once the state is of this file.
    var introInput: IntroInput? {
        guard let info = controls.info else { return nil }
        let audio = controls.state.path == info.path ? controls.state.audioTrack : nil
        return IntroInput(
            path: info.path, duration: info.duration, tracks: info.tracks, audioTrack: audio,
            seriesProfile: controls.profile.series, insta360Preview: info.insta360Preview)
    }

    /// What the "Series intro" menu shows.
    var introMenuState: IntroMenuState { session.introMenu(file: introInput, facts: facts()) }

    /// Gives the session what searches and keeps the marks, once, before the first file.
    func attachIntro() {
        guard !introAttached else { return }
        introAttached = true
        session.attachIntro(ffmpegPath: hooks.introFfmpeg(), dataDir: hooks.introDir())
    }

    /// The playback state or the tracks changed: a file whose audio track was not selected when it opened is
    /// looked up now.
    func introStateChanged() {
        guard session.introWanted() else { return }
        session.introStateChanged(file: introInput, facts: facts())
        ensureTimer()
    }

    /// Nothing may keep running: the window closes or the app quits.
    func closeIntro() { session.closeIntro() }

    /// ⇧X: the first press marks where the intro starts, the second where it ends.
    func markIntro() { call { $0.markIntro(file: introInput, position: controls.positionNow, facts: $1) } }

    func markIntroStart() { call { $0.markIntroStart(file: introInput, position: controls.positionNow, facts: $1) } }

    func markIntroEnd() { call { $0.markIntroEnd(file: introInput, position: controls.positionNow, facts: $1) } }

    /// Forgets the mark of the series, the answers kept for it and the intro offered now. A search going on stops.
    func forgetIntro() { call { $0.clearIntro(file: introInput, facts: $1) } }

    /// The search has something to report (main thread): the core takes the reports in order.
    func introReports() { call { $0.introReports(file: introInput, facts: $1) } }
}
