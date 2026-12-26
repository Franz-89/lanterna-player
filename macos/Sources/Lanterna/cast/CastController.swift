import AppKit
import LanternaCore

/// TV casting on the window side: the list of TVs, starting and stopping, and the cast mode in which the window
/// is a remote control. The cast mode lives in the core (`CastCoordinator`); this class turns its reports into what
/// the window shows and the window's commands into calls on it. Main thread only, except the observer methods the core
/// calls from its workers.
final class CastController: NSObject, CastObserver, @unchecked Sendable {
    /// First search after the start of the application.
    static let firstSearchDelay: TimeInterval = 3
    /// Searches while not casting.
    static let searchEvery: TimeInterval = 5 * 60
    /// Opening the cast button's list searches again when the last search is older than this.
    static let buttonSearchAge: TimeInterval = 10
    /// Same for the menus.
    static let menuSearchAge: TimeInterval = 60
    /// A track change casts again after this quiet time (several quick changes make one load).
    static let recastDebounce: TimeInterval = 0.4

    private unowned let controls: ControlsController
    private var coordinator: CastCoordinator?
    /// The last report of the core: the list, the search and the running cast.
    private(set) var snapshot = CastSnapshot(devices: [], searching: false, session: nil, seq: 0)
    /// The newest `seq` seen in a snapshot or a leave: anything numbered below it is stale.
    private var lastSeq: UInt64 = 0
    /// Keep the look of ASS subtitles by burning them in (a menu choice, kept for the session).
    private(set) var keepSubStyle = false
    private var lastSearch: Date?
    private var searchTimer: Timer?
    private var recastTimer: Timer?
    private var sleepActivity: NSObjectProtocol?
    /// Reports that the list or the cast mode changed, so the bar and the status line are redrawn.
    var onChange: (() -> Void)?

    init(controls: ControlsController) {
        self.controls = controls
        super.init()
    }

    var session: CastSessionInfo? { snapshot.session }
    var isActive: Bool { session != nil }
    var devices: [CastDeviceItem] { snapshot.devices }

    /// The cast button is shown: a TV is known and a file is loaded.
    var isAvailable: Bool { controls.hasMedia && !snapshot.devices.isEmpty }

    var menuState: CastMenuState { CastMenuState(devices: snapshot.devices, casting: isActive, searching: snapshot.searching, neverSearched: lastSearch == nil) }

    // MARK: Search

    /// Makes the core and, when a TV was found before, starts looking for the TVs after a short delay and then
    /// every few minutes. Without a remembered TV nothing touches the network until the user does something for
    /// casting (the Cast menu or button): the first search is what makes macOS ask for permission to use the
    /// local network, and it should come from something the user did. The periodic search starts with it.
    func connect(rememberedTvs: [KnownTv]) {
        coordinator = CastCoordinator(observer: self, ffmpegPath: FfmpegLocator.find())
        guard !rememberedTvs.isEmpty else { return }
        searchTimer = Timer.scheduledTimer(withTimeInterval: Self.firstSearchDelay, repeats: false) { [weak self] _ in
            self?.searchTimerFired()
        }
    }

    private func searchTimerFired() {
        searchPeriodically()
        if controls.castAutoSearch, !isActive { search() }
    }

    private func searchPeriodically() {
        searchTimer = Timer.scheduledTimer(withTimeInterval: Self.searchEvery, repeats: true) { [weak self] _ in
            guard let self, controls.castAutoSearch, !isActive else { return }
            search()
        }
    }

    func search() {
        guard let coordinator else { return }
        let known = controls.rememberedTvs
        if coordinator.search(known: known) { lastSearch = Date() }
        if searchTimer == nil { searchPeriodically() }
    }

    /// Whether a search may run without the user asking for casting: the setting allows it, and one ran already or a
    /// TV is remembered, so macOS has asked about the local network.
    var maySearchUnasked: Bool { controls.castAutoSearch && (lastSearch != nil || !controls.rememberedTvs.isEmpty) }

    /// The setting that lets Lanterna look for TVs by itself changed: turned on, it looks at once.
    func autoSearchChanged() {
        if controls.castAutoSearch, !isActive { search() }
    }

    var searchesPeriodically: Bool { searchTimer?.isValid == true && (searchTimer?.timeInterval ?? 0) > 0 }

    /// The list is about to open: search again unless the last search is recent.
    func searchBeforeMenu(fromButton: Bool) {
        guard !isActive else { return }
        let age = fromButton ? Self.buttonSearchAge : Self.menuSearchAge
        if lastSearch.map({ Date().timeIntervalSince($0) >= age }) ?? true { search() }
    }

