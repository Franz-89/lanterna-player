import AppKit
import LanternaCore

/// What the skip button shows.
enum SkipShown: Equatable {
    case hidden
    /// The button for a chapter of this kind.
    case offer(ChapterKind)
    /// The message and the undo button after an automatic skip.
    case undo(ChapterKind)
}

/// The things the series features ask of the app. The live ones talk to the player and the settings; the tests
/// replace them, so that no file plays and nothing sleeps.
struct SeriesHooks {
    var now: () -> UInt64
    /// A monotonic reading in seconds, for the countdown's fill.
    var monotonic: () -> Double
    var settings: () -> Settings?
    var saveSettings: (Settings) -> Void
    var playlist: () -> (paths: [String], index: Int)?
    /// Seeks to `target` seconds if the file at `path` is still the one playing.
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
    /// "Then close Lanterna": the app quits.
    var quit: () -> Void
    /// Shows the "going to sleep" dialog; `answer` gets 0 for Cancel, 1 for "Do it now", `nil` when it closed otherwise.
    /// The `ffmpeg` that reads the audio for the intro, and where its marks are kept (`nil`: the app's data folder).
    var introFfmpeg: () -> String? = { FfmpegLocator.find() }
    var introDir: () -> String? = { nil }
    var presentCountdown: (_ text: String, _ answer: @escaping (Int?) -> Void) -> CountdownDialog
}

/// The open "going to sleep" dialog.
protocol CountdownDialog: AnyObject {
    func update(_ text: String)
    /// Closes it from the app (the time is up).
    func close()
}

/// Follows an open file through skippable chapters, the end of the episode and the sleep timer; owns the two
/// buttons' state. The rules are the core's (`SkipTracker`, `NextEpisode`, `SleepTimer`); this keeps the clock,
/// shows the buttons and carries out the actions.
final class SeriesController {
    unowned let controls: ControlsController
    var hooks: SeriesHooks!
    var power: Power = SystemPower()

    var skip = SkipTracker(segments: [], mode: .ask)
    var next = NextEpisode(trigger: nil)
    let sleepTimer = SleepTimer()

    var skipShown = SkipShown.hidden
    var skipMessage: String?
    /// What an automatic skip skipped, for the undo message.
    var autoKind: ChapterKind?
    /// The following episode of the open file, when the next file of the playlist is one.
    var nextLabel: String?
    var nextShown = false
    var nextCounting = false
    /// The sleep timer's fade is on: the player holds the user's volume and the fade's factor.
    var fading = false
    var countdown: PowerCountdown?
    /// The sleep timer ran out: playback is being paused, which takes a moment, and nothing else may start a file.
    var sleepStopped = false
    /// The file ended while a question was open: the next one waits for the answer.
    var heldEnd: HeldEnd?
    /// The intro of the series: what is known of it, and the core's object that marks and searches (made on first use).
    var intro = IntroTracking()
    var introFFI: SeriesIntro?
    /// Runs the system's sleep or shutdown request away from the main thread.
    var offMain: (@escaping () -> Void) -> Void = { DispatchQueue.global(qos: .userInitiated).async(execute: $0) }

    private var timer: Timer?
    private let tickInterval: TimeInterval = 0.25

    struct PowerCountdown {
        var action: SleepAction
        var deadlineMs: UInt64
        var expired = false
        var shownSecs: UInt32
        var dialog: CountdownDialog?
    }

    init(controls: ControlsController) {
        self.controls = controls
        hooks = .live(controls: controls)
        controls.view.skipPrompt.onPress = { [weak self] in self?.skipNow() }
        controls.view.nextPrompt.onPress = { [weak self] in self?.nextPlayNow() }
    }

    deinit { timer?.invalidate() }

    var isTicking: Bool { timer != nil }

    // MARK: Settings

    var skipMode: SkipMode { hooks.settings()?.skipIntro ?? .ask }
    var autoNextEnabled: Bool { hooks.settings()?.autoNextEpisode ?? true }
    var sleepAction: SleepAction { hooks.settings()?.sleepAction ?? .pause }

    // MARK: A file

    /// A new file is open: its skippable chapters, the next-episode trigger and the following episode.
    func fileLoaded(_ info: MediaInfo) {
        let allowsSeries = info.profile.series
        let segments = allowsSeries ? skipSegments(chapters: info.chapters, duration: info.duration) : []
        let trigger = allowsSeries ? nextEpisodeTrigger(segments: segments, duration: info.duration) : nil
        skip = SkipTracker(segments: segments, mode: skipMode)
        next = NextEpisode(trigger: trigger)
        nextCounting = false
        autoKind = nil
        sleepStopped = false
        heldEnd = nil
        cancelCountdown()
        hidePrompts()
        playlistChanged()
        if allowsSeries { introFileLoaded(info) } else { introStop() }
    }

    /// Builds the skip ranges again from the chapters alone (the intro found by sound is gone).
    func rebuildSkip() {
        guard let info = controls.info else { return }
        let segments = controls.profile.series ? skipSegments(chapters: info.chapters, duration: info.duration) : []
        skip = SkipTracker(segments: segments, mode: skipMode)
        autoKind = nil
        hidePrompts()
        ensureTimer()
    }

