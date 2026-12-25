import AppKit
import LanternaCore

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private let initialFile: String?
    let measure: Bool
    var window: PlayerWindow!
    var videoView: VideoView!
    var controls: ControlsController!
    var empty: EmptyStateView!
    private var menu: MainMenu!
    private var input: InputController!
    var controller: PlayerController?
    private var renderer: (any VideoRenderer)?
    var nowPlaying: NowPlaying?
    /// Holds the display awake while a video plays.
    let sleepInhibitor = SleepInhibitor()
    let covers = CoverArtLoader()
    private let startup: Startup
    var pendingFile: MediaFiles.OpenRequest?
    /// What was left out of the command-line request, said on screen once the window is up.
    var startupNotice: String?
    /// The width of the audio window the user chose last time, kept next to the settings.
    let audioWidth = RememberedAudioWidth(directory: URL(fileURLWithPath: defaultDirs().configDir, isDirectory: true))
    let audioPanelHeight = RememberedPanelHeight(directory: URL(fileURLWithPath: defaultDirs().configDir, isDirectory: true))
    /// The address sheet is on screen.
    var addressSheetOpen = false
    /// Counts the requests to open something: an answer or a lookup that belongs to an older one is dropped.
    var openGeneration = 0
    /// The question "play at full resolution?", while its sheet is on screen.
    var fullResolutionAlert: NSAlert?
    /// The sheet of a question that was just ended: it still counts as attached until its animation is over.
    var closingQuestionSheet: NSWindow?
    /// Whether `NowPlaying` is created: Control Center, the media keys and the Dock menu. A test turns it off so it
    /// never touches the person's media keys. It does not affect the recent-documents list (that is `systemRecents`).
    var integratesWithSystem = true
    /// The system's list of recent documents (Dock, Finder).
    var systemRecents: RecentStore = SystemRecentStore()
    /// Where ⌘V reads the copied address (tests use a pasteboard of their own).
    var pasteboard = NSPasteboard.general
    /// The failure of a network address was shown; the end of that file that follows adds nothing.
    var addressFailed = false
    /// The player could not start: opens have nothing to run on and say so.
    var engineFailed = false
    /// The recent files: the start screen's "Continue watching" and File > Open Recent.
    lazy var recent = RecentTracker(dataDir: defaultDirs().dataDir)
    private var shutDown = false
    private var sessionEnd: SessionEnd?

    init(initialFile: String?, measure: Bool, startup: Startup) {
        self.initialFile = initialFile
        self.measure = measure
        self.startup = startup
        super.init()
    }

    // MARK: Lifecycle

    /// Puts the window on screen and wires the player to it. Called by `main` as soon as the
    /// application object exists, before the run loop starts: the window does not wait for AppKit's
    /// launch sequence. Only the window is built before it; the menu comes right after.
    func prepare() {
        buildWindow()
        Timing.markWindow()
        input = InputController(window: window, controls: controls, player: { [weak self] in self?.controller })
        window.input = input
        input.onPasteAddress = { [weak self] in self?.pasteAddress() }
        menu = MainMenu(
            window: window, controls: controls, player: { [weak self] in self?.controller },
            openFile: { [weak self] in self?.chooseFile() }, openPath: { [weak self] in self?.open(.single($0)) },
            openAddress: { [weak self] in self?.openAddressSheet() },
            recents: HistoryRecentStore(tracker: recent))
        menu.install()
        input.contextMenu = { [weak menu] in menu?.makeContextMenu() ?? NSMenu() }
        if measure, initialFile == nil {
            // Nothing will play: the measure is the time to the empty window.
            DispatchQueue.main.async {
                Timing.emit()
                NSApp.terminate(nil)
            }
        }
        // The player was started in the background by `main`; the first file (from the arguments) is
        // already opening. Only wire it to the window here.
        startup.whenReady { [weak self] result in self?.playerReady(result) }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        Timing.mark("didFinishLaunching")
        NSApp.activate()
        // The API keys of the online translation services (gone from the app) are removed from the Keychain once,
        // on a thread of its own: the Keychain can wait for the user. Never while measuring the start-up.
        if !measure {
            DispatchQueue.global(qos: .utility).async {
                _ = cleanSavedKeys(dir: defaultDirs().configDir)
            }
        }
        sessionEnd = SessionEnd(
            powerOff: { [weak self] in
                // A batch of the file conversion must not hold the log out with its question.
                self?.controls?.createdConvert?.giveUp()
                // The photo editor asks about its changes first (`applicationShouldTerminate`); `applicationWillTerminate`
                // saves when the app really quits.
                guard let self, self.controls?.isEditing != true else { return }
                self.shutdownPlayer()
                self.flushFiles()
            },
            save: { [weak self] in
                self?.shutdownPlayer()
                self?.flushFiles()
            })
        sessionEnd?.install()
        #if DEBUG
        // `--debug-settings`: opens the settings panel once the window is up.
        if CommandLine.arguments.contains("--debug-settings") {
            DispatchQueue.main.asyncAfter(deadline: .now() + 2.5) { [weak self] in self?.controls.toggleSettings() }
        }
        if let scroll = CommandLine.arguments.first(where: { $0.hasPrefix("--debug-settings-scroll=") }),
           let points = Double(scroll.dropFirst("--debug-settings-scroll=".count)) {
            DispatchQueue.main.asyncAfter(deadline: .now() + 3.5) { [weak self] in self?.controls.debugScrollSettings(CGFloat(points)) }
        }
        // `--debug-shortcuts`: opens the shortcuts panel once the window is up, to check how it looks.
        if CommandLine.arguments.contains("--debug-shortcuts") {
            DispatchQueue.main.asyncAfter(deadline: .now() + 2.5) { [weak self] in self?.controls.toggleShortcuts() }
        }
        // `--debug-playlist`, `--debug-rotate=<degrees>`, `--debug-ab=<a>,<b>`: once the file plays, opens the playlist
        // panel, rotates the picture, or sets the A-B stretch (and pauses so the bar stays), to check how they look.
        let args = CommandLine.arguments
        func value(_ name: String) -> String? { args.first { $0.hasPrefix(name + "=") }.map { String($0.dropFirst(name.count + 1)) } }
        // `--debug-statistics`: opens the statistics panel once the file plays.
        if args.contains("--debug-statistics") {
            DispatchQueue.main.asyncAfter(deadline: .now() + 4) { [weak self] in self?.controls.toggleStatistics() }
        }
        if args.contains("--debug-playlist") {
            DispatchQueue.main.asyncAfter(deadline: .now() + 4) { [weak self] in self?.controls.togglePlaylist() }
        }
        if let degrees = value("--debug-rotate").flatMap(Int.init) {
            DispatchQueue.main.asyncAfter(deadline: .now() + 4) { [weak self] in self?.controls.rotateVideo(degrees) }
        }
        if let points = value("--debug-ab")?.split(separator: ",").compactMap({ Double($0) }), points.count == 2 {
            for (step, at) in points.enumerated() {
                DispatchQueue.main.asyncAfter(deadline: .now() + 3 + Double(step) * 1.5) { [weak self] in
                    self?.controller?.seek(to: at, precision: .exact)
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.7) { self?.controls.cycleAbLoop() }
                }
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 7) { [weak self] in self?.controller?.togglePause() }
        }
        #endif
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    /// The photo editor asks about unsaved changes first, then the file conversion about a batch that would stop; the
    /// app then quits by itself when the user agrees.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if shutDown { return .terminateNow }
        // This answer has to reach AppKit before the app is asked to quit again, so the closures take another turn.
        let again = { DispatchQueue.main.async { NSApp.terminate(nil) } }
        // With nothing unsaved the editor just closes, and a log out must not stop for it.
        let editorAsks = controls?.leaveEditor(for: again) == true && controls?.isEditing == true
        guard editorAsks || controls?.createdConvert?.holdsQuit(then: again) == true else { return .terminateNow }
        NSApp.activate()
        return .terminateCancel
    }

    func applicationWillTerminate(_ notification: Notification) {
        dropPendingOpen()
        sleepInhibitor.release()
        nowPlaying?.shutdown()
        shutdownPlayer()
        flushFiles()
    }

    /// The settings and the audio width are written in the background; the last change must be on disk before the app ends.
    func flushFiles() {
        AppSettingsFile.flush()
        audioWidth.flush()
        audioPanelHeight.flush()
    }

    func applicationDockMenu(_ sender: NSApplication) -> NSMenu? { nowPlaying?.dockMenu() }

    /// Files from Finder, `open -a Lanterna file` and drops on the Dock icon. The first one opens;
    /// a later one replaces it in the same window.
    func application(_ application: NSApplication, open urls: [URL]) {
        guard let request = MediaFiles.request(from: urls) else { return }
        open(request)
        // Activating the app leaves a minimised window in the Dock. Before the window exists there is nothing to raise.
        if window?.isMiniaturized == true {
            window.deminiaturize(nil)
            window.makeKeyAndOrderFront(nil)
        }
    }

    // MARK: Window and player

    private func buildWindow() {
        window = PlayerWindow()
        window.delegate = self
        let root = DropView(frame: window.contentLayoutRect)
        root.onDrop = { [weak self] urls in self?.openDropped(urls) }
        // Over the panel of the file conversion a drop is added to its list, and the drag says what it takes.
        root.panelTakes = { [weak self] point, urls in
            guard let convert = self?.controls?.createdConvert, convert.covers(point) else { return nil }
            return convert.takes(urls)
        }
        root.onPanelDrop = { [weak self] urls in self?.controls?.createdConvert?.drop(urls) }
        window.contentView = root
        videoView = VideoView(frame: root.bounds)
        root.addSubview(videoView)
        // The empty state sits above the video and goes away when a file plays. With a file on the
        // command line it starts hidden so the video is the first thing drawn.
        empty = EmptyStateView()
        empty.frame = root.bounds
        empty.onOpen = { [weak self] in self?.chooseFile() }
        empty.onConvert = { [weak self] in self?.controls?.showConvert() }
        empty.onOpenRecent = { [weak self] entry in self?.openRecent(entry) }
        root.addSubview(empty)
        showEmptyState(initialFile == nil)
        window.makeKeyAndOrderFront(nil)
        // The controls come after the window is on screen: they are not needed for the first frame.
        controls = ControlsController(window: window)
        controls.pictureView = videoView
        controls.startScreen = empty
        controls.view.frame = root.bounds
        root.addSubview(controls.view)
        window.onAudioWidthChosen = { [audioWidth] width in audioWidth.save(width) }
        window.rememberedPanelHeight = { [audioPanelHeight] in audioPanelHeight.height() }
        window.onAudioPanelChosen = { [audioPanelHeight] height in audioPanelHeight.save(height) }
        controls.onSettingsProgress = { [weak self] progress in self?.empty.alphaValue = SettingsLayout.emptyDim(progress: progress) }
        controls.onLanguageChanged = { [weak self] in self?.languageChanged() }
        controls.onSettingChanged = { [weak self] row in self?.settingChanged(row) }
        recent.isEnabled = { [weak self] in self?.controller?.settings?.rememberRecent ?? true }
        recent.onChange = { [weak self] in
            guard let self else { return }
            empty.setRecents(RecentRules.continueEntries(recent.entries))
        }
        recent.resume = { [weak self] position in
            self?.controller?.seekAbsolute(position)
            self?.controls.osd(Strings.resume(position))
        }
    }

    /// A setting of the panel changed and was saved.
    private func settingChanged(_ row: RowId) {
        switch row {
        case .rememberRecent:
            if controller?.settings?.rememberRecent == true {
                recent.refresh()
            } else {
                recent.clear()
                systemRecents.clear()
            }
        case .clearerDialogue: controls.clearerDialogueNotice()
        case .castAutoSearch: controls.cast.autoSearchChanged()
        case .windowSize:
            // The open video takes the new size; a model keeps the window as the user has it.
            guard controls.hasMedia, let info = controls.info, info.profile.renderer != .model else { break }
            window.refit(toVideo: info.displaySize, mode: controller?.settings?.windowSize ?? .original)
        default: break
        }
    }

    /// "Continue watching": the file starts where it was left.
    private func openRecent(_ entry: RecentEntry) {
        recent.continueWatching(entry)
        open(.single(entry.path))
    }

    /// The user picked another interface language: it applies at once, with no restart. The menu bar is built
    /// again, the window title, the empty state, the controls' accessibility names and the open panels take the
    /// new texts; context menus, the Dock menu and on-screen messages are made from `Strings` when shown.
    private func languageChanged() {
        AppLanguagePreference.apply(setting: controller?.settings?.uiLanguage)
        Strings.setLanguage(InterfaceLanguage.resolve(controller?.settings))
        menu.install()
        empty.refreshLanguage()
        controls.refreshLanguage()
        if let info = controls.info {
            let title = WindowTitle.make(mediaTitle: info.title, path: info.path)
            window.title = info.profile.session == .music ? Strings.audioWindowTitle(title: title, artist: info.artist) : title
        } else {
            window.title = Strings.appName
        }
    }

    private func playerReady(_ result: Result<Startup.Ready, Error>) {
        let ready: Startup.Ready
        switch result {
        case .success(let value): ready = value
        case .failure(let error):
            // No normal-looking empty window that ignores every file: say it, here and on each later open.
            engineFailed = true
            report("cannot start the player: \(error)", onScreen: true)
            return
        }
        Timing.mark("playerReady")
        controller = ready.controller
        ready.controller.onStartingFile = { [weak self] in self?.dropPendingOpen() }
        renderer = ready.renderer
        let nowPlaying = integratesWithSystem ? NowPlaying(controller: ready.controller) : nil
        self.nowPlaying = nowPlaying
        ready.controller.onEndOfFile = { [weak self] reason in
            guard let self else { return }
            switch reason {
            case .error:
                // An address that failed already said so, with its own message.
                if addressFailed { addressFailed = false } else { openFailed(Strings.cannotOpen) }
            case .eof:
                // The core decides whether the next file starts (or the first, when the folder repeats). The end of a file
                // that another one is about to replace decides nothing.
                if controls.hasMedia, controller?.loading != true, !controls.cast.isActive { controls.series.fileEnded() }
            case .quit: break
            }
        }
        controls.onPowerDown = { [weak self] in self?.savePowerState() }
        // Turning the picture a quarter changes its shape: the window follows, as it does when a file opens.
        controls.onLogColorsChanged = { [weak self] in self?.renderer?.logColorsChanged() }
        controls.onHoldPicture = { [weak self] in self?.renderer?.holdPicture() }
        controls.onReleasePicture = { [weak self] hold in self?.renderer?.releasePicture(hold) }
        controls.onRotated = { [weak self] info in
            guard let self else { return }
            // A picture keeps the window the way the user has it; a video takes the new shape.
            if controls.profile.imagePipeline {
                window.keepSize(forVideo: info.displaySize)
            } else {
                window.fitRotated(toVideo: info.displaySize, mode: controller?.settings?.windowSize ?? .original)
            }
        }
        ready.controller.onUserSeek = { [weak self] in self?.recent.userSeeked() }
        ready.controller.onError = { [weak self] message in self?.report(message) }
        ready.controller.onOpenRefused = { [weak self] message, notice in self?.openRefused(message, notice: notice) }
        // A model that cannot be drawn says so in words, with the normal open error text; the window never stays black and mute.
        ready.renderer.onModelFailure = { [weak self] message in
            Log.error("3D model cannot be drawn: \(message)")
            self?.controls.showError(Strings.cannotOpen)
        }
        ready.controller.onAddressError = { [weak self] message in
            guard let self else { return }
            addressFailed = true
            openFailed(message, notice: Strings.text(.addressFailed))
        }
        controls.connect(player: ready.controller)
        // A photo with a gain map is shown in HDR when the screen can: the player is told the screen when such a
        // photo loads and whenever the screen changes; the renderer follows the picture it swaps in.
        ready.controller.onHdrPicture = { [weak self] shown in self?.renderer?.hdrPictureChanged(shown: shown) }
        videoView.onScreenChange = { [weak self] in self?.syncHdrScreen(for: self?.controls.info) }
        // The controls own `onState`; Now Playing listens after them.
        let controlsHandler = ready.controller.onState
        ready.controller.onState = { [weak self, weak nowPlaying] state in
            controlsHandler?(state)
            // Next and previous follow what the bar offers: the repeat mode and the shuffle change them mid-file.
            if let self {
                nowPlaying?.stepsChanged(hasPrevious: self.controls.canStep(forward: false), hasNext: self.controls.canStep(forward: true))
            }
            nowPlaying?.stateChanged(state)
            // Playing again: the picture moves at once, whatever was being put in place.
            if !state.paused { self?.renderer?.releasePicture(nil) }
            self?.updateSleepInhibitor()
            self?.recent.stateChanged(state)
        }
        videoView.onDraw = { [weak self] drewFrame in
            guard let self, drewFrame else { return }
            // After the frame, off this call: start-up never waits for the system integrations.
            DispatchQueue.main.async { [weak self] in self?.nowPlaying?.start() }
            guard self.measure, Timing.markFirstFrame() else { return }
            Timing.emit()
            NSApp.terminate(nil)
        }
        videoView.show(renderer: ready.renderer)
        // Last: setting it replays a file that loaded before this point, and the controls must be connected by then.
        ready.controller.onFileLoaded = { [weak self] info in
            guard let self else { return }
            addressFailed = false
            // The start screen's rows stop first, so the artwork of this file does not wait behind them.
            empty.stopThumbnails()
            let profile = info.profile
            let previous = controls.hasMedia ? controls.profile : nil
            let isModel = profile.renderer == .model
            renderer?.fileLoaded(hasVideo: profile.picture && info.videoWidth > 0, headroom: videoView.edrHeadroom)
            // A model is drawn by the layer itself, as an SDR picture whatever HDR video came before it.
            renderer?.modelShown(isModel)
            window.modelOpen = isModel
            syncHdrScreen(for: info)
            // The low-resolution preview takes over from the original: only the picture changes.
            if controls.continuesSession(with: info) {
                controls.fileLoaded(info)
                return
            }
            self.nowPlaying?.fileLoaded(info)
            self.updateSleepInhibitor()
            // A file without Picture-in-Picture leaves it, without animation: the frames below are then the window's real ones.
            window.pipAllowed = profile.pip
            if !profile.pip, window.isPip { window.leavePip(animated: false) }
            // Files with different layouts switch in the same window: the compact size and the old video size each come back.
            let compact = profile.layout == .compact
            window.setLayout(
                profile.layout,
                rememberedWidth: compact ? audioWidth.width() : nil)
            // After leaving the compact window the previous video frame is back, so the size rule applies to it.
            // A model keeps the window as it is (the full window the user has, or the full size after the compact audio
            // window): no size is derived from it.
            if !compact && !isModel {
                let mode = controller?.settings?.windowSize ?? .original
                // A fit still waiting after the compact window (fullscreen, zoomed) is owed to the next file too.
                let fromCompact = previous?.layout == .compact || window.deferredFit?.forced == true
                // The labels are the core's: a picture replacing a picture keeps the window, and coming out of the compact
                // window always sizes it.
                if shouldFitWindow(
                    enteringImage: profile.imagePipeline, wasImage: previous?.imagePipeline == true, fromAudio: fromCompact,
                    windowSize: mode, userShaped: window.userResized)
                {
                    window.fit(toVideo: info.displaySize, mode: mode, afterCompact: fromCompact)
                } else {
                    // A window the user shaped (Custom) or one picture after another keeps its size; only its shape is learned.
                    window.keepSize(forVideo: info.displaySize)
                }
            } else if isModel {
                window.deferredFit = nil
            }
            let title = WindowTitle.make(mediaTitle: info.title, path: info.path)
            window.title = profile.session == .music ? Strings.audioWindowTitle(title: title, artist: info.artist) : title
            showEmptyState(false, pictureless: !profile.picture && !isModel)
            controls.fileLoaded(info)
            loadCover(info)
            if !measure { recent.fileLoaded(info) }
            noteRecent(info.path, history: profile.history)
        }
        if let error = ready.openError {
            if case LanternaError.UnsupportedRaw(let maker) = error {
                openFailed("\(error)", notice: Strings.unsupportedRaw(maker))
            } else if let refusal = PlayerController.modelRefusal(error) {
                openFailed(refusal.log, notice: refusal.notice)
            } else {
                openFailed("\(Strings.cannotOpen): \(error)")
            }
        }
        if let file = pendingFile { open(file) }
        if let notice = startupNotice {
            startupNotice = nil
            controls.osd(notice, severity: .warning)
        }
        if !measure { recent.refresh() }
    }

    /// Tells the player the screen when the open picture has a gain map. Nothing otherwise: the player keeps the
    /// last screen it was told and only uses it for such a photo, so the next one tells it again.
    private func syncHdrScreen(for info: MediaInfo?) {
        guard info?.image?.hdr == true else { return }
        controller?.setHdrScreen(HDRPolicy.hdrScreen(headroom: videoView.edrHeadroom, floatFormat: renderer?.canShowEDR ?? false))
    }

    /// Errors go to stderr; the ones the user must see also appear in the on-screen pill (no modal alerts).
    private func report(_ message: String, onScreen: Bool = false) {
        Log.error(message)
        if onScreen { controls?.showError(Strings.text(.errorEngine)) }
    }

    /// The renderer must be freed with the GL context current, before the player is shut down.
    private func shutdownPlayer() {
        guard !shutDown else { return }
        shutDown = true
        controls?.createdPhotoEdit?.abandon()
        controls?.createdConvert?.shutdown()
        // A TV that is being cast to is stopped first (a few seconds at most).
        controls?.stopSubtitleSync()
        controls?.series.closeIntro()
        // Phones are disconnected and the link stops working before the app goes.
        controls?.createdPhoneRemote?.shutdown()
        controls?.cast.shutdown()
        controls?.speech.shutdown()
        remember()
        if !measure { recent.finish(with: controller?.currentState()) }
        ThumbnailService.shared.shutdown()
        renderer?.detach()
        controller?.shutdown()
    }

    /// The computer is about to suspend or shut down: what a quit would save is saved now, and the app goes on.
    private func savePowerState() {
        remember()
        controller?.player?.saveResumeNow()
        if !measure { recent.saveNow(with: controller?.currentState()) }
        flushFiles()
    }

    /// Keeps the window frame and the volume for the next launch (a `--measure` run leaves them alone).
    private func remember() {
        guard !measure, let settings = controller?.settings else { return }
        WindowMemory.save(settings: settings, volume: controller?.currentState()?.volume, window: window.rememberedGeometry)
    }
}