    // MARK: Observer (core worker threads)

    func onSnapshot(snapshot: CastSnapshot) {
        DispatchQueue.main.async { [self] in accept(snapshot) }
    }

    /// Snapshots are also taken on the main thread, so one can arrive after a newer one: it is dropped.
    func accept(_ new: CastSnapshot) {
        guard new.seq > lastSeq else { return }
        lastSeq = new.seq
        snapshot = new
        onChange?()
    }

    func onNotice(notice: CastNotice) {
        DispatchQueue.main.async { [self] in show(notice) }
    }

    func onLeft(left: CastLeft) {
        DispatchQueue.main.async { [self] in finish(left) }
    }

    /// The TV is silent: the file opened in place of the cast one plays.
    func onPlayNewFile() {
        DispatchQueue.main.async { [self] in
            controls.castPlayer?.run("play after casting") { try $0.setPaused(paused: false) }
        }
    }

    func onKnownTvs(tvs: [KnownTv]) {
        DispatchQueue.main.async { [self] in controls.rememberTvs(tvs) }
    }

    private func show(_ notice: CastNotice) {
        let shown = CastModel.notice(notice)
        controls.osd(shown.text, severity: shown.severity, hold: shown.hold)
    }

    /// The cast mode ended: the local playback goes on as told, and the notice, if any, is shown.
    private func finish(_ left: CastLeft) {
        if left.seq > lastSeq {
            lastSeq = left.seq
            snapshot.session = nil
        }
        recastTimer?.invalidate()
        if let activity = sleepActivity {
            ProcessInfo.processInfo.endActivity(activity)
            sleepActivity = nil
        }
        controls.createdConvert?.playbackChanged()
        let paused = left.paused
        // The file is at the position of the TV already.
        controls.castPlayer?.run("resume after casting") { try $0.setPaused(paused: paused) }
        if left.notice == .ended, goesOn() {
            onChange?()
            return
        }
        if let notice = left.notice {
            let shown = CastModel.notice(notice)
            controls.osd(shown.text, severity: shown.severity, hold: max(shown.hold ?? shown.severity.hold, Theme.osdHoldLong))
        }
        onChange?()
    }

    /// The file ended on the TV and another one of its selection follows there: it is on its way, and `nextLoaded`
    /// casts it.
    func goesOn() -> Bool {
        guard controls.hasMedia, let coordinator, controls.series.tvEnded(), coordinator.nextFileFollows() else { return false }
        controls.stepFile(forward: true, play: true, expecting: controls.loadID)
        return true
    }

    /// The file that has just loaded goes to the TV when it follows the one that ended there.
    func nextLoaded() {
        guard let tv = coordinator?.tvForNext() else { return }
        start(deviceId: tv)
        coordinator?.nextFileDone()
    }

    // MARK: Starting and stopping

    func start(deviceId: UInt64) {
        guard !isActive, controls.hasMedia, let coordinator, let info = controls.info, let player = controls.castPlayer?.player else { return }
        if controls.leaveEditor(for: { [weak self] in self?.start(deviceId: deviceId) }) { return }
        // A file that has just loaded for the TV is told before its own state, so that one is read from the player.
        let local = coordinator.tvForNext() == nil ? controls.localState : player.state()
        let title = controls.castTitle
        let request = CastRequest(
            deviceId: deviceId, path: info.path, title: title, position: local.position, duration: local.duration,
            volume: min(max(local.volume, 0), 100), paused: local.paused, quality: controls.castQuality,
            audioTrack: local.audioTrack, subTrack: local.subtitleTrack, keepSubStyle: keepSubStyle)
        guard coordinator.start(player: player, request: request) else { return }
        // Casting and the synchronization compete for the same disk and ffmpeg: the run stops, and does not come back.
        controls.stopSubtitleSync()
        controls.series.castStarted()
        // The mode is on from here on, before the core's own report arrives.
        accept(coordinator.snapshot())
        // The picture stays where it is while the TV plays; the file is not unloaded.
        controls.castPlayer?.run("pause for casting") { try $0.setPaused(paused: true) }
        sleepActivity = ProcessInfo.processInfo.beginActivity(
            options: [.idleSystemSleepDisabled, .userInitiated], reason: "Casting to a TV")
        controls.createdConvert?.playbackChanged()
        onChange?()
        controls.showControlsForCast()
    }

