import AppKit
import LanternaCore

/// Connects the player to the controls: turns playback state into what the bar shows, turns clicks into
/// player commands, and decides when the controls appear and disappear.
///
/// Shows on mouse move, key press, pause and end of file; hides after `Theme.hideAfter` without
/// activity while playing (see `AutoHide`). The only timer is a one-shot armed for the moment the
/// decision can next change; nothing runs while the controls are hidden or paused.
final class ControlsController: NSObject {
    let view = ControlsView()
    private unowned let window: PlayerWindow
    private var player: PlayerController?

    /// What the local player reports. While a TV is cast to, the player is paused behind the window.
    private(set) var localState = PlaybackState(
        path: nil, position: 0, duration: 0, paused: false, volume: 100, muted: false, speed: 1,
        audioTrack: nil, subtitleTrack: nil, eofReached: false, buffering: false, buffered: 0)
    /// What the window shows and every command works from: the player's state, or the TV's while casting.
    var state: PlaybackState { CastModel.overlay(localState, session: cast.session) }
    /// TV casting: the list of TVs and the mode in which the window is a remote control.
    private(set) lazy var cast: CastController = {
        let cast = CastController(controls: self)
        cast.onChange = { [weak self] in self?.castChanged() }
        return cast
    }()
    /// Generated and translated subtitles (the core's controller is made when the player is connected).
    private(set) lazy var speech: SpeechUI = {
        let speech = SpeechUI(controls: self)
        speech.onRowsChanged = { [weak self] in self?.settingsPanel?.refreshSpeechRows() }
        speech.onSetupOnline = { [weak self] in self?.showTranslationSetup() }
        return speech
    }()
    private(set) var info: MediaInfo?
    private(set) var folder: (index: Int, count: Int)?
    private(set) var hasMedia = false
    /// The repeat mode (it stays across files, like the player's).
    private(set) var repeatMode = Repeat.off
    /// The A-B repeat of the current file (cleared when another file starts).
    private(set) var abLoop = AbLoop.off
    /// The playlist plays in shuffled order (read back from the core when the playlist changes).
    private(set) var shuffled = false
    /// The picture is cropped to fill the window (a session choice; always off for 360 video).
    private(set) var fillScreen = false
    /// The rotation the user added to the current file, in degrees.
    private(set) var rotation = 0
    /// The picture's shape changed because the user rotated it: the window follows.
    var onRotated: ((MediaInfo) -> Void)?
    /// Delays of the current file in seconds, as the core remembers them.
    private(set) var subtitleDelay = 0.0
    private(set) var audioDelay = 0.0
    /// Bumped when the user changes a delay, so the stored values read after a load do not overwrite it.
    private var delayEdits = 0
    /// An audio file is open: the compact window with the cover, no picture-only features.
    private(set) var isAudio = false
    private var showRemaining = false
    private var menuOpen = false
    /// The settings panel: built the first time it is opened.
    private var settingsPanel: SettingsController?
    /// Reports how far the settings panel is shown, 0 to 1 (the empty state dims with it).
    var onSettingsProgress: ((CGFloat) -> Void)?
    /// Called after the user picked another interface language in the settings (the choice is saved).
    var onLanguageChanged: (() -> Void)?
    /// Called after the user changed a setting in the panel (it is already saved).
    var onSettingChanged: ((SettingsRowID) -> Void)?
    /// The position being dragged to, shown on the bar while the player is still catching up.
    private var scrub: Double?
    /// Where a finished scrub landed, shown until the player gets there or `Theme.seekSettle` passes.
    private var settling: (target: Double, until: Date)?
    private var volumeDragging = false
    private var lastActivity = Date()
    private var idleTimer: Timer?
    private var monitor: Any?
    /// While compact the window floats over other apps, which are the active ones: this makes the pointer
    /// moving over it count, so the bar still appears.
    private var pipTracking: NSTrackingArea?
    private lazy var preview = SeekPreview(tooltip: view.tooltip)
    /// 360 video: looking around, zoom, the compass and the 360 mode.
    private(set) lazy var look = LookController(
        compass: view.compass, player: { [weak self] in self?.player }, hasMedia: { [weak self] in self?.hasMedia ?? false },
        osd: { [weak self] in self?.osd($0) }, contentSize: { [weak self] in self?.window.contentView?.bounds.size ?? .zero },
        link: { [weak self] target, selector in self?.window.contentView?.displayLink(target: target, selector: selector) })
    /// Keeps the subtitles above the bar while it is shown.
    private lazy var subtitleLift = SubtitleLift(
        send: { [weak self] inset, height in
            do {
                try self?.player?.player?.setSubtitleBottomInset(insetPx: inset, windowHeightPx: height)
            } catch {
                Log.error("cannot move the subtitles: \(error)")
            }
        },
        viewMetrics: { [weak self] in (self?.window.contentView?.bounds.height ?? 0, self?.window.backingScaleFactor ?? 1) },
        link: { [weak self] target, selector in self?.window.contentView?.displayLink(target: target, selector: selector) })

