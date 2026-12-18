import AppKit
import LanternaCore

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private let initialFile: String?
    private let measure: Bool
    private var window: PlayerWindow!
    private var videoView: VideoView!
    private var controls: ControlsController!
    private var empty: EmptyStateView!
    private var menu: MainMenu!
    private var input: InputController!
    private var controller: PlayerController?
    private var renderer: (any VideoRenderer)?
    private var nowPlaying: NowPlaying?
    private let covers = CoverArtLoader()
    private let startup: Startup
    private var pendingFile: String?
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
        menu = MainMenu(
            window: window, controls: controls, player: { [weak self] in self?.controller },
            openFile: { [weak self] in self?.chooseFile() }, openPath: { [weak self] in self?.open($0) })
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
        sessionEnd = SessionEnd { [weak self] in self?.shutdownPlayer() }
        sessionEnd?.install()
        #if DEBUG
        // `--debug-shortcuts`: opens the shortcuts panel once the window is up, to check how it looks.
        if CommandLine.arguments.contains("--debug-shortcuts") {
            DispatchQueue.main.asyncAfter(deadline: .now() + 2.5) { [weak self] in self?.controls.toggleShortcuts() }
        }
        #endif
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationWillTerminate(_ notification: Notification) {
        nowPlaying?.shutdown()
        shutdownPlayer()
    }

    func applicationDockMenu(_ sender: NSApplication) -> NSMenu? { nowPlaying?.dockMenu() }

    /// Files from Finder, `open -a Lanterna file` and drops on the Dock icon. The first one opens;
    /// a later one replaces it in the same window.
    func application(_ application: NSApplication, open urls: [URL]) {
        guard let url = MediaFiles.pick(from: urls) else { return }
        if controller == nil {
            pendingFile = url.path
        } else {
            open(url.path)
        }
    }

    // MARK: Window and player

    private func buildWindow() {
        window = PlayerWindow()
        window.delegate = self
        let root = DropView(frame: window.contentLayoutRect)
        root.onDrop = { [weak self] urls in self?.openDropped(urls) }
        window.contentView = root
        videoView = VideoView(frame: root.bounds)
        root.addSubview(videoView)
        // The empty state sits above the video and goes away when a file plays. With a file on the
        // command line it starts hidden so the video is the first thing drawn.
        empty = EmptyStateView()
        empty.frame = root.bounds
        empty.onOpen = { [weak self] in self?.chooseFile() }
        root.addSubview(empty)
        showEmptyState(initialFile == nil)
        window.makeKeyAndOrderFront(nil)
        // The controls come after the window is on screen: they are not needed for the first frame.
        controls = ControlsController(window: window)
        controls.view.frame = root.bounds
        root.addSubview(controls.view)
        window.onAudioWidthChosen = { width in
            do {
                try AudioWidthStore.save(width, to: URL(fileURLWithPath: defaultDirs().configDir, isDirectory: true))
            } catch {
                Log.error("cannot save the audio width: \(error)")
            }
        }
        controls.onSettingsProgress = { [weak self] progress in self?.empty.alphaValue = SettingsLayout.emptyDim(progress: progress) }
        controls.onLanguageChanged = { [weak self] in self?.languageChanged() }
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
            window.title = info.kind == .audio ? Strings.audioWindowTitle(title: title, artist: info.artist) : title
        } else {
            window.title = Strings.appName
        }
    }

    private func playerReady(_ result: Result<Startup.Ready, Error>) {
        let ready: Startup.Ready
        switch result {
        case .success(let value): ready = value
        case .failure(let error):
            report("cannot start the player: \(error)")
            return
        }
        Timing.mark("playerReady")
        controller = ready.controller
        renderer = ready.renderer
        let nowPlaying = NowPlaying(controller: ready.controller)
        self.nowPlaying = nowPlaying
        ready.controller.onFileLoaded = { [weak self] info in
            guard let self else { return }
            let audio = info.kind == .audio
            renderer?.fileLoaded(hasVideo: !audio && info.videoWidth > 0, headroom: videoView.edrHeadroom)
            // The low-resolution preview takes over from the original: only the picture changes.
            if controls.continuesSession(with: info) {
                controls.fileLoaded(info)
                return
            }
            self.nowPlaying?.fileLoaded(info)
            // Audio and video switch in the same window: the compact size and the old video size each come back.
            window.setAudio(audio, rememberedWidth: audio ? AudioWidthStore.load(from: URL(fileURLWithPath: defaultDirs().configDir, isDirectory: true)) : nil)
            // After leaving the audio window the previous video frame is back, so the size rule applies to it.
            if !audio {
                window.fit(
                    toVideo: NSSize(width: CGFloat(info.videoWidth), height: CGFloat(info.videoHeight)),
                    mode: controller?.settings?.windowSize ?? .original, isAudio: false)
            }
            let title = WindowTitle.make(mediaTitle: info.title, path: info.path)
            window.title = audio ? Strings.audioWindowTitle(title: title, artist: info.artist) : title
            showEmptyState(false, audio: audio)
            controls.fileLoaded(info)
            loadCover(info)
            noteRecent(info.path)
        }
        ready.controller.onEndOfFile = { [weak self] reason in
            if case .error = reason { self?.openFailed(Strings.cannotOpen) }
        }
        ready.controller.onError = { [weak self] message in self?.report(message) }
        controls.connect(player: ready.controller)
        // The controls own `onState`; Now Playing listens after them.
        let controlsHandler = ready.controller.onState
        ready.controller.onState = { [weak nowPlaying] state in
            controlsHandler?(state)
            nowPlaying?.stateChanged(state)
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
        if let error = ready.openError { openFailed("\(Strings.cannotOpen): \(error)") }
        if let file = pendingFile { open(file) }
    }

    /// An audio file's cover comes after the file: the window and the system's Now Playing both show it. A video
    /// (or a file without a cover) leaves them as they are.
    private func loadCover(_ info: MediaInfo) {
        covers.cancel()
        guard info.kind == .audio else { return }
        let path = info.path
        covers.load(path: path) { [weak self] image in
            self?.controls.setCover(image)
            self?.nowPlaying?.coverReady(image, path: path)
        }
    }

    private func open(_ path: String) {
        do {
            try controller?.open(path)
        } catch {
            openFailed("\(Strings.cannotOpen): \(error)")
        }
    }

    /// Adds the file to the recent list (File > Apri recenti, the Dock and Finder). Not before the first
    /// frame: start-up does not wait for it. A `--measure` run leaves the list alone.
    private func noteRecent(_ path: String) {
        guard !measure else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { SystemRecentStore().note(URL(fileURLWithPath: path)) }
    }

    /// The file cannot be played: the window goes back to the empty state with the error pill, no alert.
    private func openFailed(_ message: String) {
        Log.error(message)
        window.title = Strings.appName
        nowPlaying?.mediaCleared()
        covers.cancel()
        window.setAudio(false)
        controls.mediaFailed()
        showEmptyState(true)
        controls.showError(Strings.cannotOpen)
    }

    /// The empty state replaces the video while nothing plays.
    private func showEmptyState(_ visible: Bool, audio: Bool = false) {
        empty.isHidden = !visible
        // No picture for audio: mpv draws nothing, and the controls view shows the cover.
        videoView.isHidden = visible || audio
    }

    private func openDropped(_ urls: [URL]) {
        guard let url = MediaFiles.pick(from: urls) else { return }
        if controller == nil { pendingFile = url.path } else { open(url.path) }
        window.makeKeyAndOrderFront(nil)
    }

    /// Errors go to stderr; the ones the user must see also appear in the on-screen pill (no modal alerts).
    private func report(_ message: String, onScreen: Bool = false) {
        Log.error(message)
        if onScreen { controls?.showError(Strings.cannotOpen) }
    }

    /// The renderer must be freed with the GL context current, before the player is shut down.
    private func shutdownPlayer() {
        guard !shutDown else { return }
        shutDown = true
        // A TV that is being cast to is stopped first (a few seconds at most).
        controls?.cast.shutdown()
        remember()
        renderer?.detach()
        controller?.shutdown()
    }

    /// Keeps the window frame and the volume for the next launch (a `--measure` run leaves them alone).
    private func remember() {
        guard !measure, let settings = controller?.settings else { return }
        WindowMemory.save(settings: settings, volume: controller?.currentState()?.volume, window: window.rememberedGeometry)
    }

    // MARK: NSWindowDelegate

    func windowWillEnterFullScreen(_ notification: Notification) {
        window.noteWillEnterFullScreen()
    }

    func windowDidExitFullScreen(_ notification: Notification) {
        window.noteDidExitFullScreen()
    }

    func windowWillStartLiveResize(_ notification: Notification) {
        window.noteUserResize()
    }

    func windowDidEndLiveResize(_ notification: Notification) {
        window.noteDidEndLiveResize()
    }

    func windowDidResize(_ notification: Notification) {
        window.noteFrameChanged()
    }

    func windowDidMove(_ notification: Notification) {
        window.noteFrameChanged()
    }

    // MARK: Actions

    /// The open panel (⌘O and the button). Not modal, so playback keeps running behind it.
    private func chooseFile() {
        let panel = NSOpenPanel()
        panel.message = Strings.openPanelMessage
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        let chooser = FilterPopUp(panel: panel)
        panel.accessoryView = chooser.view
        panel.isAccessoryViewDisclosed = true
        panel.begin { [weak self] response in
            _ = chooser
            guard response == .OK, let url = panel.url else { return }
            self?.open(url.path)
        }
    }
}

