import AppKit
import LanternaCore

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    private let initialFile: String?
    private let measure: Bool
    private var window: PlayerWindow!
    private var videoView: VideoView!
    private var controller: PlayerController?
    private var pendingFile: String?
    private var shutDown = false

    init(initialFile: String?, measure: Bool) {
        self.initialFile = initialFile
        self.measure = measure
        super.init()
    }

    // MARK: Lifecycle

    func applicationDidFinishLaunching(_ notification: Notification) {
        buildMenu()
        buildWindow()
        startPlayer()
        NSApp.activate()
        Timing.markWindow()
        if let file = pendingFile ?? initialFile { open(file) }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationWillTerminate(_ notification: Notification) {
        shutdownPlayer()
    }

    /// Files from Finder, `open -a Lanterna file` and drops on the Dock icon. The first one opens;
    /// a later one replaces it in the same window.
    func application(_ application: NSApplication, open urls: [URL]) {
        guard let url = urls.first(where: { $0.isFileURL }) else { return }
        if controller == nil, window == nil {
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
    }

    private func startPlayer() {
        let controller: PlayerController
        do {
            controller = try PlayerController()
            try videoView.attach(player: controller.player!)
        } catch {
            report("cannot start the player: \(error)")
            return
        }
        self.controller = controller
        controller.onFileLoaded = { [weak self] info in
            self?.window.fit(toVideo: NSSize(width: CGFloat(info.videoWidth), height: CGFloat(info.videoHeight)))
            self?.window.title = info.title ?? URL(fileURLWithPath: info.path).lastPathComponent
        }
        controller.onEndOfFile = { reason in
            if case .error = reason { report(Strings.cannotOpen) }
        }
        controller.onError = { message in report(message) }
        videoView.onDraw = { [weak self] drewFrame in
            guard let self, drewFrame, self.measure, Timing.markFirstFrame() else { return }
            Timing.emit()
            NSApp.terminate(nil)
        }
    }

    private func open(_ path: String) {
        do {
            try controller?.open(path)
        } catch {
            report("\(Strings.cannotOpen): \(error)")
        }
    }

    /// The renderer must be freed with the GL context current, before the player is shut down.
    private func shutdownPlayer() {
        guard !shutDown else { return }
        shutDown = true
        videoView?.detach()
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

/// Errors go to stderr: there are no modal alerts, and the on-screen error comes with the controls.
private func report(_ message: String) {
    FileHandle.standardError.write(Data("Lanterna: \(message)\n".utf8))
}
