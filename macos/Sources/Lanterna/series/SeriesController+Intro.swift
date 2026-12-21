import AppKit
import LanternaCore

/// What the window knows about the intro of the series in the open folder. Main thread only.
struct IntroTracking {
    /// The start the user marked and the file it is in, waiting for the end.
    var pending: (path: String, start: Double)?
    /// The folder the rest belongs to.
    var folder: String?
    /// The series has a mark (a search found it or made it).
    var hasMark = false
    /// The run numbers of the marking-and-search of the folder and of the lookup for the open file (0: none).
    var scanRun: UInt64 = 0
    var lookupRun: UInt64 = 0
    /// The load the lookup was started for: an answer for another load is dropped.
    var lookupLoadID: Int?
    /// The file the marking run is in.
    var markedPath: String?
    /// What the marking run found in the other files so far, by path, with the identity of the file as it was searched.
    var results: [String: (identity: String, found: IntroFound?)] = [:]
    /// The intro joined to the skip button of the open file.
    var applied: IntroFound?
    /// The file whose intro was last looked up (its audio track is known only after it loaded).
    var lookedUp: String?
}

extension SeriesController {
    // MARK: What can be done

    /// The open file and its audio track when the sound can be fingerprinted: a local video with a selected audio
    /// track, played here and not being loaded.
    private var introSource: (path: String, audio: IntroAudio)? {
        guard let info = controls.info, controls.hasMedia, controls.profile.series, !info.insta360Preview,
            info.path.hasPrefix("/"), !controls.cast.isActive, controls.state.path == info.path,
            let audio = introAudioTrack(tracks: info.tracks, audioTrack: controls.state.audioTrack)
        else { return nil }
        return (info.path, audio)
    }

    /// What the "Series intro" menu shows.
    var introMenuState: IntroMenuState {
        let source = introSource
        let pending = intro.pending.flatMap { $0.path == source?.path ? $0 : nil }
        return IntroMenuState(
            canMark: source != nil, startAt: pending?.start,
            hasMark: intro.hasMark || intro.scanRun != 0 || intro.pending != nil)
    }

    // MARK: A file

    /// The FFI object: made the first time something is marked or looked up.
    private func introEngine() -> SeriesIntro {
        if let introFFI { return introFFI }
        let created = SeriesIntro(
            ffmpegPath: hooks.introFfmpeg(), dataDir: hooks.introDir(), observer: IntroForward(self))
        introFFI = created
        return created
    }

    /// A new file is open: its intro comes from the series' mark, unless its chapters have one.
    func introFileLoaded(_ info: MediaInfo) {
        let folder = (info.path as NSString).deletingLastPathComponent
        introFFI?.cancelLookup()
        if intro.folder != folder {
            introFFI?.cancel()
            intro = IntroTracking()
            intro.folder = folder
        }
        intro.lookupRun = 0
        intro.applied = nil
        intro.lookedUp = nil
        introLookup()
    }

    /// The playback state changed: a file whose audio track was not selected when it opened is looked up now.
    func introStateChanged() {
        guard let path = controls.info?.path, intro.lookedUp != path else { return }
        introLookup()
    }

    /// Nothing may keep running: the file failed, a TV takes over, the window closes or the app quits.
    func introStop() {
        introFFI?.cancel()
        intro.scanRun = 0
        intro.lookupRun = 0
        intro.lookedUp = nil
    }

    private func introLookup() {
        guard let source = introSource else { return }
        intro.lookedUp = source.path
        if skip.segments().contains(where: { $0.kind == .intro }) { return }
        if let known = intro.results[source.path] {
            // An answer is for the file as it was searched: a file replaced since is searched again.
            if known.identity == introIdentity(path: source.path) {
                if let found = known.found { introApply(found) }
                return
            }
            intro.results[source.path] = nil
        }
        // The marking run reports every file of the folder itself.
        guard intro.scanRun == 0, hooks.introFfmpeg() != nil else { return }
        intro.lookupLoadID = controls.loadID
        intro.lookupRun = introEngine().lookup(path: source.path)
    }

    /// Joins an intro to the skip button of the open file. The chapters win when the file has an intro of its own.
    private func introApply(_ found: IntroFound) {
        guard let info = controls.info, !skip.segments().contains(where: { $0.kind == .intro }) else { return }
        let end = info.duration > 0 ? min(found.end, info.duration) : found.end
        guard end > found.start else { return }
        if skip.addSegment(segment: SkipSegment(kind: .intro, start: found.start, end: end)) {
            intro.applied = found
            ensureTimer()
        }
    }

    // MARK: Marking

    /// ⇧X: the first press marks where the intro starts, the second where it ends.
    func markIntro() {
        if let pending = intro.pending, pending.path == introSource?.path, controls.state.position > pending.start {
            markIntroEnd()
        } else {
            markIntroStart()
        }
    }

    func markIntroStart() {
        guard let source = introSource else { return controls.osd(Strings.text(.introUnavailable), severity: .warning) }
        let start = max(controls.state.position, 0)
        intro.pending = (source.path, start)
        controls.osd(Strings.format(.introStartSet, ["time": TimeFormat.clock(start)]))
    }

