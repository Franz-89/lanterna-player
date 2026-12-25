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
    unowned let window: PlayerWindow
    var player: PlayerController?

    /// What the local player reports. While a TV is cast to, the player is paused behind the window.
    var localState = PlaybackState(
        path: nil, position: 0, duration: 0, paused: false, volume: 100, muted: false, speed: 1,
        audioPassthrough: false, addressSeekable: false, addressPreview: false, audioTrack: nil, subtitleTrack: nil, secondarySubtitleTrack: nil, eofReached: false, buffering: false, buffered: 0)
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
        return speech
    }()
    /// The panel under the compact player: made when the controls are.
    private(set) lazy var transcript = TranscriptController(controls: self)
    /// Skippable chapters, the next-episode button and the sleep timer: made when the first file loads.
    private(set) lazy var series = SeriesController(controls: self)
    /// The open file's description. What the bar derives from it (chapter starts, whether it has subtitles) is worked
    /// out when it changes, not on every state report.
    var info: MediaInfo? {
        didSet {
            chapterStarts = info?.chapters.map(\.start) ?? []
            hasSubtitleTracks = info?.tracks.contains { $0.kind == .subtitle } ?? false
        }
    }
    private(set) var chapterStarts: [Double] = []
    private(set) var hasSubtitleTracks = false
    var folder: (index: Int, count: Int)? { didSet { refreshStepAvailability() } }
    /// Whether the previous and the next file can be stepped to (the core's rule, asked when its inputs change).
    private(set) var canStepBack = false
    private(set) var canStepForward = false
    private(set) var hasMedia = false
    private func refreshStepAvailability() {
        guard let folder else {
            canStepBack = false
            canStepForward = false
            return
        }
        let (index, count) = (UInt32(folder.index), UInt32(folder.count))
        canStepBack = canStepInFolder(index: index, count: count, forward: false, repeat: repeatMode)
        canStepForward = canStepInFolder(index: index, count: count, forward: true, repeat: repeatMode)
    }

    /// Identifies the load of the open file; `nil` without media. A panel opened for one file is stale after another loads.
    private(set) var loadID: Int?
    private var loadCount = 0
    /// The repeat mode (it stays across files, like the player's).
    var repeatMode = Repeat.off { didSet { refreshStepAvailability() } }
    /// The A-B repeat of the current file (cleared when another file starts).
    var abLoop = AbLoop.off
    /// The playlist plays in shuffled order (read back from the core when the playlist changes).
    var shuffled = false
    /// The picture is cropped to fill the window (a session choice; always off for 360 video).
    var fillScreen = false
    /// The rotation the user added to the current file, in degrees.
    var rotation = 0
    /// The log colour conversion of the current file: `off`, a format id or `lut:<path>`.
    var logColors = "off"
    /// The picture's shape changed because the user rotated it: the window follows.
    var onRotated: ((MediaInfo) -> Void)?
    /// The log colour conversion of the open file changed: the output colours are decided again.
    var onLogColorsChanged: (() -> Void)?
    /// Keeps the picture on screen while a conversion is put in place, and lets it go (`VideoRenderer`).
    var onHoldPicture: (() -> UInt64?)?
    var onReleasePicture: ((UInt64) -> Void)?
    /// The computer is about to suspend or shut down: the settings and the resume position are saved, as at quit.
    var onPowerDown: (() -> Void)?
    /// Delays of the current file in seconds, as the core remembers them.
    var subtitleDelay = 0.0
    var audioDelay = 0.0
    /// What the core remembers about the second subtitle and the synchronized copy of the current file.
    var secondaryDelay = 0.0
    var secondaryPosition: UInt8?
    var canUndoSync = false
    /// Where the second subtitle sits and the synchronization with the audio: built the first time they are used.
    private var createdSubtitleSync: SubtitleSyncUI?
    var subtitleSync: SubtitleSyncUI {
        if let createdSubtitleSync { return createdSubtitleSync }
        let sync = SubtitleSyncUI(controls: self)
        createdSubtitleSync = sync
        player?.subtitleSync = sync
        return sync
    }
    /// The run is over (another file, another track): nothing happens when the feature was never used.
    func stopSubtitleSync() { createdSubtitleSync?.tracksChanged() }
    /// The text the pill shows while a synchronization runs (it wins over the translation indicator).
    var syncWorkingText: String?
    var speechWorking = false
    /// The second track the user turned off with C, and brings back with it.
    var lastSecondarySubtitleTrack: Int64?
    /// Bumped when the user changes a delay, so the stored values read after a load do not overwrite it.
    var delayEdits = 0
    /// What the kind of the open file allows (reset to default when nothing is open).
    private(set) var fileProfile = defaultMediaProfile() { didSet { refreshProfile() } }
    /// What the window offers for the open file now: less than the file allows while the photo editor is open.
    private(set) var profile = defaultMediaProfile()
    func refreshProfile() { profile = isEditing ? profileWhileEditing(profile: fileProfile) : fileProfile }
    var showRemaining = false
    /// The subtitle track showing before the last switch off, brought back by the subtitles button and C.
    var lastSubtitleTrack: Int64?
    var menuOpen = false
    /// The settings panel: built the first time it is opened.
    var settingsPanel: SettingsController?
    /// The playback statistics: made the first time they open.
    private(set) var createdStatistics: StatisticsPanel?
    var statistics: StatisticsPanel {
        if let createdStatistics { return createdStatistics }
        let created = StatisticsPanel(controls: self)
        createdStatistics = created
        return created
    }
    /// The information panel of a picture: made the first time it opens.
    private(set) var createdImageInfo: ImageInfoPanel?
    var imageInfoPanel: ImageInfoPanel {
        if let createdImageInfo { return createdImageInfo }
        let created = ImageInfoPanel(controls: self)
        createdImageInfo = created
        return created
    }
    /// The photo editor: made the first time it opens.
    private(set) var createdPhotoEdit: PhotoEditController?
    var photoEdit: PhotoEditController {
        if let createdPhotoEdit { return createdPhotoEdit }
        let created = PhotoEditController(controls: self)
        createdPhotoEdit = created
        return created
    }
    /// File conversion: made the first time its panel opens.
    private(set) var createdConvert: ConvertController?
    var convert: ConvertController {
        if let createdConvert { return createdConvert }
        let created = ConvertController(controls: self)
        createdConvert = created
        return created
    }
    /// The start screen, whose button takes the focus back from a panel it opened, set by the app delegate.
    weak var startScreen: EmptyStateView?
    /// The view the picture is drawn in (the photo editor takes some of its room), set by the app delegate.
    weak var pictureView: NSView?
    /// The phone remote control: made the first time the user opens it; nothing listens before.
    private(set) var createdPhoneRemote: PhoneRemoteController?
    var phoneRemote: PhoneRemoteController {
        if let createdPhoneRemote { return createdPhoneRemote }
        let created = PhoneRemoteController(controls: self)
        createdPhoneRemote = created
        return created
    }
    /// The gear panel above the bar: built the first time it is opened.
    var gear: GearController?
    /// Where the gear panel gets the state it lists and how it runs a choice (set by the menu bar, which owns both).
    var gearSource: GearSource?
    /// A bar control is being activated from the keyboard (the gear then opens with its focus ring).
    var keyboardActivation = false
    /// The bar control whose tooltip is shown, or about to be, and the timer that shows it.
    var tooltipTarget: NSView?
    var tooltipTimer: Timer?
    var tooltipShown = false
    /// What the shown text was made from.
    var tooltipFacts: BarFacts?
    /// Reports how far the settings panel is shown, 0 to 1 (the empty state dims with it).
    var onSettingsProgress: ((CGFloat) -> Void)?
    /// Called after the user picked another interface language in the settings (the choice is saved).
    var onLanguageChanged: (() -> Void)?
    /// Called after the user changed a setting in the panel (it is already saved).
    var onSettingChanged: ((SettingsRowID) -> Void)?
    /// The position being dragged to, shown on the bar while the player is still catching up.
    var scrub: Double?
    /// Where a finished scrub landed, shown until the player gets there or `Theme.seekSettle` passes.
    var settling: (target: Double, until: Date)?
    var volumeDragging = false
    /// The message on screen is "Blender is preparing this file" (see `preparing(_:)`).
    private var preparingShown = false
    var lastActivity = Date()
    var idleTimer: Timer?
    private var monitor: Any?
    /// While compact the window floats over other apps, which are the active ones: this makes the pointer
    /// moving over it count, so the bar still appears.
    var pipTracking: NSTrackingArea?
    /// The remembered output device is missing and playback runs on the default one.
    var deviceFallback = false
    /// A drag on the video is moving an enlarged picture or a 3D model: the controls stay until it ends.
    var videoDragging = false
    lazy var preview = SeekPreview(tooltip: view.tooltip)
    /// 360 video: looking around, zoom, the compass and the 360 mode.
    private(set) lazy var look = LookController(
        compass: view.compass, player: { [weak self] in self?.player }, hasMedia: { [weak self] in self?.hasMedia ?? false },
        osd: { [weak self] in self?.osd($0) }, contentSize: { [weak self] in self?.window.contentView?.bounds.size ?? .zero },
        link: { [weak self] target, selector in self?.window.contentView?.displayLink(target: target, selector: selector) })
    /// Keeps the subtitles above the bar while it is shown.
    lazy var subtitleLift = SubtitleLift(
        send: { [weak self] inset, height in
            // Off the main thread (mpv can wait for a frame the main thread has to draw); the latest value wins.
            self?.player?.runKeyed("subtitle-inset") { try $0.setSubtitleBottomInset(insetPx: inset, windowHeightPx: height) }
        },
        viewMetrics: { [weak self] in (self?.window.contentView?.bounds.height ?? 0, self?.window.backingScaleFactor ?? 1) },
        link: { [weak self] target, selector in self?.window.contentView?.displayLink(target: target, selector: selector) })

    init(window: PlayerWindow) {
        self.window = window
        super.init()
        window.acceptsMouseMovedEvents = true
        window.onAudioPanelChanged = { [weak self] in self?.audioPanelChanged() }
        look.on360Changed = { [weak window] sphere in window?.setAspectLocked(!sphere) }
        look.subtitles360 = { [weak self] in self?.view.sphereSubtitles.subtitles = $0 }
        subtitleLift.onProgress = { [weak self] progress in self?.view.sphereSubtitles.progress = progress }
        wireBar()
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(windowResignedKey(_:)), name: NSWindow.didResignKeyNotification, object: window)
        center.addObserver(self, selector: #selector(pipChanged(_:)), name: PlayerWindow.pipDidChange, object: window)
        for name in [NSWindow.didResizeNotification, NSWindow.didEnterFullScreenNotification, NSWindow.didExitFullScreenNotification] {
            center.addObserver(self, selector: #selector(windowGeometryChanged(_:)), name: name, object: window)
        }
        monitor = NSEvent.addLocalMonitorForEvents(
            matching: [
                .mouseMoved, .leftMouseDown, .leftMouseDragged, .rightMouseDown, .otherMouseDown, .otherMouseDragged, .scrollWheel, .keyDown,
            ]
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
        player.onLoadingChanged = { [weak self] in self?.loadingChanged() }
        player.onSettingsChanged = { [weak self] in self?.settingsPanel?.settingsChanged() }
        player.refreshAudioDevices()
        look.notice = { [weak self] text, severity in self?.osd(text, severity: severity) }
        player.onSlow = { [weak self] in self?.osd(Strings.insta360Slow, severity: .warning) }
        player.onSkipped = { [weak self] in self?.showError(Strings.cannotOpen) }
        player.onPreparing = { [weak self] on in self?.preparing(on) }
        player.onRotationSaved = { [weak self] written in
            if !written { self?.osd(Strings.rotationNotSaved, severity: .warning) }
        }
        player.onLogColorsGone = { [weak self] file, reason in
            self?.osd(Strings.format(.logColorsLutMissing, ["file": file, "reason": reason.isEmpty ? Strings.text(.logColorsLutNotFound) : reason]), severity: .warning)
        }
        player.cast = cast
        player.speech = speech
        if let ffi = player.player, let settings = player.settings { speech.connect(player: ffi, settings: settings) }
        connectPhotoEdit(player)
        player.onTracks = { [weak self] tracks in self?.tracksChanged(tracks) }
        cast.connect(rememberedTvs: player.settings?.castKnownTvs ?? [])
        player.onProjection = { [weak self] projection in
            guard let self, fileProfile.view360 else { return }
            look.projectionChanged(projection)
            // Zoom and rotation of a picture depend on it.
            syncBar()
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
            // For the subtitles it is the file that played: what was asked for is over.
            speech.openRefused(loading: player?.loading ?? false)
            cast.fileLoaded(path: loaded.path)
            look.previewReplaced(loaded)
            series.previewLoaded()
            if loaded.insta360Preview { osd(Strings.insta360Preview, severity: .warning) }
            return
        }
        // Another file is on screen: there is nothing left to edit.
        createdPhotoEdit?.abandon()
        info = loaded
        loadCount += 1
        loadID = loadCount
        stopSubtitleSync()
        resetSubtitlePreferences()
        closeGear()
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
        let wasModel = isModelScope
        hasMedia = true
        fileProfile = loaded.profile
        // The shortcuts panel lists the keys of what is open: it closes when a model gives way to another kind or back.
        if wasModel != isModelScope, settingsPanel?.isOpen == true, settingsPanel?.content == .shortcuts {
            settingsPanel?.close()
        }
        abLoop = .off
        rotation = 0
        logColors = "off"
        syncPlaylist(tellSeries: false)
        series.fileLoaded(loaded)
        // The parts of a split recording are known only now.
        createdConvert?.soundChanged()
        subtitleDelay = 0
        audioDelay = 0
        checkRememberedDevice()
        player?.readLogColors(path: loaded.path) { [weak self] id in
            self?.logColors = id
            self?.onLogColorsChanged?()
        }
        let editsAtLoad = delayEdits
        player?.readFilePreferences(path: loaded.path) { [weak self] prefs in
            guard let self, delayEdits == editsAtLoad else { return }
            self.subtitleDelay = prefs.subDelay ?? 0
            self.audioDelay = prefs.audioDelay ?? 0
            self.rotation = Int(prefs.rotation ?? 0)
        }
        reloadSubtitlePreferences()
        preview.fileChanged(loaded)
        createdStatistics?.fileChanged()
        createdImageInfo?.fileChanged()
        createdPhoneRemote?.fileChanged()
        look.fileLoaded(loaded)
        if look.is360 { fillScreen = false }
        scrub = nil
        settling = nil
        let name = SourceName.display(loaded.path)
        let title = loaded.title.flatMap { $0.isEmpty ? nil : $0 } ?? name
        view.topBar.title = title
        view.videoArea.title = title
        view.videoArea.hasMedia = true
        view.audio.title = title
        view.audio.details = profile.layout == .compact ? Strings.audioDetails(artist: loaded.artist, album: loaded.album) : ""
        view.audio.cover = nil
        applyLayout()
        NSAccessibility.post(element: view, notification: .layoutChanged)
        updateTitleBar()
        if let resume = loaded.resumePosition, resume > 0 { osd(Strings.resume(resume)) }
        if let notice = Insta360Notice.text(for: loaded) { osd(notice, severity: .warning) }
        announceModelWarnings(loaded)
        cast.nextLoaded()
        syncBar()
        activity()
    }

    /// The tracks of the loaded file changed (a generated, translated or loaded subtitle was added): the menus list them.
    func tracksChanged(_ tracks: [Track]) {
        guard info != nil else { return }
        info?.tracks = tracks
        refreshGear(force: true)
        speech.tracksChanged(tracks)
        series.introStateChanged()
    }

    /// Settings the speech features changed in the core (the measured speed, the accepted notice, the service).
    func applySpeechSettings(_ settings: Settings) {
        player?.updateSettings(settings)
        settingsPanel?.refreshSpeechRows()
    }

    /// The file could not be played: back to a state without media (the empty state shows instead).
    func mediaFailed() {
        createdPhotoEdit?.abandon()
        if isModelScope, settingsPanel?.isOpen == true, settingsPanel?.content == .shortcuts { settingsPanel?.close() }
        speech.closed()
        hasMedia = false
        loadID = nil
        stopSubtitleSync()
        resetSubtitlePreferences()
        closeGear()
        fileProfile = defaultMediaProfile()
        info = nil
        folder = nil
        abLoop = .off
        rotation = 0
        shuffled = false
        if settingsPanel?.playlistOpen == true || settingsPanel?.statisticsOpen == true || settingsPanel?.imageInfoOpen == true {
            settingsPanel?.close()
        }
        subtitleDelay = 0
        audioDelay = 0
        scrub = nil
        settling = nil
        view.audio.title = ""
        view.audio.details = ""
        view.audio.cover = nil
        applyLayout()
        view.topBar.title = ""
        view.videoArea.title = ""
        view.videoArea.hasMedia = false
        NSAccessibility.post(element: view, notification: .layoutChanged)
        look.mediaFailed()
        series.mediaFailed()
        createdPhoneRemote?.fileChanged()
        view.setShown(false, animated: false)
        subtitleLift.setShown(false, animated: false)
        fadeTrafficLights(to: 1)
        syncBar()
        reschedule()
    }

    /// The translation indicator shows or hides.
    func setWorking(_ on: Bool) {
        speechWorking = on
        updateWorking()
    }

    /// The synchronization's percentage wins over the translation indicator.
    func updateWorking() {
        if let syncWorkingText {
            view.setWorking(true, text: syncWorkingText)
        } else {
            view.setWorking(speechWorking)
        }
    }

    /// A message for the pill (`hold` is how long it stays before fading).
    func osd(_ text: String, severity: NoticeSeverity = .info, hold: TimeInterval? = nil, announce: Bool = true) {
        preparingShown = false
        view.showOSD(text, severity: severity, hold: hold)
        if announce { Announcer.say(text, from: view) }
    }

    /// A Blender file is being made ready: the message stays however long Blender takes (a little more than its time limit),
    /// and goes when the preparation ends unless another message took its place.
    func preparing(_ on: Bool) {
        if on {
            osd(Strings.text(.modelBlenderPreparing), hold: 330)
            preparingShown = true
        } else if preparingShown {
            preparingShown = false
            view.dismissOSD()
        }
    }

    /// An action failed: the message carries the error icon and stays long enough to be read.
    func showError(_ text: String) {
        osd(text, severity: .error)
        showControls()
    }

    /// A file was asked for, or the request ended without one: what waits for a settled file follows.
    func loadingChanged() {
        // Whoever asks for a file, or is refused one, is awake: no suspend or shut down after it.
        series.fileRequested()
        series.loadingChanged()
        createdPhoneRemote?.refresh()
        syncBar()
        refreshGear()
    }

    private func stateChanged(_ new: PlaybackState) {
        var new = new
        // While the volume slider is dragged it shows the pointer, not the player.
        if volumeDragging { new.volume = localState.volume }
        let old = localState
        localState = new
        if hasMedia, let path = new.path, SourceName.isAddress(path) { preview.stateChanged(new) }
        speech.stateChanged()
        if old.path != new.path || old.audioTrack != new.audioTrack { createdConvert?.soundChanged() }
        // A new file is starting (playlist jump, auto-advance, open): the loop belonged to the old one.
        if abLoop != .off, old.path != new.path { abLoop = .off }
        // The local pause that goes with casting is not the user's: no glyph, and the TV's state rules the bar.
        // A picture that cannot be paused shows neither the glyph nor the bar for it.
        if hasMedia, old.paused != new.paused, !cast.isActive, profile.playPause {
            if !new.eofReached, profile.picture { view.glyph.pop(playing: !new.paused) }
            if new.paused { showControls() } else { lastActivity = Date() }
        }
        if hasMedia, old.slideshow != new.slideshow { slideshowChanged(running: new.slideshow) }
        if new.eofReached, !old.eofReached, !cast.isActive { showControls() }
        if hasMedia {
            if old.paused != new.paused || old.eofReached != new.eofReached { series.stateChanged() }
            series.introStateChanged()
        }
        if let settling, abs(new.position - settling.target) < 1 || Date() > settling.until { self.settling = nil }
        createdPhotoEdit?.followPicture()
        syncBar()
        reschedule()
    }

    // MARK: Window

    @objc private func windowGeometryChanged(_ notification: Notification) {
        applyLayout()
        updateTitleBar()
        syncBar()
        settingsPanel?.windowResized()
        createdPhotoEdit?.windowResized()
        createdConvert?.windowResized()
        gear?.windowResized()
        subtitleLift.viewResized()
    }

    /// The layout and the bar of the open file follow the window: the compact layout has the cover beside the bar in
    /// the small window and the large cover with the normal bar in fullscreen. A video keeps the plain layout.
    private func applyLayout() {
        let fullScreen = window.styleMask.contains(.fullScreen)
        view.setLayout(profile.layout, bar: profile.bar, fullScreen: fullScreen, topInset: fullScreen ? 0 : window.titleBarHeight)
    }

    /// Sets the cover of the audio file being shown.
    func setCover(_ image: CGImage?) { view.audio.cover = image }

    /// The traffic lights fade with the controls while playing.
    func fadeTrafficLights(to alpha: CGFloat) {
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
    func updateTitleBar() {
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
