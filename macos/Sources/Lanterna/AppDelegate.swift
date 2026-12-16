import AppKit
import LanternaCore

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private let initialFile: String?
    private let measure: Bool
    private var window: PlayerWindow!
    private var videoView: VideoView!
    private var controls: ControlsController!
    private var controller: PlayerController?
    private var renderer: (any VideoRenderer)?
    private let startup: Startup
    private var pendingFile: String?
    private var shutDown = false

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
        buildMenu()
        // The player was started in the background by `main`; the first file (from the arguments) is
        // already opening. Only wire it to the window here.
        startup.whenReady { [weak self] result in self?.playerReady(result) }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        Timing.mark("didFinishLaunching")
        NSApp.activate()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationWillTerminate(_ notification: Notification) {
        shutdownPlayer()
    }

    /// Files from Finder, `open -a Lanterna file` and drops on the Dock icon. The first one opens;
    /// a later one replaces it in the same window.
    func application(_ application: NSApplication, open urls: [URL]) {
        guard let url = urls.first(where: { $0.isFileURL }) else { return }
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
        let root = NSView(frame: window.contentLayoutRect)
        root.wantsLayer = true
        root.layer?.backgroundColor = Theme.background.cgColor
        window.contentView = root
        videoView = VideoView(frame: root.bounds)
        root.addSubview(videoView)
        window.makeKeyAndOrderFront(nil)
        // The controls come after the window is on screen: they are not needed for the first frame.
        controls = ControlsController(window: window)
        controls.view.frame = root.bounds
        root.addSubview(controls.view)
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
        ready.controller.onFileLoaded = { [weak self] info in
            self?.window.fit(toVideo: NSSize(width: CGFloat(info.videoWidth), height: CGFloat(info.videoHeight)))
            self?.window.title = info.title ?? URL(fileURLWithPath: info.path).lastPathComponent
            self?.controls.fileLoaded(info)
        }
        ready.controller.onEndOfFile = { [weak self] reason in
            if case .error = reason { self?.report(Strings.cannotOpen, onScreen: true) }
        }
        ready.controller.onError = { [weak self] message in self?.report(message) }
        controls.connect(player: ready.controller)
        videoView.onDraw = { [weak self] drewFrame in
            guard let self, drewFrame, self.measure, Timing.markFirstFrame() else { return }
            Timing.emit()
            NSApp.terminate(nil)
        }
        videoView.show(renderer: ready.renderer)
        if let error = ready.openError { report("\(Strings.cannotOpen): \(error)", onScreen: true) }
        if let file = pendingFile { open(file) }
    }

    private func open(_ path: String) {
        do {
            try controller?.open(path)
        } catch {
            report("\(Strings.cannotOpen): \(error)", onScreen: true)
        }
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
        renderer?.detach()
        controller?.shutdown()
    }

    // MARK: NSWindowDelegate

    func windowWillStartLiveResize(_ notification: Notification) {
        window.noteUserResize()
    }

    // MARK: Actions

    @objc private func openDocument(_ sender: Any?) {
        let panel = NSOpenPanel()
        panel.message = Strings.openPanelMessage
        panel.allowedContentTypes = [.movie, .audiovisualContent]
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        open(url.path)
    }

    @objc private func showAbout(_ sender: Any?) {
        NSApp.orderFrontStandardAboutPanel(nil)
    }

    // MARK: Menu

    private func buildMenu() {
        let main = NSMenu()
        main.addItem(submenu(Strings.appName) { menu in
            menu.addItem(withTitle: Strings.about, action: #selector(showAbout(_:)), keyEquivalent: "").target = self
            menu.addItem(.separator())
            menu.addItem(withTitle: Strings.hide, action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
            menu.addItem(.separator())
            menu.addItem(withTitle: Strings.quit, action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        })
        main.addItem(submenu(Strings.fileMenu) { menu in
            menu.addItem(withTitle: Strings.open, action: #selector(openDocument(_:)), keyEquivalent: "o").target = self
            menu.addItem(withTitle: Strings.close, action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        })
        let windowMenu = submenu(Strings.windowMenu) { menu in
            menu.addItem(withTitle: Strings.minimize, action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
            menu.addItem(withTitle: Strings.zoom, action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        }
        main.addItem(windowMenu)
        NSApp.mainMenu = main
        NSApp.windowsMenu = windowMenu.submenu
    }

    private func submenu(_ title: String, _ fill: (NSMenu) -> Void) -> NSMenuItem {
        let item = NSMenuItem()
        let menu = NSMenu(title: title)
        fill(menu)
        item.submenu = menu
        return item
    }
}

