import AppKit
import LanternaCore

/// The things the series features ask of the app. The live ones talk to the player and the settings; the tests
/// replace them, so that no file plays and nothing sleeps.
struct SeriesHooks {
    var now: () -> UInt64
    /// A monotonic reading in seconds, for the countdown's fill.
    var monotonic: () -> Double
    var settings: () -> Settings?
    var saveSettings: (Settings) -> Void
    var playlist: () -> (paths: [String], index: Int)?
    /// Seeks in the file loaded as this load; nothing happens if another file is open by then.
    var seek: (Double, Int?) -> Void
    var pause: () -> Void
    /// Asks the player for this fraction of the user's volume (1: the user's volume).
    var setFadeGain: (Double) -> Void
    /// Plays the file after the one loaded as this load, unless another file is open by then.
    var stepToNextFile: (Int?) -> Void
    /// The files of the playlist were chosen together: they play one after another.
    var playsSelection: () -> Bool = { false }
    /// A modal question about the open file waits for its answer.
    var questionOpen: () -> Bool = { false }
    /// A batch of file conversions runs or is about to: a shutdown waits for it.
    var converting: () -> Bool = { false }
    /// "Then close Lanterna": the app quits.
    var quit: () -> Void
    /// The settings and the resume position are saved, as at quit: the computer is about to suspend or shut down.
    var saveBeforePower: () -> Void = {}
    /// The `ffmpeg` that reads the audio for the intro, and where its marks are kept (`nil`: the app's data folder).
    var introFfmpeg: () -> String? = { FfmpegLocator.find() }
    var introDir: () -> String? = { nil }
    /// Shows the "going to sleep" dialog; `answer` gets 0 for Cancel, 1 for "Do it now", `nil` when it closed otherwise.
    var presentCountdown: (_ text: String, _ answer: @escaping (Int?) -> Void) -> CountdownDialog
}

/// The open "going to sleep" dialog.
protocol CountdownDialog: AnyObject {
    func update(_ text: String)
    /// Closes it from the app (the time is up).
    func close()
}

/// The window's series features. The rules, the state and the order of things are the core's `SeriesSession`; this
/// tells it what happens and what the window knows (`facts`), keeps the clock, draws the two buttons, shows the
/// dialog and carries out the effects it returns.
final class SeriesController {
    unowned let controls: ControlsController
    var hooks: SeriesHooks!
    var power: Power = SystemPower()
    let session: SeriesSession
    /// The question before suspend or shut down while it is open.
    var openQuestion: PowerQuestion?
    /// Runs the system's sleep or shutdown request away from the main thread.
    var offMain: (@escaping () -> Void) -> Void = { DispatchQueue.global(qos: .userInitiated).async(execute: $0) }

    private var timer: Timer?
    /// Held while a suspend or shutdown is on its way.
    private var powerAwake: NSObjectProtocol?
    private let tickInterval: TimeInterval = 0.25
    var introAttached = false

    /// The dialog of one power question, and how it ended.
    final class PowerQuestion {
        let id: UInt64
        var dialog: CountdownDialog?
        /// The app closed it at the deadline.
        var withdrawn = false
        var answered = false
        init(id: UInt64) { self.id = id }
    }

    init(controls: ControlsController) {
        self.controls = controls
        let forward = IntroReportsForward()
        session = SeriesSession(observer: forward)
        hooks = .live(controls: controls)
        forward.target = self
        controls.view.skipPrompt.onPress = { [weak self] in self?.skipNow() }
        controls.view.nextPrompt.onPress = { [weak self] in self?.nextPlayNow() }
    }

    deinit { timer?.invalidate() }

    var isTicking: Bool { timer != nil }

    var isHoldingAwake: Bool { powerAwake != nil }

    /// An idle Mac must not sleep while a suspend or shutdown is on its way: the question would be found past its
    /// time, and the shutdown that waits would never happen.
    func holdAwake() {
        let pending = session.powerPending()
        if pending, powerAwake == nil {
            powerAwake = ProcessInfo.processInfo.beginActivity(options: [.idleSystemSleepDisabled, .userInitiated], reason: "Sleep timer")
        } else if !pending, let held = powerAwake {
            ProcessInfo.processInfo.endActivity(held)
            powerAwake = nil
        }
    }