    func markIntroEnd() {
        guard let source = introSource, let info = controls.info else {
            return controls.osd(Strings.text(.introUnavailable), severity: .warning)
        }
        guard let pending = intro.pending, pending.path == source.path else {
            return controls.osd(Strings.text(.introNoStart))
        }
        let end = controls.state.position
        let limits = introMarkLimits()
        guard (limits[0]...limits[1]).contains(end - pending.start) else {
            return controls.osd(Strings.text(.introBadRange), severity: .warning)
        }
        guard hooks.introFfmpeg() != nil else { return controls.osd(Strings.text(.speechErrorFfmpeg), severity: .error) }
        introFFI?.cancelLookup()
        intro.pending = nil
        intro.hasMark = false
        intro.results = [:]
        intro.lookupRun = 0
        intro.markedPath = source.path
        controls.osd(Strings.text(.introLearning))
        let run = introEngine().mark(
            path: source.path, start: pending.start, end: end, audioIndex: source.audio.index,
            language: source.audio.language, episodeSeconds: info.duration)
        intro.scanRun = run
        if run == 0 { controls.osd(Strings.text(.introFailed), severity: .error) }
    }

    /// Forgets the mark of the series, the answers kept for it and the intro offered now. A search going on stops.
    func forgetIntro() {
        guard let path = controls.info?.path else { return }
        let folder = (path as NSString).deletingLastPathComponent
        intro.scanRun = 0
        intro.lookupRun = 0
        guard introEngine().forget(folder: folder) else {
            // The mark could not be removed: it stays, and this file is looked up again.
            intro.lookedUp = nil
            introLookup()
            return
        }
        intro = IntroTracking()
        intro.folder = folder
        intro.lookedUp = path
        // The segment came from the mark: the skip ranges are the chapters' alone again.
        rebuildSkip()
        controls.osd(Strings.text(.introCleared))
    }

    // MARK: What the core reports (main thread, through `IntroForward`)

    func introMarked(run: UInt64, found: IntroFound) {
        guard run == intro.scanRun, let marked = intro.markedPath else { return }
        intro.results = [:]
        intro.hasMark = true
        if controls.info?.path == marked {
            // Marking again in the open episode replaces the range on its skip button (a chapter intro stays).
            rebuildSkip()
            intro.applied = nil
            introApply(found)
        }
        controls.osd(Strings.text(.introSearching))
    }

    func introMarkFailed(run: UInt64, failure: IntroFailure) {
        guard run == intro.scanRun else { return }
        intro.scanRun = 0
        introLookup()
        let key: Key =
            switch failure {
            case .badRange: .introBadRange
            case .tooQuiet: .introTooQuiet
            case .unreadable: .introFailed
            }
        controls.osd(Strings.text(key), severity: .warning)
    }

    func introSearched(run: UInt64, path: String, identity: String, found: IntroFound?) {
        let scanning = run == intro.scanRun, looking = run == intro.lookupRun
        guard scanning || looking else { return }
        if looking {
            // An answer for a file that is not the one that asked for it any more is no answer.
            intro.lookupRun = 0
            guard intro.lookupLoadID == controls.loadID else { return }
            intro.hasMark = true
        } else {
            intro.results[path] = (identity, found)
        }
        // The file at that path may have been replaced since it was searched.
        guard identity == introIdentity(path: path) else {
            intro.results[path] = nil
            if looking { intro.lookedUp = nil }
            return
        }
        if let found, controls.info?.path == path, intro.applied == nil, introSource?.path == path { introApply(found) }
    }

    func introScanDone(run: UInt64, found: UInt32, total: UInt32) {
        guard run == intro.scanRun else { return }
        intro.scanRun = 0
        // A new or unreadable file may have been outside the run's answers.
        introLookup()
        if total > 0 {
            controls.osd(Strings.format(.introFoundIn, ["found": "\(found)", "total": "\(total)"]))
        } else {
            controls.osd(Strings.text(.introMarked))
        }
    }

    func introNoMark(run: UInt64) {
        if run == intro.lookupRun { intro.lookupRun = 0 }
    }
}

/// What the core's threads hold: it does not keep the series controller alive, and nothing of it is touched
/// before the hop to the main thread.
final class IntroForward: IntroObserver, @unchecked Sendable {
    weak var target: SeriesController?
    init(_ target: SeriesController) { self.target = target }

    func marked(run: UInt64, found: IntroFound) {
        DispatchQueue.main.async { [weak target] in target?.introMarked(run: run, found: found) }
    }
    func markFailed(run: UInt64, failure: IntroFailure) {
        DispatchQueue.main.async { [weak target] in target?.introMarkFailed(run: run, failure: failure) }
    }
    func searched(run: UInt64, path: String, identity: String, found: IntroFound?) {
        DispatchQueue.main.async { [weak target] in
            target?.introSearched(run: run, path: path, identity: identity, found: found)
        }
    }
    func scanDone(run: UInt64, found: UInt32, total: UInt32) {
        DispatchQueue.main.async { [weak target] in target?.introScanDone(run: run, found: found, total: total) }
    }
    func noMark(run: UInt64) {
        DispatchQueue.main.async { [weak target] in target?.introNoMark(run: run) }
    }
}