    init(window: PlayerWindow) {
        self.window = window
        super.init()
        window.acceptsMouseMovedEvents = true
        look.on360Changed = { [weak window] sphere in window?.setAspectLocked(!sphere) }
        wireBar()
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(pipChanged(_:)), name: PlayerWindow.pipDidChange, object: window)
        for name in [NSWindow.didResizeNotification, NSWindow.didEnterFullScreenNotification, NSWindow.didExitFullScreenNotification] {
            center.addObserver(self, selector: #selector(windowGeometryChanged(_:)), name: name, object: window)
        }
        monitor = NSEvent.addLocalMonitorForEvents(
            matching: [.mouseMoved, .leftMouseDown, .leftMouseDragged, .rightMouseDown, .scrollWheel, .keyDown]
        ) { [weak self] event in MonitorRouting.result(owner: self, event: event) { $0.handle($1) } }
    }

    deinit {
        if let monitor { NSEvent.removeMonitor(monitor) }
        idleTimer?.invalidate()
    }

    /// Starts following the player. State that arrived before the controls existed is picked up here.
    func connect(player: PlayerController) {
        self.player = player
        if let current = player.currentState() { localState = current }
        player.onState = { [weak self] new in self?.stateChanged(new) }
        look.notice = { [weak self] text, severity in self?.osd(text, severity: severity) }
        player.onSlow = { [weak self] in self?.osd(Strings.insta360Slow, severity: .warning) }
        player.cast = cast
        player.speech = speech
        if let ffi = player.player, let settings = player.settings { speech.connect(player: ffi, settings: settings) }
        player.onTracks = { [weak self] tracks in self?.tracksChanged(tracks) }
        cast.connect(rememberedTvs: player.settings?.castKnownTvs ?? [])
        player.onProjection = { [weak self] projection in
            // An audio file has no picture to look around in.
            guard let self, !isAudio else { return }
            look.projectionChanged(projection)
        }
        syncBar()
    }

    // MARK: Player events (main thread)

    /// The same Insta360 recording loads again inside its session: the original gives way to its LRV preview,
    /// or the original comes back after the preview failed (the core then keeps the view, the 360 choice and
    /// the position, and reports the slow playback itself).
    func continuesSession(with loaded: MediaInfo) -> Bool {
        guard let current = info, current.path == loaded.path, loaded.projection.kind == .dualFisheye else { return false }
        return loaded.insta360Preview || current.insta360Preview
    }

