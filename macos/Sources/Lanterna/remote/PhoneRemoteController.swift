import AppKit
import LanternaCore

/// Playback ▸ Phone remote control…: lets a phone on the home network open a page in its browser and control the
/// player. Port of `windows/src/phone_remote.rs`. The core owns the server, the page, the pairing code and the
/// protocol (`PhoneRemote` in the bridge); this class owns the session: it starts and stops it, keeps the phone's
/// picture of the player in step, and runs what a phone asks through the same paths as the keyboard and the bar.
///
/// Nothing exists, and nothing listens on the network, until the user opens the panel for the first time. Main thread
/// only, except `Watcher` (called from the server's threads, hops to the main thread) and the two queues.
final class PhoneRemoteController {
    unowned let controls: ControlsController
    /// The bridge object: made the first time the remote is switched on.
    private(set) var remote: PhoneRemote?
    /// The running session; `nil` while the remote is off or still starting.
    private(set) var session: PhoneSession?
    /// The phones connected now, by address.
    private(set) var clients: [String] = []
    /// Starting and stopping bind and close sockets: they run here, one after the other, never on the main thread
    /// (the app waits for the last stop only when it quits).
    private let sessions = DispatchQueue(label: "lanterna.phone-remote.sessions", qos: .userInitiated)
    /// Makes the thumbnail for the phones (it can take seconds).
    private let thumbnails = DispatchQueue(label: "lanterna.phone-remote.thumbnails", qos: .utility)
    private let pictures = PictureSource()
    /// Every start and stop changes it: a start that finishes after a stop belongs to nothing.
    private var generation = 0
    private var starting = false
    private var timer: Timer?
    /// The file the phones are told about (`ControlsController.loadID`), and the revision they know it by.
    private var shownLoad: Int?
    private var revision: UInt64 = 0
    private var thumbnailRequested = false
    private var finished = false
    #if DEBUG
    /// Serves this Mac's own browser only (127.0.0.1): the tests use it so they do not depend on the network.
    var thisMacOnly = false
    #endif
    /// Whether the question before a start is on screen.
    private(set) var asking = false
    /// Asks the user, in a sheet on the window, whether phones may control Lanterna; calls `answer` with the reply on
    /// the main thread. The tests answer without a sheet.
    var ask: (_ answer: @escaping (Bool) -> Void) -> Void = { _ in }

    /// How often the phones get the player's state while at least one is connected.
    static let interval: TimeInterval = 0.1

    init(controls: ControlsController) {
        self.controls = controls
        ask = { [weak self] answer in
            guard self != nil else { return answer(false) }
            MainActor.assumeIsolated {
                let alert = ConfirmDialog.makeAlert(Strings.text(.remoteConsent), buttons: .okCancel)
                alert.beginSheetModal(for: controls.window) { answer($0 == .alertFirstButtonReturn) }
            }
        }
    }

    var isOn: Bool { session != nil }
    var isStarting: Bool { starting }
    /// Whether the once-every-100-ms refresh runs (only while a phone is connected).
    var isPolling: Bool { timer != nil }
    var panelOpen: Bool { controls.settingsPanel?.remoteOpen ?? false }

    // MARK: Switching on and off

    /// The menu item: opens the panel, switching the remote on first when it is off.
    func open() {
        guard !finished, !controls.window.isPip else { return }
        if session != nil { return showPanel() }
        guard !starting, !asking, controls.window.attachedSheet == nil else { return }
        // Before anything listens, each time a session starts: anyone with the link controls playback.
        asking = true
        generation += 1
        let mine = generation
        ask { [weak self] agreed in
            guard let self, mine == generation, asking, !finished else { return }
            asking = false
            if agreed { begin(generation: mine) }
        }
    }

    private func begin(generation mine: Int) {
        starting = true
        let remote = ensureRemote()
        let page = PhoneRemotePage.make()
        #if DEBUG
        let loopback = thisMacOnly
        #else
        let loopback = false
        #endif
        sessions.async { [weak self] in
            let result = Result { try remote.start(page: page, thisMacOnly: loopback) }
            DispatchQueue.main.async { self?.started(result, generation: mine) }
        }
    }

    private func ensureRemote() -> PhoneRemote {
        if let remote { return remote }
        let watcher = Watcher()
        let created = PhoneRemote(observer: watcher)
        watcher.owner = self
        remote = created
        return created
    }