/// The open panel's "file type" menu: all media, video, audio, every file. Native panels offer such a menu as an
/// accessory view; choosing an entry changes which files the panel lets through.
final class FilterPopUp: NSObject {
    let view: NSView
    private let button = NSPopUpButton(frame: .zero, pullsDown: false)
    private unowned let panel: NSOpenPanel

    init(panel: NSOpenPanel) {
        self.panel = panel
        let label = NSTextField(labelWithString: Strings.openFilterLabel)
        button.addItems(withTitles: MediaFiles.Filter.allCases.map(\.title))
        let container = NSStackView(views: [label, button])
        container.orientation = .horizontal
        container.spacing = 8
        container.edgeInsets = NSEdgeInsets(top: 8, left: 0, bottom: 8, right: 0)
        view = container
        super.init()
        button.target = self
        button.action = #selector(changed)
        changed()
    }

    @objc private func changed() {
        let filter = MediaFiles.Filter.allCases[max(button.indexOfSelectedItem, 0)]
        panel.allowedContentTypes = filter.contentTypes
    }
}

/// The content view: accepts files dropped anywhere on the window, in every state, and shows a thin
/// amber outline while a drag is over it.
final class DropView: NSView {
    var onDrop: (([URL]) -> Void)?
    private let outline = CALayer()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.backgroundColor = Theme.background.cgColor
        outline.borderColor = Theme.warm.faded(0.5).cgColor
        outline.borderWidth = 2
        outline.cornerRadius = 12
        outline.opacity = 0
        layer?.addSublayer(outline)
        registerForDraggedTypes([.fileURL])
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Compact, the window floats over other apps: the click that would only bring Lanterna forward
    /// pauses, drags or presses a button at once.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { (window as? PlayerWindow)?.isPip ?? false }

    override func layout() {
        super.layout()
        withoutActions { outline.frame = bounds.insetBy(dx: 8, dy: 8) }
    }

    private func files(_ info: NSDraggingInfo) -> [URL] {
        (info.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]) ?? []
    }

    private func highlight(_ on: Bool) {
        CATransaction.begin()
        CATransaction.setAnimationDuration(Theme.hoverAnim)
        outline.opacity = on ? 1 : 0
        CATransaction.commit()
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        guard MediaFiles.pick(from: files(sender)) != nil else { return [] }
        highlight(true)
        return .copy
    }

    override func draggingExited(_ sender: NSDraggingInfo?) { highlight(false) }
    override func draggingEnded(_ sender: NSDraggingInfo) { highlight(false) }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        highlight(false)
        let urls = files(sender)
        guard MediaFiles.pick(from: urls) != nil else { return false }
        onDrop?(urls)
        return true
    }
}