    func fileLoaded(_ loaded: MediaInfo) {
        // The same recording now plays as its low-resolution preview: nothing of the session changes.
        if continuesSession(with: loaded) {
            info = loaded
            look.previewReplaced(loaded)
            if loaded.insta360Preview { osd(Strings.insta360Preview, severity: .warning) }
            return
        }
        info = loaded
        speech.loaded(loaded)
        #if DEBUG
        if ProcessInfo.processInfo.environment["LANTERNA_DEBUG_SPEECH"] == "generate" {
            DispatchQueue.main.asyncAfter(deadline: .now() + 3) { [weak self] in self?.speech.toggleGeneration() }
        }
        if ProcessInfo.processInfo.environment["LANTERNA_DEBUG_SPEECH"] == "working" {
            // The translation indicator, without a translation (to see it on screen).
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.setWorking(true) }
        }
        #endif
        // Another file than the one being cast: the TV stops and the new file plays here.
        cast.fileLoaded(path: loaded.path)
        hasMedia = true
        isAudio = loaded.kind == .audio
        abLoop = .off
        rotation = 0
        syncPlaylist()
        subtitleDelay = 0
        audioDelay = 0
        checkRememberedDevice()
        let editsAtLoad = delayEdits
        player?.readFilePreferences(path: loaded.path) { [weak self] prefs in
            guard let self, delayEdits == editsAtLoad else { return }
            self.subtitleDelay = prefs.subDelay ?? 0
            self.audioDelay = prefs.audioDelay ?? 0
            self.rotation = Int(prefs.rotation ?? 0)
        }
        preview.fileChanged(loaded)
        look.fileLoaded(loaded)
        if look.is360 { fillScreen = false }
        scrub = nil
        settling = nil
        let name = URL(fileURLWithPath: loaded.path).lastPathComponent
        let title = loaded.title.flatMap { $0.isEmpty ? nil : $0 } ?? name
        view.topBar.title = title
        view.videoArea.title = title
        view.videoArea.hasMedia = true
        view.audio.title = title
        view.audio.details = isAudio ? Strings.audioDetails(artist: loaded.artist, album: loaded.album) : ""
        view.audio.cover = nil
        applyAudioLayout()
        NSAccessibility.post(element: view, notification: .layoutChanged)
        updateTitleBar()
        if let resume = loaded.resumePosition, resume > 0 { osd(Strings.resume(resume)) }
        if let notice = Insta360Notice.text(for: loaded) { osd(notice, severity: .warning) }
        syncBar()
        activity()
    }

    /// The tracks of the loaded file changed (a generated, translated or loaded subtitle was added): the menus list them.
    func tracksChanged(_ tracks: [Track]) {
        guard info != nil else { return }
        info?.tracks = tracks
        speech.tracksChanged(tracks)
    }

    /// Settings the speech features changed in the core (the measured speed, the accepted notice, the service).
    func applySpeechSettings(_ settings: Settings) {
        player?.updateSettings(settings)
        settingsPanel?.refreshSpeechRows()
    }

    /// The file could not be played: back to a state without media (the empty state shows instead).
    func mediaFailed() {
        hasMedia = false
        isAudio = false
        info = nil
        folder = nil
        abLoop = .off
        rotation = 0
        shuffled = false
        if settingsPanel?.playlistOpen == true { settingsPanel?.close() }
        subtitleDelay = 0
        audioDelay = 0
        scrub = nil
        settling = nil
        view.audio.title = ""
        view.audio.details = ""
        view.audio.cover = nil
        applyAudioLayout()
        view.topBar.title = ""
        view.videoArea.title = ""
        view.videoArea.hasMedia = false
        NSAccessibility.post(element: view, notification: .layoutChanged)
        look.mediaFailed()
        view.setShown(false, animated: false)
        subtitleLift.setShown(false, animated: false)
        fadeTrafficLights(to: 1)
        syncBar()
        reschedule()
    }

    /// The translation indicator shows or hides.
    func setWorking(_ on: Bool) {
        view.setWorking(on)
    }

    /// A message for the pill (`hold` is how long it stays before fading).
    func osd(_ text: String, severity: NoticeSeverity = .info, hold: TimeInterval? = nil, announce: Bool = true) {
        view.showOSD(text, severity: severity, hold: hold)
        if announce { Announcer.say(text, from: view) }
    }

    /// An action failed: the message carries the error icon and stays long enough to be read.
    func showError(_ text: String) {
        osd(text, severity: .error)
        showControls()
    }

    private func stateChanged(_ new: PlaybackState) {
        var new = new
        // While the volume slider is dragged it shows the pointer, not the player.
        if volumeDragging { new.volume = localState.volume }
        let old = localState
        localState = new
        speech.stateChanged()
        // A new file is starting (playlist jump, auto-advance, open): the loop belonged to the old one.
        if abLoop != .off, old.path != new.path { abLoop = .off }
        // The local pause that goes with casting is not the user's: no glyph, and the TV's state rules the bar.
        if hasMedia, old.paused != new.paused, !cast.isActive {
            if !new.eofReached, !isAudio { view.glyph.pop(playing: !new.paused) }
            if new.paused { showControls() } else { lastActivity = Date() }
        }
        if new.eofReached, !old.eofReached, !cast.isActive { showControls() }
        if let settling, abs(new.position - settling.target) < 1 || Date() > settling.until { self.settling = nil }
        syncBar()
        reschedule()
    }

    // MARK: The bar

    private var bar: BottomBarView { view.bottomBar }

    private func syncBar() {
        view.setCastStatus(CastModel.statusText(cast.session))
        bar.apply(BarModel(
            hasMedia: hasMedia,
            position: scrub ?? settling?.target ?? state.position,
            duration: state.duration,
            buffered: state.buffered,
            paused: state.paused,
            volume: state.volume,
            muted: state.muted,
            hasPrevious: canStep(forward: false),
            hasNext: canStep(forward: true),
            subtitlesOn: state.subtitleTrack != nil,
            castAvailable: cast.isAvailable,
            casting: cast.isActive,
            fullscreen: window.styleMask.contains(.fullScreen),
            showRemaining: showRemaining,
            chapters: info?.chapters.map(\.start) ?? [], abLoop: abLoop))
    }

    private func wireBar() {
        bar.onPlayPause = { [weak self] in self?.player?.togglePause() }
        bar.onPrevious = { [weak self] in self?.stepFile(forward: false) }
        bar.onNext = { [weak self] in self?.stepFile(forward: true) }
        bar.onToggleRemaining = { [weak self] in
            guard let self else { return }
            showRemaining.toggle()
            syncBar()
        }
        bar.onMute = { [weak self] in self?.toggleMute() }
        bar.onSubtitles = { [weak self] anchor in self?.showSubtitleMenu(from: anchor) }
        bar.onCast = { [weak self] anchor in self?.showCastMenu(from: anchor) }
        bar.onFullscreen = { [weak self] in self?.window.toggleFullScreen(nil) }
        bar.onRestore = { [weak self] in self?.window.leavePip() }
        bar.onClose = { [weak self] in self?.window.performClose(nil) }

        bar.seek.onBegin = { [weak self] f in self?.scrub(to: f, release: false) }
        bar.seek.onChange = { [weak self] f in self?.scrub(to: f, release: false) }
        bar.seek.onEnd = { [weak self] f in self?.scrub(to: f, release: true) }
        // The seek tooltip follows the pointer over the track and a scrub; it goes when the pointer leaves.
        bar.seek.onHover = { [weak self] f in self?.previewSeek(f) }

        bar.volume.onBegin = { [weak self] f in
            self?.volumeDragging = true
            self?.setVolume(f)
        }
        bar.volume.onChange = { [weak self] f in self?.setVolume(f) }
        bar.volume.onEnd = { [weak self] f in
            self?.setVolume(f)
            self?.volumeDragging = false
            self?.activity()
            // Only the value the drag ends on is spoken, not every step on the way.
            Announcer.say(Strings.volume((f * 100).rounded()), from: self?.view)
        }

        // Assistive technology: increment/decrement and "set value" on the sliders, and the bar waking up
        // when it is reached (see `AutoHide.Situation.assistiveTechnology`).
        bar.seek.onAccessibilityStep = { [weak self] direction in self?.accessibilitySeek(direction) }
        bar.seek.onAccessibilitySet = { [weak self] f in self?.scrub(to: f, release: true) }
        bar.volume.onAccessibilityStep = { [weak self] direction in self?.accessibilityVolume(direction) }
        bar.volume.onAccessibilitySet = { [weak self] f in self?.setVolume(f) }
        bar.onAccessibilityFocus = { [weak self] in self?.activity() }
        view.compass.onAccessibilityFocus = { [weak self] in self?.activity() }
    }

    private func toggleMute() {
        let muted = !state.muted
        localState.muted = muted
        player?.setMuted(muted)
        syncBar()
        osd(muted ? Strings.muted : Strings.unmuted)
    }

    private func setVolume(_ fraction: Double) {
        let volume = (fraction * 100).rounded()
        localState.volume = volume
        player?.setVolume(volume)
        syncBar()
        osd(Strings.volume(volume), announce: !volumeDragging)
    }

    /// VoiceOver's increment/decrement on the seek bar: the same step as the arrow keys.
    private func accessibilitySeek(_ direction: Int) {
        let step = Double(player?.settings?.seekStepSecs ?? 5) * Double(direction)
        player?.seekRelative(step)
        osd(Strings.seekOffset(step))
        activity()
    }

    /// VoiceOver's increment/decrement on the volume slider: the volume step of the settings.
    private func accessibilityVolume(_ direction: Int) {
        let step = Double(player?.settings?.volumeStep ?? 5) * Double(direction)
        setVolume(min(max(state.volume + step, 0), 100) / 100)
        activity()
    }

    private func previewSeek(_ fraction: Double?) {
        guard let fraction, view.isShown else { return preview.hide() }
        let anchor = view.seekAnchor(fraction: fraction)
        preview.hover(fraction: fraction, anchorX: anchor.x, barTop: anchor.barTop, containerWidth: view.contentWidth)
    }

    /// Click or drag on the seek bar: keyframe seeks while dragging (fast), an exact one on release.
    private func scrub(to fraction: Double, release: Bool) {
        let duration = state.duration
        guard duration > 0 else { return }
        let target = fraction * duration
        player?.seek(to: target, precision: release ? .exact : .keyframes)
        if release {
            scrub = nil
            settling = (target, Date().addingTimeInterval(Theme.seekSettle))
            activity()
        } else {
            scrub = target
            previewSeek(fraction)
        }
        syncBar()
    }

    /// Whether there is a file to step to: the folder's edges count only without "repeat folder", which wraps.
    func canStep(forward: Bool) -> Bool {
        guard let folder else { return false }
        return repeatMode == .folder || (forward ? folder.index + 1 < folder.count : folder.index > 0)
    }

    func stepFile(forward: Bool, play: Bool = false) {
        if !canStep(forward: forward) {
            osd(forward ? Strings.lastFile : Strings.firstFile)
            return
        }
        player?.stepFile(forward: forward, play: play)
    }

    // MARK: Playback options (delays, repeat, clearer dialogue)

    /// Moves the subtitle or audio delay by `step` ms, or back to 0 with `nil`; the core saves it for the file.
    /// Subtitles need a video, the audio delay needs an audio track.
    func changeDelay(audio: Bool, step: Int?) {
        guard let info, hasMedia, let player, audio ? state.audioTrack != nil : !isAudio else { return }
        delayEdits += 1
        let old = DelayFormat.millis(audio ? audioDelay : subtitleDelay)
        let ms = step.map { old &+ $0 } ?? 0
        if audio { audioDelay = Double(ms) / 1000 } else { subtitleDelay = Double(ms) / 1000 }
        player.setDelay(audio: audio, ms: ms, path: info.path)
        osd(DelayFormat.message(audio: audio, ms: ms))
    }

    func cycleRepeat() { setRepeat(RepeatModes.next(after: repeatMode)) }

    func setRepeat(_ mode: Repeat) {
        guard hasMedia, mode != repeatMode else { return }
        repeatMode = mode
        player?.setRepeat(mode)
        syncBar()
        osd(RepeatModes.message(mode))
    }

    /// The D key and the menu item: the settings carry the choice.
    func toggleClearerDialogue() {
        guard hasMedia, let player, var settings = player.settings else { return }
        settings.clearerDialogue.toggle()
        player.updateSettings(settings)
        clearerDialogueNotice()
    }

    func clearerDialogueNotice() {
        guard let on = player?.settings?.clearerDialogue else { return }
        osd(Strings.text(on ? .clearerDialogueOn : .clearerDialogueOff))
    }

    // MARK: Video and playlist (fill screen, rotation, A-B repeat, shuffle, playlist)

    /// The video options need a picture that is not a sphere (a 360 video has its own view).
    var canAdjustPicture: Bool { hasMedia && !isAudio && !look.is360 }

    var canRepeatAb: Bool { hasMedia && !cast.isActive && state.duration > 0 }

    /// Z and the menu item: crops the black bars until the picture fills the window.
    func toggleFillScreen() {
        guard canAdjustPicture else { return }
        fillScreen.toggle()
        player?.setFillScreen(fillScreen)
        osd(Strings.text(fillScreen ? .fillScreenOn : .fillScreenOff))
    }

    /// The Rotate submenu: adds `degrees` to the file's own rotation. The window follows the new shape.
    func rotateVideo(_ degrees: Int) {
        // The core ignores a rotation the file already has, so a not yet read `rotation` cannot cause a wrong skip.
        guard canAdjustPicture, let info else { return }
        player?.rotate(to: UInt32(degrees), path: info.path) { [weak self] effective in
            guard let self, var current = self.info, current.path == info.path else { return }
            current.videoRotation = effective
            self.info = current
            self.rotation = degrees
            self.preview.aspectChanged(current)
            self.onRotated?(current)
            self.osd(Strings.format(.osdRotation, ["degrees": String(degrees)]))
        }
    }

    /// B and the menu item: sets A, then B (the stretch loops, drawn on the seek bar), then clears.
    func cycleAbLoop() {
        guard canRepeatAb, let info else { return }
        let position = min(max(scrub ?? settling?.target ?? state.position, 0), state.duration)
        let old = abLoop
        abLoop = old.advance(at: position)
        let range = abLoop.range
        if range?.0 != old.range?.0 || range?.1 != old.range?.1 {
            player?.setAbLoop(path: info.path, range: range) { [weak self] in
                guard let self, self.info?.path == info.path else { return }
                self.abLoop = .off
                self.syncBar()
            }
        }
        syncBar()
        osd(abLoop.message)
    }

    /// Forgets the loop as soon as another file is about to start.
    func clearAbLoop() {
        guard abLoop != .off else { return }
        abLoop = .off
        syncBar()
    }

    /// The Shuffle menu item: random order without repeats, the playing file first; off, the natural order again.
    func toggleShuffle() {
        guard hasMedia, let count = folder?.count, count > 1 else { return }
        let enabled = !shuffled
        player?.setShuffle(enabled) { [weak self] in self?.syncPlaylist() }
        osd(Strings.text(enabled ? .shuffleOn : .shuffleOff))
    }

    /// Reads the playlist position and the shuffle state back from the core, and shows them in the panel if open.
    func syncPlaylist() {
        guard let player else { return }
        shuffled = player.isShuffled
        if settingsPanel?.playlistOpen == true, let list = player.playlist() {
            folder = (list.index, list.paths.count)
            settingsPanel?.updatePlaylist(paths: list.paths, current: list.index)
        } else {
            folder = player.folderPosition()
        }
        syncBar()
    }

    /// ⌘P and the menu item: opens the playlist panel, or closes it when it is open.
    func togglePlaylist() {
        guard !window.isPip, hasMedia, let list = player?.playlist(), !list.paths.isEmpty else { return }
        overlay().togglePlaylist(paths: list.paths, current: list.index)
    }

    /// A row of the playlist panel was chosen.
    private func playPlaylistItem(index: Int, path: String) {
        player?.playPlaylistItem(index: index, path: path, resume: state.eofReached) { [weak self] in
            self?.showError(Strings.cannotOpen)
        }
    }

    // MARK: Output device

    /// The remembered output device is missing and playback runs on the default one.
    private var deviceFallback = false

    /// The menu choice: `nil` follows the system default.
    func chooseOutputDevice(_ name: String?) {
        deviceFallback = false
        changeSettings { $0.audioDevice = name }
    }

    /// Checks, off the main thread and only when a device is remembered, that it is still there: while it is absent
    /// playback uses the default device (with a message), and the saved one is used again as soon as it is listed.
    /// The setting itself is never changed by this.
    func checkRememberedDevice() {
        guard let player, let name = player.settings?.audioDevice, name != "auto" else {
            deviceFallback = false
            return
        }
        player.checkAudioDevice(name) { [weak self] present in self?.deviceChecked(name, present: present) }
    }

    private func deviceChecked(_ name: String, present: Bool) {
        guard let player, player.settings?.audioDevice == name else { return }
        if !present, !deviceFallback {
            deviceFallback = true
            player.useAudioDevice("auto")
            osd(Strings.text(.audioDeviceMissing))
        } else if present, deviceFallback {
            deviceFallback = false
            player.useAudioDevice(name)
        }
    }

    /// Sets a subtitle or audio option kept in the settings (size, background, output device) and saves it.
    func changeSettings(_ change: (inout Settings) -> Void) {
        guard let player, var settings = player.settings else { return }
        let before = settings
        change(&settings)
        if settings != before { player.updateSettings(settings) }
    }

    /// The dialog of the online translation service. Until it is drawn the service cannot be set up here.
    func showTranslationSetup() {
        let speech = speech
        // The saved key is read from the Keychain, which can wait for the user: not on the main thread.
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let initial = speech.savedForm()
            let services = speech.services
            DispatchQueue.main.async {
                guard let self, let initial else { speech.dialogClosed(); return }
                let dialog = TranslationDialogController(speech: speech, services: services, initial: initial)
                self.translationDialog = dialog
                dialog.run(over: self.view.window)
                self.translationDialog = nil
            }
        }
    }

    /// The open dialog of the online service, kept alive while it runs.
    var translationDialog: TranslationDialogController?

    // MARK: TV casting

    /// The player the cast commands and the resume go through.
    var castPlayer: PlayerController? { player }
    /// The title the TV shows: the file's title, and for audio the artist too.
    var castTitle: String { view.videoArea.title.isEmpty ? URL(fileURLWithPath: info?.path ?? "").lastPathComponent : view.videoArea.title }
    var castQuality: CastQuality { player?.settings?.castQuality ?? .auto }
    var rememberedTvs: [KnownTv] { player?.settings?.castKnownTvs ?? [] }

    /// A search finished: the list of remembered TVs goes into the settings, once, when it changed.
    func rememberTvs(_ tvs: [KnownTv]) {
        guard var settings = player?.settings, settings.castKnownTvs != tvs else { return }
        settings.castKnownTvs = tvs
        player?.updateSettings(settings)
    }

    /// The list of TVs or the cast mode changed: the bar and the status line are redrawn.
    private func castChanged() {
        speech.castChanged(active: cast.isActive)
        // Repeat A-B is off while casting and cannot be cleared then: the loop ends when the cast starts.
        if cast.isActive, abLoop != .off, let path = info?.path {
            abLoop = .off
            player?.setAbLoop(path: path, range: nil) {}
        }
        syncBar()
        reschedule()
    }

    func showControlsForCast() { showControls() }

    private func showCastMenu(from anchor: NSView) {
        menuOpen = true
        reschedule()
        cast.showMenu(from: anchor)
        menuOpen = false
        activity()
    }

    // MARK: Subtitles menu

    private func showSubtitleMenu(from anchor: NSView) {
        let menu = NSMenu()
        let tracks = info?.tracks.filter { $0.kind == .subtitle } ?? []
        if tracks.isEmpty {
            let none = menu.addItem(withTitle: Strings.noSubtitles, action: nil, keyEquivalent: "")
            none.isEnabled = false
        } else {
            let off = menu.addItem(withTitle: Strings.subtitlesNone, action: #selector(pickSubtitle(_:)), keyEquivalent: "")
            off.target = self
            off.state = state.subtitleTrack == nil ? .on : .off
            menu.addItem(.separator())
            for track in tracks {
                let item = menu.addItem(
                    withTitle: Strings.trackLabel(title: track.title, lang: track.lang, id: track.id),
                    action: #selector(pickSubtitle(_:)), keyEquivalent: "")
                item.target = self
                item.representedObject = NSNumber(value: track.id)
                item.state = state.subtitleTrack == track.id ? .on : .off
            }
        }
        // Opens above the button so the bar stays in view.
        let origin = NSPoint(x: 0, y: anchor.bounds.maxY + menu.size.height + 6)
        menuOpen = true
        reschedule()
        menu.popUp(positioning: nil, at: origin, in: anchor)
        menuOpen = false
        activity()
    }

    @objc private func pickSubtitle(_ sender: NSMenuItem) {
        let id = (sender.representedObject as? NSNumber)?.int64Value
        player?.selectSubtitle(id)
        if let id, let track = info?.tracks.first(where: { $0.id == id }) {
            osd(Strings.subtitleTrack(Strings.trackLabel(title: track.title, lang: track.lang, id: id)))
        } else {
            osd(Strings.subtitlesOff)
        }
    }

    // MARK: Settings panel

    var settingsOpen: Bool { settingsPanel?.isOpen ?? false }

    /// ⌘, and the menu item: opens the panel, or closes it when it is open (over the About panel it swaps).
    func toggleSettings() {
        guard !window.isPip else { return }
        overlay().toggle()
    }

    /// F1 and the Help item: opens the keyboard shortcuts panel, or closes it when it is open.
    func toggleShortcuts() {
        guard !window.isPip else { return }
        overlay().toggleShortcuts()
    }

    /// "Informazioni su Lanterna": opens the About panel in the settings' place.
    func showAbout() {
        guard !window.isPip else { return }
        overlay().openAbout()
    }

    /// The panel controller the settings and the About panel share, built the first time one is needed.
    private func overlay() -> SettingsController {
        if let settingsPanel { return settingsPanel }
        let created = SettingsController(window: window, player: { [weak self] in self?.player })
        created.onProgress = { [weak self] progress in
            self?.view.setSettingsProgress(progress, reservesSpace: created.reservesSpace)
            self?.onSettingsProgress?(progress)
        }
        created.onOpenChanged = { [weak self] open in
            guard let self else { return }
            if open { showControls() } else { lastActivity = Date() }
            speech.settingsOpenChanged(open)
            reschedule()
        }
        created.onPlayPlaylistItem = { [weak self] index, path in self?.playPlaylistItem(index: index, path: path) }
        created.onLanguageChanged = { [weak self] in self?.onLanguageChanged?() }
        created.onSettingChanged = { [weak self] row in self?.onSettingChanged?(row) }
        created.speechRows = { [weak self] in
            guard let speech = self?.speech else { return ("", 0) }
            return (speech.serviceSummary, speech.spaceUsed)
        }
        created.onAction = { [weak self] row in
            guard let self else { return }
            if row == .speechSpace { speech.deleteModels() } else { showTranslationSetup() }
        }
        settingsPanel = created
        return created
    }

    /// The interface language changed: every text this controller owns is set again in the new language
    /// (the bar names, the compass, the empty state's neighbours, the open panels, the audio details).
    func refreshLanguage() {
        view.refreshLanguage()
        speech.languageChanged()
        settingsPanel?.languageChanged()
        if isAudio, let info { view.audio.details = Strings.audioDetails(artist: info.artist, album: info.album) }
    }

    // MARK: Showing and hiding

    private func handle(_ event: NSEvent) -> NSEvent? {
        guard event.window === window else { return event }
        // While the settings panel is open it takes its keys, and a click outside it only closes it.
        if let panel = settingsPanel, panel.isOpen {
            switch event.type {
            case .keyDown where panel.handleKey(event): return nil
            case .leftMouseDown, .rightMouseDown: if panel.handleOutsideClick(event) { return nil }
            default: break
            }
        }
        if event.type == .keyDown {
            // Space toggles pause (the other shortcuts come with the keyboard step).
            if event.keyCode == 49, event.modifierFlags.intersection([.command, .control, .option]).isEmpty, !event.isARepeat {
                player?.togglePause()
                activity()
                return nil
            }
        }
        activity()
        return event
    }

    /// The user did something: show the controls and start the countdown again.
    private func activity() {
        lastActivity = Date()
        showControls()
        reschedule()
    }

    private func showControls() {
        guard hasMedia, !view.isShown else { return }
        view.setShown(true)
        subtitleLift.setShown(true)
        fadeTrafficLights(to: 1)
    }

    private func hideControls() {
        guard view.isShown else { return }
        view.setShown(false)
        subtitleLift.setShown(false)
        fadeTrafficLights(to: 0)
        if pointerInsideWindow { NSCursor.setHiddenUntilMouseMoves(true) }
    }

    private var pointerInsideWindow: Bool {
        guard let content = window.contentView else { return false }
        return content.bounds.contains(content.convert(window.mouseLocationOutsideOfEventStream, from: nil))
    }

    private func situation() -> AutoHide.Situation {
        let pointer = view.convert(window.mouseLocationOutsideOfEventStream, from: nil)
        return AutoHide.Situation(
            controlsVisible: view.isShown, hasMedia: hasMedia, paused: state.paused, endOfFile: state.eofReached,
            settingsOpen: settingsOpen, menuOpen: menuOpen, pointerOnControls: pointerInsideWindow && (window.isPip || view.isOverBar(pointer) || view.isOverCompass(pointer)),
            assistiveTechnology: NSWorkspace.shared.isVoiceOverEnabled,
            dragging: bar.seek.isDragging || bar.volume.isDragging, audio: isAudio,
            idle: Date().timeIntervalSince(lastActivity))
    }

    /// Decides again what the controls should do and arms the one-shot timer when asked to look later.
    private func reschedule() {
        idleTimer?.invalidate()
        idleTimer = nil
        switch AutoHide.decide(situation()) {
        case .stay: break
        case .hide: hideControls()
        case .check(let delay):
            let timer = Timer(timeInterval: delay, repeats: false) { [weak self] _ in self?.reschedule() }
            RunLoop.main.add(timer, forMode: .common)
            idleTimer = timer
        }
    }

    // MARK: Picture-in-Picture

    /// Starts or ends Picture-in-Picture. The settings panel closes first: there is no room for it.
    func togglePip() {
        guard (hasMedia && !isAudio) || window.isPip else { return }
        if !window.isPip, settingsOpen { settingsPanel?.close() }
        window.togglePip()
    }

    /// The window turned compact or came back: the controls take the matching layout.
    @objc private func pipChanged(_ notification: Notification) {
        view.setPip(window.isPip)
        subtitleLift.setPip(window.isPip)
        if let tracking = pipTracking {
            window.contentView?.removeTrackingArea(tracking)
            pipTracking = nil
        }
        if window.isPip, let content = window.contentView {
            let tracking = NSTrackingArea(
                rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self, userInfo: nil)
            content.addTrackingArea(tracking)
            pipTracking = tracking
        }
        updateTitleBar()
        syncBar()
        showControls()
        fadeTrafficLights(to: view.isShown ? 1 : 0)
        lastActivity = Date()
        reschedule()
    }

    @objc(mouseMoved:) func mouseMoved(with event: NSEvent) { if window.isPip { activity() } }
    @objc(mouseEntered:) func mouseEntered(with event: NSEvent) { if window.isPip { activity() } }
    /// Leaving the compact window starts the countdown to hiding the bar.
    @objc(mouseExited:) func mouseExited(with event: NSEvent) {
        guard window.isPip else { return }
        lastActivity = Date()
        reschedule()
    }

    // MARK: Window

    @objc private func windowGeometryChanged(_ notification: Notification) {
        applyAudioLayout()
        updateTitleBar()
        syncBar()
        settingsPanel?.windowResized()
        subtitleLift.viewResized()
    }

    /// The audio layout follows the window: compact (cover beside the bar) in the small window, the large cover
    /// with the normal bar in fullscreen. A video keeps the plain layout.
    private func applyAudioLayout() {
        let fullScreen = window.styleMask.contains(.fullScreen)
        view.setAudio(isAudio, compact: !fullScreen, topInset: fullScreen ? 0 : window.titleBarHeight)
    }

    /// Sets the cover of the audio file being shown.
    func setCover(_ image: CGImage?) { view.audio.cover = image }

    /// The traffic lights fade with the controls while playing.
    private func fadeTrafficLights(to alpha: CGFloat) {
        guard !window.isPip else { return }
        NSAnimationContext.runAnimationGroup { context in
            context.duration = alpha > 0 ? Theme.fadeIn : Theme.fadeOut
            context.timingFunction = Theme.easeOut
            for kind in [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton] {
                window.standardWindowButton(kind)?.animator().alphaValue = alpha
            }
        }
    }

    /// The title starts after the traffic lights and is centred on their height (Windows: x 24, y 18).
    private func updateTitleBar() {
        guard let zoom = window.standardWindowButton(.zoomButton), let content = window.contentView, zoom.window != nil else {
            view.topBar.titleInset = Theme.topPadX
            view.topBar.titleCenterY = Theme.topTitleY + Theme.topTitleH / 2
            return
        }
        let frame = content.convert(zoom.bounds, from: zoom)
        view.topBar.titleInset = frame.maxX + 12
        view.topBar.titleCenterY = content.isFlipped ? frame.midY : content.bounds.height - frame.midY
    }
}