    private func started(_ result: Result<PhoneSession, Error>, generation mine: Int) {
        // Turned off, or the app quit, while the socket was being opened: the session is closed already or about to be.
        guard mine == generation, starting, !finished else { return }
        starting = false
        switch result {
        case .success(let new):
            session = new
            clients = []
            shownLoad = nil
            refresh()
            showPanel()
        case .failure(let error):
            Log.error("phone remote could not start: \(error)")
            controls.osd(Strings.text(.remoteFailed), severity: .error)
        }
    }

    /// "Turn off", and the end of the session when the window goes: the link stops working at once, the phones are
    /// disconnected, and the next time starts with a new code.
    func stop() {
        generation += 1
        starting = false
        asking = false
        guard let remote else { return }
        let wasOn = session != nil
        session = nil
        clients = []
        stopPolling()
        shownLoad = nil
        thumbnailRequested = false
        // Behind any start that is still running, so a stop is never overtaken.
        sessions.async { remote.stop() }
        if wasOn, panelOpen { controls.settingsPanel?.close() }
    }

    /// The app is quitting: the same, but it waits until the sockets are closed.
    func shutdown() {
        guard !finished else { return }
        stop()
        finished = true
        if let remote { sessions.sync { remote.stop() } }
    }

    // MARK: Panel

    func rows() -> [SettingsRow] {
        guard let session else { return [] }
        return PhoneRemoteRows.make(address: session.address, code: session.code, qr: session.qr, clients: clients)
    }

    private func showPanel() {
        guard session != nil, !controls.window.isPip else { return }
        controls.closeGear()
        controls.overlay().openRemote(rows: rows())
    }

    /// A button of the panel: copy the link, or turn the remote off (which closes the panel).
    func perform(_ row: SettingsRowID) {
        switch row {
        case .remoteAddress: copyAddress()
        case .remoteStop: stop()
        default: break
        }
    }

    /// Where the link goes (tests use a pasteboard of their own).
    var pasteboard = NSPasteboard.general

    func copyAddress() {
        guard let session else { return }
        pasteboard.clearContents()
        if pasteboard.setString(session.address, forType: .string) {
            controls.osd(Strings.text(.remoteCopied))
        } else {
            Log.error("cannot copy the pairing link")
            controls.osd(Strings.text(.remoteCopyFailed), severity: .error)
        }
    }

    /// The interface language changed: the panel's rows are said again (the phones keep the page they have).
    func languageChanged() {
        guard panelOpen else { return }
        controls.settingsPanel?.refreshRemoteLanguage(rows: rows())
    }

    // MARK: Phones connecting, leaving, asking

    fileprivate func clientsChanged() {
        guard let remote, session != nil else { return }
        let now = remote.clients()
        guard now != clients else { return }
        clients = now
        if now.isEmpty { stopPolling() } else { startPolling() }
        // A phone that just connected gets the player as it is now.
        refresh()
        if panelOpen { controls.settingsPanel?.showRemote(rows: rows()) }
    }

    fileprivate func commandsReady() {
        guard let remote, session != nil else { return }
        run(remote.takeCommands())
    }

