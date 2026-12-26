import AppKit
import LanternaCore

/// File conversion in the window: the core's converter and its panel, what the user asked for, the wake-ups of its
/// threads, keeping the Mac awake, drops, and the question before quitting. Everything here is on the main thread.
final class ConvertController: NSObject {
    private unowned let controls: ControlsController
    /// Made when the panel is first opened: the start of the app does nothing for the conversion.
    private var converter: Converter?
    private var bridge: ConvertHostBridge?
    /// Held while a batch runs.
    private var awake: NSObjectProtocol?
    /// A wake-up waits for the next frame.
    private var waiting = false
    /// The question about quitting during a batch is on screen.
    private var asking = false
    /// The user agreed to stop the batch and quit.
    private var agreed = false
    /// The panel was opened on the start screen, whose button takes the focus back.
    private var fromStart = false
    /// The open panel already said that the destination cannot be written.
    private var refusedSaid = false
    /// The picker on screen: there is one at a time.
    private var shownPicker: NSOpenPanel?

    init(controls: ControlsController) {
        self.controls = controls
        super.init()
    }

    private var window: PlayerWindow { controls.window }

    /// The panel while it is shown.
    var panel: ConvertPanelView? {
        guard let settings = controls.settingsPanel, settings.convertOpen else { return nil }
        return settings.convertPanel
    }

    var isAwake: Bool { awake != nil }

    /// A batch runs or is about to: the sleep timer's shutdown waits for it.
    var batchBusy: Bool { converter?.busy() ?? false }

    private func session() -> Converter? {
        if let converter { return converter }
        guard let settings = controls.player?.settings else { return nil }
        let bridge = ConvertHostBridge(owner: self)
        let cache = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("Lanterna")
        Strings.handOverTexts()
        let made = Converter(
            libmpvPath: LibMpv.path, ffmpegPath: FfmpegLocator.find(), cacheDir: cache.path, settings: settings, host: bridge)
        self.bridge = bridge
        converter = made
        return made
    }

    // MARK: The panel

    /// The menu entry and the button of the start screen.
    func show() {
        guard !window.isPip, panel == nil else { return }
        if controls.leaveEditor(for: { [weak self] in self?.show() }) { return }
        controls.closeGear()
        guard let converter = session() else { return }
        let overlay = controls.overlay()
        let current = controls.hasMedia ? controls.info?.path : nil
        fromStart = controls.startScreen.map { !$0.isHidden } ?? false
        refusedSaid = false
        Strings.handOverTexts()
        converter.open(current: current, height: Double(overlay.convertHeight), keyboard: false)
        guard let scene = converter.scene() else { return }
        let view = overlay.openConvert(scene)
        view?.content.input = self
        soundChanged()
    }

    /// The open file or its sound track changed: the panel is told which sound is heard, the one that is converted.
    func soundChanged() {
        guard let converter, panel != nil else { return }
        converter.hear(player: controls.hasMedia ? controls.player?.player : nil)
        sync()
    }

    /// The panel left the side slot; a batch goes on. `closed` when no other panel took its place.
    func panelLeft(closed: Bool) {
        converter?.close()
        if closed, fromStart { controls.startScreen?.focusConvertButton() }
        fromStart = false
    }

    func windowResized() {
        guard panel != nil, let overlay = controls.settingsPanel else { return }
        converter?.setHeight(height: Double(overlay.convertHeight))
        sync()
    }

    func languageChanged() {
        guard let converter else { return }
        Strings.handOverTexts()
        converter.textsChanged()
        sync()
    }

    /// A key while the panel is open. Returns whether the panel took it.
    func handleKey(_ event: NSEvent) -> Bool {
        guard let converter, panel != nil,
            let key = ConvertRules.key(keyCode: event.keyCode, shift: event.modifierFlags.contains(.shift))
        else { return false }
        let input = converter.key(key: key, repeating: event.isARepeat)
        guard input.taken else { return false }
        perform(input.action)
        return true
    }

    /// Hands the session as it is now to the panel and to what follows it.
    private func sync() {
        guard let converter else { return }
        playbackChanged()
        hold(converter.running())
        // What was agreed holds for the batch it was asked about.
        if !converter.busy() { agreed = false }
        guard let panel, let scene = converter.scene() else { return }
        panel.show(scene)
        let refused = scene.blocks.contains { $0.id == "block CannotWrite" }
        if refused, !refusedSaid { Announcer.say(Strings.text(.convertCannotWrite), from: panel) }
        refusedSaid = refused
    }