    /// There is no file any more (it could not be played).
    func mediaFailed() {
        introStop()
        heldEnd = nil
        skip = SkipTracker(segments: [], mode: skipMode)
        next = NextEpisode(trigger: nil)
        nextLabel = nil
        nextCounting = false
        autoKind = nil
        hidePrompts()
        cancelCountdown()
        restoreVolume()
        ensureTimer()
    }

    /// The playlist changed (a file opened, shuffle, repeat): is the next file the following episode of this one?
    func playlistChanged() {
        let following = followingEpisode()
        next.setCandidate(candidate: following != nil)
        nextLabel = following
        if nextShown {
            if promptsAllowed {
                let now = hooks.now()
                if !tickNext(now) { tickSkip(now) }
            } else {
                hidePrompts()
            }
        }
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

    /// Whether the current file is the last one a step forward can reach.
    var isLastFile: Bool {
        guard let folder = controls.folder else { return true }
        return !canStepInFolder(index: UInt32(folder.index), count: UInt32(folder.count), forward: true, repeat: .off)
    }

    // MARK: The clock

    private var needsTimer: Bool {
        let skipping = skipMode != .never && !skip.isEmpty()
        let nextArmed = autoNextEnabled && next.hasTrigger() && next.isCandidate() && !next.isCancelled()
        let shown = skipShown != .hidden || nextShown
        return (controls.hasMedia && (skipping || nextArmed || shown)) || sleepTimer.isActive() || countdown != nil
            || fading || heldEnd != nil
    }

    /// Starts the clock when something needs it: a skippable chapter, an armed next-episode button, a visible
    /// button or the sleep timer. It stops by itself when nothing is left to do.
    func ensureTimer() {
        guard timer == nil, needsTimer else { return }
        let created = Timer(timeInterval: tickInterval, repeats: true) { [weak self] _ in self?.tick() }
        RunLoop.main.add(created, forMode: .common)
        timer = created
    }

    /// One beat of the clock: the sleep timer, then the buttons while the video is free of panels.
    func tick() {
        let now = hooks.now()
        tickSleep(now)
        switch tickPlan(sleepHolding: sleepStopped, promptsAllowed: promptsAllowed) {
        case .prompts:
            if !tickNext(now) { tickSkip(now) }
        case .hold:
            // The timer just ran out and its pause is on its way, or the buttons may not show: neither the countdown
            // nor the automatic skip may count or act, and hidden buttons do not use them up.
            skip.hold(nowMs: now)
            next.hold(nowMs: now)
            hidePrompts()
        }
        decideHeldEnd()
        // The gear panel lists the minutes left.
        controls.refreshGear()
        if !needsTimer {
            timer?.invalidate()
            timer = nil
        }
    }

    /// A panel opened or closed: the buttons hide and the countdowns hold while one is open.
    func overlayChanged() {
        controls.view.setPromptsAvailable(!overlayOpen)
        if controls.cast.isActive {
            // The TV plays now: a faded volume goes back and a waiting sleep or shut-down is withdrawn.
            cancelCountdown()
            restoreVolume()
        }
        tickNow()
    }

    /// Another file is on its way, or no longer: the buttons hide and the countdowns hold in between.
    func loadingChanged() { tickNow() }

    /// Decides about the buttons at once instead of at the next beat of the clock.
    private func tickNow() {
        if controls.hasMedia, timer != nil || needsTimer {
            tick()
            ensureTimer()
        }
    }

    /// The settings the buttons depend on changed (mode, automatic next episode, repeat, A-B loop).
    func settingsChanged() {
        skip.setMode(mode: skipMode)
        next.setEnabled(enabled: nextAutoplaySettingsEnabled)
        ensureTimer()
    }

    // MARK: When the buttons may show

    var overlayOpen: Bool { controls.settingsOpen || controls.gearOpen }

    var promptsAllowed: Bool {
        LanternaCore.promptsAllowed(
            facts: PromptFacts(
                hasMedia: controls.hasMedia, loading: controls.player?.loading ?? false, seriesProfile: controls.profile.series, pip: controls.window.isPip,
                casting: controls.cast.isActive, eofReached: controls.state.eofReached, overlayOpen: overlayOpen,
                questionOpen: hooks.questionOpen()))
    }

    /// Removes both buttons.
    func hidePrompts() {
        skipShown = .hidden
        skipMessage = nil
        nextShown = false
        controls.view.clearSkipPrompt()
        controls.view.clearNextPrompt()
        controls.promptFocusLost()
    }

    func announce(_ text: String) { Announcer.say(text, from: controls.view) }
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
            quit: { NSApp.terminate(nil) },
            presentCountdown: { [weak controls] text, answer in
                SheetCountdown(window: controls?.window, text: text, answer: answer)
            })
    }
}

extension SeriesController {
    /// The pause or the end of the file changed: the countdown follows the pause, the buttons go at the end.
    func stateChanged(old: PlaybackState) {
        // The pause the timer asked for arrived, or the user resumed a file that was already paused.
        if controls.state.paused || old.paused { sleepStopped = false }
        if nextShown, promptsAllowed, !sleepStopped { tickNext(hooks.now()) }
        if !promptsAllowed, skipShown != .hidden || nextShown { hidePrompts() }
        introStateChanged()
        ensureTimer()
    }
}