    private func startPolling() {
        guard timer == nil else { return }
        let timer = Timer(timeInterval: Self.interval, repeats: true) { [weak self] _ in self?.refresh() }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    private func stopPolling() {
        timer?.invalidate()
        timer = nil
    }

    /// Another file was loaded or failed: what phones asked for the old one is dropped, and they hear about the new one.
    func fileChanged() {
        guard let remote, session != nil else { return }
        _ = remote.takeCommands()
        refresh()
    }

    // MARK: State for the phones

    /// Sends the player's state to the phones (the core sends it on only when it changed) and asks for the
    /// thumbnail of a file the phones have not got one for yet.
    func refresh() {
        guard let remote, session != nil else { return }
        let media = controls.hasMedia && controls.info != nil
        let load = media ? controls.loadID : nil
        if load != shownLoad {
            shownLoad = load
            revision &+= 1
            thumbnailRequested = false
        }
        remote.publish(state: state(media: media), revision: revision)
        requestThumbnail(remote, media: media)
    }

    func state(media: Bool) -> PhoneState {
        let s = controls.state
        let tracks = media ? controls.info?.tracks ?? [] : []
        func list(_ kind: TrackKind) -> [PhoneTrack] {
            tracks.filter { $0.kind == kind }.map {
                PhoneTrack(id: $0.id, label: Strings.trackLabel(title: $0.title, lang: $0.lang, id: $0.id))
            }
        }
        let casting = controls.cast.isActive
        // A still picture has no time, no play or pause, no sound and no speed.
        let profile = controls.profile
        let timed = media && profile.timeline
        return PhoneState(
            title: media ? WindowTitle.make(mediaTitle: controls.info?.title, path: controls.info?.path) : "",
            media: media, canSeek: timed && s.duration > 0, position: timed ? s.position : 0, duration: timed ? s.duration : 0,
            paused: !profile.playPause || s.paused,
            volume: s.volume, muted: s.muted, volumeEnabled: profile.volume && !controls.passthroughActive, volumeMax: controls.volumeRange,
            speed: s.speed, speedEnabled: profile.speed && !casting, fullscreen: controls.window.styleMask.contains(.fullScreen),
            canFullscreen: media && profile.fullScreen, previous: media && controls.canStep(forward: false),
            next: media && controls.canStep(forward: true), audio: list(.audio), subtitles: list(.subtitle),
            audioId: s.audioTrack, subtitleId: s.subtitleTrack, skip: media ? skipOffer() : nil)
    }

    /// The skip button the player shows now, as the phones show it.
    private func skipOffer() -> PhoneSkip? {
        switch controls.series.skipShown {
        case .hidden: nil
        case .undo: .undo
        case .offer(.intro): .intro
        case .offer(.recap): .recap
        case .offer(.credits): .credits
        case .offer(.preview): .preview
        }
    }

    // MARK: Thumbnail

    /// Whether the picture of the open file may be made: a local file always, an address only when the player says
    /// its timeline is finite (the same rule as the seek bar's preview).
    private var previewAllowed: Bool {
        guard let info = controls.info else { return true }
        return !SourceName.isAddress(info.path) || (controls.localState.addressPreview && controls.localState.path == info.path)
    }

    private func requestThumbnail(_ remote: PhoneRemote, media: Bool) {
        guard media, !thumbnailRequested, !clients.isEmpty, previewAllowed, let info = controls.info else { return }
        thumbnailRequested = true
        let wanted = revision
        let path = info.path
        let artwork = info.profile.artwork
        let secs = max(info.duration * 0.1, 0)
        thumbnails.async { [pictures] in
            guard remote.thumbnailWanted(revision: wanted), let image = pictures.image(of: path, artwork: artwork, at: secs) else { return }
            _ = remote.publishThumbnail(revision: wanted, path: image)
        }
    }
}

/// Calls from the server's threads, held weakly so that the bridge never keeps the controller alive; every call hops
/// to the main thread and takes no lock of the server's on the way.
private final class Watcher: PhoneRemoteObserver, @unchecked Sendable {
    weak var owner: PhoneRemoteController?

    func commandsReady() {
        DispatchQueue.main.async { [weak owner] in owner?.commandsReady() }
    }

    func clientsChanged() {
        DispatchQueue.main.async { [weak owner] in owner?.clientsChanged() }
    }
}

/// Makes the picture the phones show: the frame a tenth into a video, the cover of an audio file (the profile's
/// `artwork`). Touched only from the thumbnail queue.
private final class PictureSource: @unchecked Sendable {
    private var generator: ThumbnailGenerator?
    private var failed = false

    func image(of path: String, artwork: Artwork, at secs: Double) -> String? {
        if failed { return nil }
        if generator == nil {
            do {
                generator = try ThumbnailGenerator(libmpvPath: LibMpv.path, cacheDir: Self.cacheDir.path)
            } catch {
                Log.error("thumbnails unavailable for the phone remote: \(error)")
                failed = true
                return nil
            }
        }
        guard let generator else { return nil }
        do {
            switch artwork {
            case .cover: return try generator.coverArt(path: path)
            case .frame: return try generator.thumbnailAt(path: path, secs: secs)
            case .none: return nil
            }
        } catch {
            Log.error("phone remote thumbnail: \(error)")
            return nil
        }
    }

    static var cacheDir: URL {
        let base = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSTemporaryDirectory())
        return base.appendingPathComponent("Lanterna/thumbnails", isDirectory: true)
    }
}