    private func perform(_ action: ConvertAction?) {
        keep()
        switch action {
        case nil: break
        case .close?: controls.settingsPanel?.close()
        case .addFiles?: pickFiles()
        case .addFolder?: pickFolders()
        case .chooseFolder(let start)?: pickTarget(start: start)
        case .showFolder(let path)?: showInFolder(path)
        }
        sync()
    }

    /// Saves the choices and the destination when they changed.
    private func keep() {
        guard let converter, let player = controls.player, let before = player.settings else { return }
        let now = converter.keep(settings: before)
        if now != before { player.updateSettings(now) }
    }

    // MARK: The pickers

    private func pickFiles() {
        let picker = NSOpenPanel()
        picker.message = Strings.text(.convertAddFiles)
        picker.allowsMultipleSelection = true
        picker.canChooseDirectories = false
        let chooser = FilterPopUp(panel: picker, filters: ConvertRules.filters())
        picker.accessoryView = chooser.view
        picker.isAccessoryViewDisclosed = true
        present(picker) { [weak self] in
            _ = chooser
            self?.added { $0.add(paths: picker.urls.map(\.path)) }
        }
    }

    private func pickFolders() {
        let picker = folderPicker(.convertAddFolder)
        // It starts in the folder of the open file.
        if controls.hasMedia, let path = controls.info?.path, !SourceName.isAddress(path) {
            picker.directoryURL = URL(fileURLWithPath: path).deletingLastPathComponent()
        }
        present(picker) { [weak self] in
            self?.added { $0.addFolders(paths: picker.urls.map(\.path)) }
        }
    }

    private func pickTarget(start: String?) {
        let picker = folderPicker(.convertChooseFolder)
        picker.canCreateDirectories = true
        if let start { picker.directoryURL = URL(fileURLWithPath: start, isDirectory: true) }
        present(picker) { [weak self] in
            guard let folder = picker.url else { return }
            self?.added { $0.setFolder(path: folder.path) }
        }
    }

    /// Shows `picker` unless one is on screen already, which comes to the front then, and runs `chosen` when the user
    /// picks something.
    private func present(_ picker: NSOpenPanel, chosen: @escaping () -> Void) {
        if let shownPicker { return shownPicker.makeKeyAndOrderFront(nil) }
        shownPicker = picker
        picker.begin { [weak self] response in
            self?.shownPicker = nil
            if response == .OK { chosen() }
        }
    }

    private func folderPicker(_ title: Key) -> NSOpenPanel {
        let picker = NSOpenPanel()
        picker.message = Strings.text(title)
        picker.canChooseFiles = false
        picker.canChooseDirectories = true
        return picker
    }

    /// Something was picked or dropped.
    private func added(_ give: (Converter) -> Void) {
        guard let converter else { return }
        give(converter)
        keep()
        sync()
    }