    /// What the skip button shows.
    var skipShown: SkipShown { session.skipShown() }

    // MARK: Settings

    var skipMode: SkipMode { hooks.settings()?.skipIntro ?? .ask }
    var autoNextEnabled: Bool { hooks.settings()?.autoNextEpisode ?? true }
    var sleepAction: SleepAction { hooks.settings()?.sleepAction ?? .pause }

    // MARK: Facts and calls

    var overlayOpen: Bool { controls.settingsOpen || controls.gearOpen }

    /// Whether the current file is the last one a step forward can reach.
    var isLastFile: Bool {
        guard let folder = controls.folder else { return true }
        return !canStepInFolder(index: UInt32(folder.index), count: UInt32(folder.count), forward: true, repeat: .off)
    }

    /// What the window knows now. The playback state is the player's, also while a TV plays.
    func facts() -> SeriesFacts {
        let state = controls.localState
        return SeriesFacts(
            nowMs: hooks.now(), position: state.position, paused: state.paused, eofReached: state.eofReached,
            passthrough: controls.passthroughActive, hasMedia: controls.hasMedia, loading: controls.player?.loadingOrStepping ?? false,
            seriesProfile: controls.profile.series, pip: controls.window.isPip, casting: controls.cast.isActive,
            overlayOpen: overlayOpen, questionOpen: hooks.questionOpen(), isLast: isLastFile,
            canStep: controls.canStep(forward: true), selection: hooks.playsSelection(), repeat: controls.repeatMode,
            abLoop: controls.abLoop != .off, skipMode: skipMode, autoNext: autoNextEnabled, sleepAction: sleepAction,
            converting: hooks.converting())
    }

    /// Calls the session with the facts, then carries out what it returns (the session is not borrowed by then, so
    /// an effect may call it again) and starts the clock if something needs it. The session words its notices from
    /// the texts the Rust side holds.
    func call(_ body: (SeriesSession, SeriesFacts) -> [SeriesEffect]) {
        Strings.handOverTexts()
        carryOut(body(session, facts()))
        ensureTimer()
    }

    /// The row text of the next file when it is the following episode of the current one.
    func followingEpisode() -> String? {
        guard controls.info != nil, controls.profile.series, let list = hooks.playlist(),
            list.paths.indices.contains(list.index), list.paths.indices.contains(list.index + 1),
            episodeFollows(current: list.paths[list.index], next: list.paths[list.index + 1])
        else { return nil }
        return episodeLabel(path: list.paths[list.index + 1])
    }

    // MARK: A file

    /// A new file is open: its skippable chapters, the next-episode trigger, the following episode and its intro.
    func fileLoaded(_ info: MediaInfo) {
        guard let load = controls.loadID, let file = introInput else { return }
        attachIntro()
        let following = followingEpisode()
        call { session, facts in
            var facts = facts
            facts.seriesProfile = info.profile.series
            return session.loaded(load: Int64(load), chapters: info.chapters, file: file, following: following, facts: facts)
        }
    }

    /// The same recording loaded again as its preview: nothing of the file changes.
    func previewLoaded() {
        guard let load = controls.loadID else { return }
        session.previewLoaded(load: Int64(load))
    }

    /// There is no file any more (it could not be played).
    func mediaFailed() { call { session, _ in session.closed() } }

    /// Another file was asked for, or the request ended without one: whoever did it is awake.
    func fileRequested() { call { session, _ in session.fileRequested() } }

    /// A TV plays now.
    func castStarted() { call { session, _ in session.castStarted() } }

    /// The playlist changed (a file opened, shuffle, repeat): is the next file the following episode of this one?
    func playlistChanged() {
        let following = followingEpisode()
        call { $0.playlistChanged(following: following, facts: $1) }
    }