    /// The user asks to stop: the TV is stopped on a worker and playback resumes here from where it was.
    func stop() {
        coordinator?.stop()
    }

    /// Another file is being opened, or that is over. From any thread.
    func openingChanged(_ opening: Bool) { coordinator?.setOpening(opening: opening) }

    /// A file finished loading: if it is not the one being cast, the TV stops and the new file plays here.
    func fileLoaded(path: String) {
        guard isActive, let coordinator else { return }
        coordinator.fileLoaded(path: path)
        // The mode is over from here on, before the core's own report arrives.
        accept(coordinator.snapshot())
    }

    /// Volume, mute and jumps do something: always here, on a TV only while it is connected.
    var commandsWork: Bool { session?.takesCommands ?? true }

    /// Closing the application: the TV is stopped before the process goes, within a few seconds.
    func shutdown() {
        searchTimer?.invalidate()
        recastTimer?.invalidate()
        coordinator?.shutdown()
        snapshot.session = nil
    }

    // MARK: Commands (the window's transport acts on the TV while casting)

    func togglePause() { coordinator?.togglePause() }
    func play() { coordinator?.play() }
    func pause() { coordinator?.pause() }
    func seek(to seconds: Double) { coordinator?.seek(secs: seconds) }
    func seekRelative(_ seconds: Double) { coordinator?.seekBy(secs: seconds) }
    func setVolume(_ volume: Double) { coordinator?.setVolume(volume: volume) }
    func setMuted(_ muted: Bool) {
        guard let session, session.muted != muted else { return }
        coordinator?.toggleMute()
    }

    /// The audio or subtitle track changed: the TV plays the file again from where it is, with the new choice.
    func tracksChanged() {
        guard isActive, !(session?.leaving ?? false) else { return }
        // Restarting the timer on every change: the load happens once, with the latest choices.
        recastTimer?.invalidate()
        recastTimer = Timer.scheduledTimer(withTimeInterval: Self.recastDebounce, repeats: false) { [weak self] _ in
            guard let self else { return }
            let local = controls.localState
            coordinator?.recast(audioTrack: local.audioTrack, subTrack: local.subtitleTrack, keepSubStyle: keepSubStyle)
        }
    }

    /// The choice is kept for the session; while casting the TV plays again from where it is.
    func toggleKeepSubStyle() {
        keepSubStyle.toggle()
        tracksChanged()
    }

    /// The entry that keeps the look of ASS subtitles: shown when the selected track is ASS/SSA and a TV is
    /// being cast to (or could be).
    func subStyleState(info: MediaInfo?, subtitleTrack: Int64?) -> SubStyleMenuState {
        let ass = subtitleTrack.map { id in
            info?.tracks.contains { $0.kind == .subtitle && $0.id == id && ["ass", "ssa"].contains($0.codec?.lowercased() ?? "") } ?? false
        } ?? false
        return SubStyleMenuState(
            shown: ass && (isActive || isAvailable), on: keepSubStyle, noEncoder: coordinator?.encodersKnownMissing() ?? false)
    }

    // MARK: The list from the bar's button

    func showMenu(from anchor: NSView) {
        searchBeforeMenu(fromButton: true)
        let menu = NSMenu()
        menu.autoenablesItems = false
        for entry in MenuModel.cast(menuState) {
            switch entry {
            case .separator: menu.addItem(.separator())
            case .item(let action, _, _, _, _, _, let enabled):
                let item = NSMenuItem(title: entry.shownTitle, action: #selector(pick(_:)), keyEquivalent: "")
                item.target = self
                item.isEnabled = enabled
                item.representedObject = CastPick(action: action)
                menu.addItem(item)
            case .submenu: break
            }
        }
        // Opens above the button so the bar stays in view.
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: anchor.bounds.maxY + menu.size.height + 6), in: anchor)
    }

    private final class CastPick: NSObject {
        let action: MenuAction
        init(action: MenuAction) { self.action = action }
    }

    @objc private func pick(_ sender: NSMenuItem) {
        guard let action = (sender.representedObject as? CastPick)?.action else { return }
        run(action)
    }

    /// The cast entries of the menus (the list and the bar's button share them).
    func run(_ action: MenuAction) {
        switch action {
        case .castTo(let id): start(deviceId: id)
        case .castStop: stop()
        case .castSearch: search()
        case .toggleKeepSubStyle: toggleKeepSubStyle()
        default: break
        }
    }
}