    private func showInFolder(_ path: String) {
        // The disk is asked off the main thread.
        DispatchQueue.global(qos: .userInitiated).async {
            let target = ConvertRules.revealTarget(
                path, exists: { FileManager.default.fileExists(atPath: $0) },
                isFolder: {
                    var folder: ObjCBool = false
                    return FileManager.default.fileExists(atPath: $0, isDirectory: &folder) && folder.boolValue
                })
            DispatchQueue.main.async {
                switch target {
                case .file(let file): NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: file)])
                case .folder(let folder): NSWorkspace.shared.open(URL(fileURLWithPath: folder, isDirectory: true))
                case nil: break
                }
            }
        }
    }

    // MARK: Drops

    /// Whether `point` of the window is on the open panel.
    func covers(_ point: NSPoint) -> Bool {
        guard let panel else { return false }
        return panel.bounds.contains(panel.convert(point, from: nil))
    }

    func takes(_ urls: [URL]) -> Bool {
        converter?.takes(paths: urls.map(\.path)) ?? false
    }

    func drop(_ urls: [URL]) {
        added { $0.dropPaths(paths: urls.map(\.path)) }
    }

    // MARK: The batch

    /// A thread of the session has something: it is taken in now, or with the next frame.
    func wake() {
        guard !waiting, let converter else { return }
        guard let wait = converter.wakeWait() else { return frame() }
        waiting = true
        let timer = Timer(timeInterval: wait, repeats: false) { [weak self] _ in
            guard let self else { return }
            waiting = false
            frame()
        }
        RunLoop.main.add(timer, forMode: .common)
    }

    private func frame() {
        guard let converter else { return }
        let notices = converter.poll()
        sync()
        for notice in notices { tell(notice) }
    }

    private func tell(_ notice: ConvertNotice) {
        switch ConvertRules.place(of: notice, panelShowing: panel != nil) {
        case .shown: break
        case .spoken: Announcer.say(notice.text, from: panel)
        case .message(let warning): controls.osd(notice.text, severity: warning ? .warning : .info)
        }
    }

    /// Tells the session whether a video plays or is cast, which leaves the batch less of the computer.
    func playbackChanged() {
        converter?.setPlaying(playing: playsVideo)
    }

    /// Whether a picture moves in the window or a file is cast to a TV.
    private var playsVideo: Bool {
        if controls.cast.isActive { return true }
        guard controls.hasMedia, let info = controls.info else { return false }
        let state = controls.state
        let awake = keepAwake(
            hasMedia: true, profile: info.profile, paused: state.paused, eofReached: state.eofReached,
            slideshow: state.slideshow || state.motion)
        return awake == .display
    }

    private func hold(_ running: Bool) {
        if running, awake == nil {
            awake = ProcessInfo.processInfo.beginActivity(
                options: [.idleSystemSleepDisabled, .userInitiated], reason: "Converting files")
        } else if !running, let held = awake {
            ProcessInfo.processInfo.endActivity(held)
            awake = nil
        }
    }

    // MARK: Quitting

    /// Whether quitting, or closing the window, has to wait because a batch would stop. Asks then, and runs `then` when
    /// the user agrees.
    func holdsQuit(then: @escaping () -> Void) -> Bool {
        switch ConvertRules.closeStep(busy: converter?.busy() ?? false, agreed: agreed, asking: asking) {
        case .close: return false
        case .wait: return true
        case .ask: break
        }
        asking = true
        // Picture-in-Picture and the Dock close the window from where no sheet would be seen.
        if window.isMiniaturized { window.deminiaturize(nil) }
        window.makeKeyAndOrderFront(nil)
        let alert = MainActor.assumeIsolated { ConfirmDialog.makeAlert(Strings.text(.convertCloseQuestion), buttons: .yesNo) }
        alert.beginSheetModal(for: window) { [weak self] response in
            guard let self else { return }
            asking = false
            guard response == .alertFirstButtonReturn else { return }
            agreed = true
            converter?.cancel()
            sync()
            then()
        }
        return true
    }

    /// A log out or shut down: a batch is given up without asking, so that nothing holds the session.
    func giveUp() {
        // The question holds the end of the app, also when its batch has ended meanwhile.
        if asking, let sheet = window.attachedSheet { window.endSheet(sheet) }
        guard converter?.busy() == true else { return }
        agreed = true
        // The app removes the unfinished file as it ends. Should it go on after all, the batch ends as a stopped one,
        // and says so.
        converter?.cancel()
        sync()
    }

    /// The app ends: a batch is cancelled and its unfinished file removed, and nothing is asked of the session again.
    func shutdown() {
        converter?.shutdown()
        converter = nil
        bridge = nil
        hold(false)
    }
}

extension ConvertController: ConvertPanelInput {
    func panelPointerMoved(to point: CGPoint, inside: Bool) {
        if converter?.pointerMove(x: point.x, y: point.y, inside: inside) == true { sync() }
    }

    func panelPressed(at point: CGPoint) {
        converter?.pointerDown(x: point.x, y: point.y)
        sync()
    }

    func panelReleased(at point: CGPoint) {
        perform(converter?.pointerUp(x: point.x, y: point.y))
    }

    func panelScrolled(by points: CGFloat) {
        converter?.wheel(delta: points)
        sync()
    }

    func press(part: String) -> Bool {
        guard let input = converter?.press(id: part), input.taken else { return false }
        perform(input.action)
        return true
    }

    func focus(part: String) -> Bool {
        guard converter?.focusPart(id: part) == true else { return false }
        sync()
        return true
    }
}

/// What the core's converter asks of the app: the height of its texts, and a call on the main thread when its threads
/// have something. It holds the controller weakly: nothing reaches a window that is gone.
final class ConvertHostBridge: ConvertHost, @unchecked Sendable {
    private weak var owner: ConvertController?

    init(owner: ConvertController) {
        self.owner = owner
    }

    func noteHeight(text: String, width: Double) -> Double {
        Double(PhotoEditText.noteHeight(text, width: CGFloat(width)))
    }

    func changed() {
        DispatchQueue.main.async { [weak self] in self?.owner?.wake() }
    }
}