    /// The settings the buttons depend on changed (mode, automatic next episode, repeat, A-B loop).
    func settingsChanged() { call { $0.settingsChanged(facts: $1) } }

    /// The pause or the end of the file changed: the countdown follows the pause, the buttons go at the end.
    func stateChanged() { call { $0.stateChanged(facts: $1) } }

    // MARK: The clock

    /// Starts the clock when something needs it: a skippable chapter, an armed next-episode button, a visible
    /// button or the sleep timer. It stops by itself when nothing is left to do.
    func ensureTimer() {
        guard timer == nil, session.needsClock(facts: facts()) else { return }
        let created = Timer(timeInterval: tickInterval, repeats: true) { [weak self] _ in self?.tick() }
        RunLoop.main.add(created, forMode: .common)
        timer = created
    }

    /// One beat of the clock.
    func tick() {
        Strings.handOverTexts()
        carryOut(session.tick(facts: facts()))
        // The gear panel lists the minutes left.
        controls.refreshGear()
        if !session.needsClock(facts: facts()) {
            timer?.invalidate()
            timer = nil
        }
    }

    /// A panel opened or closed, the window turned compact or a TV took over: the buttons hide and the countdowns
    /// hold while a panel is open.
    func overlayChanged() {
        controls.view.setPromptsAvailable(!overlayOpen)
        if controls.cast.isActive { castStarted() }
        tickNow()
    }

    /// Another file is on its way, or no longer: the buttons hide and the countdowns hold in between.
    func loadingChanged() { tickNow() }

    /// Decides about the buttons at once instead of at the next beat of the clock.
    private func tickNow() {
        if controls.hasMedia, timer != nil || session.needsClock(facts: facts()) {
            tick()
            ensureTimer()
        }
    }

    func announce(_ text: String) { Announcer.say(text, from: controls.view) }
}

/// What the core's threads hold: it does not keep the series controller alive, and nothing of it is touched
/// before the hop to the main thread.
final class IntroReportsForward: SeriesObserver, @unchecked Sendable {
    weak var target: SeriesController?

    func reportsWaiting() {
        DispatchQueue.main.async { [weak target] in target?.introReports() }
    }
}

extension SeriesHooks {
    /// The hooks of the running app.
    static func live(controls: ControlsController) -> SeriesHooks {
        let epoch = ProcessInfo.processInfo.systemUptime
        return SeriesHooks(
            now: { UInt64(max(ProcessInfo.processInfo.systemUptime - epoch, 0) * 1000) },
            monotonic: { ProcessInfo.processInfo.systemUptime },
            settings: { [weak controls] in controls?.player?.settings },
            saveSettings: { [weak controls] in controls?.player?.updateSettings($0) },
            playlist: { [weak controls] in controls?.player?.playlist() },
            seek: { [weak controls] target, load in
                guard let controls, let player = controls.player, controls.loadID == load, let path = controls.info?.path else { return }
                player.onUserSeek?()
                player.run("skip chapter") { core in
                    // The file can still change between this call and the command running.
                    guard core.state().path == path else { return }
                    try core.seekAbsolute(secs: target)
                }
            },
            pause: { [weak controls] in controls?.player?.pause() },
            // The local player only: a TV that is cast to keeps its own volume.
            setFadeGain: { [weak controls] gain in
                controls?.player?.runKeyed("sleep fade") { try $0.setFadeGain(gain: gain) }
            },
            stepToNextFile: { [weak controls] load in controls?.stepFile(forward: true, play: true, expecting: load) },
            playsSelection: { [weak controls] in controls?.player?.player?.playsSelection() ?? false },
            questionOpen: { [weak controls] in controls?.speech.asks ?? false },
            converting: { [weak controls] in controls?.createdConvert?.batchBusy ?? false },
            quit: { NSApp.terminate(nil) },
            saveBeforePower: { [weak controls] in controls?.onPowerDown?() },
            presentCountdown: { [weak controls] text, answer in
                SheetCountdown(window: controls?.window, text: text, answer: answer)
            })
    }
}
