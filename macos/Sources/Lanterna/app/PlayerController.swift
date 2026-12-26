import Foundation
import LanternaCore

/// Owns the FFI player and turns its event-thread callbacks into main-thread updates.
/// State updates are coalesced: at most one delivery is pending, and it carries the latest state.
final class PlayerController: PlayerListener, @unchecked Sendable {
    /// All delivered on the main thread.
    /// Setting it delivers a file that finished loading before the handler existed (the player starts
    /// before the window does).
    var onFileLoaded: ((MediaInfo) -> Void)? {
        didSet {
            guard let handler = onFileLoaded, let info = lock.withLock({ missedFileInfo }) else { return }
            lock.withLock { missedFileInfo = nil }
            handler(info)
        }
    }
    var onState: ((PlaybackState) -> Void)?
    var onEndOfFile: ((EndReason) -> Void)?
    var onError: ((String) -> Void)?
    /// A network address could not be played (the connection, the server or the stream failed).
    var onAddressError: ((String) -> Void)?
    /// The 360 mode of the current file changed after loading (see `setProjection`).
    var onProjection: ((Projection) -> Void)?
    /// The user asked to seek (the bar, the keys, the menu, a chapter): from here on the position is real progress.
    var onUserSeek: (() -> Void)?
    /// An Insta360 file plays slowly and has no LRV preview to fall back to.
    var onSlow: (() -> Void)?
    /// A file of a selection could not be opened; the next one is on its way.
    var onSkipped: (() -> Void)?
    /// The log colour conversion remembered for the file could not be applied: (file name, reason).
    var onLogColorsGone: ((String, String) -> Void)?
    /// The player swapped the picture for its HDR rendering (true) or back to the photo's own (false).
    var onHdrPicture: ((Bool) -> Void)?
    /// The turn of a photo was written to its file (true) or could not be (false): the view stays turned.
    var onRotationSaved: ((Bool) -> Void)?
    /// The photo editor has the picture (nil) or could not read it: the live preview is ready or not coming.
    var onPhotoEditReady: ((EditFailure?) -> Void)?
    /// The photo editor wrote a picture, or could not.
    var onPhotoEditSaved: ((EditSaveEnd) -> Void)?
    /// The photo editor has nothing to edit any more: another file is open, or this one changed on the disk.
    var onPhotoEditEnded: ((EditEnd) -> Void)?
    /// The track list of the loaded file changed (a subtitle track was added or removed).
    var onTracks: (([Track]) -> Void)?
    /// A step to another file was refused because it is a 3D model the app cannot open: (line for the log, text for the
    /// screen). The file that was open stays.
    var onOpenRefused: ((String, String) -> Void)?
    /// A Blender file is being made ready in the background (true), or no longer is (it opened, failed, or another file was
    /// opened first). The file that was open stays open and plays meanwhile.
    var onPreparing: ((Bool) -> Void)?

    /// Written on the main thread at shutdown and read on the command queue: always under `lock`.
    private(set) var player: Player? {
        get { lock.withLock { storedPlayer } }
        set { lock.withLock { storedPlayer = newValue } }
    }
    private var storedPlayer: Player?
    private(set) var settings: Settings?
    /// The audio devices mpv listed last (see `audioDevices()`); guarded by `lock`.
    var audioDeviceCache: [AudioDevice] = []
    /// TV casting: while a TV is cast to, the transport commands below act on the TV, not on the local player.
    weak var cast: CastController?
    /// Generated and translated subtitles: told about every file and track list (from the player's event thread).
    var speech: SpeechUI?
    /// The synchronization of a subtitle with the audio, once it was used: told when the file or the tracks change.
    weak var subtitleSync: SubtitleSyncUI?
    var casting: CastController? { cast.flatMap { $0.isActive ? $0 : nil } }
    let lock = NSLock()
    private var pendingState: PlaybackState?
    private var deliveryScheduled = false
    private var missedFileInfo: MediaInfo?
    /// The files asked for that have not loaded or failed yet (see `OpenGate`). Guarded by `lock`.
    private var gate = OpenGate()

    /// A file the user asked for is being opened and has not loaded or failed yet. While it is true the menus grey the
    /// entries that need a settled file, like the other apps do.
    var loading: Bool { lock.withLock { gate.isLoading } }

    /// Another file of the folder or list was asked for by a step or a playlist row and has not loaded yet. Unlike
    /// `loading` it greys nothing: only the phone and the series session wait for it. Guarded by `lock`.
    private var stepFlag = false

    /// A file is being opened, or a step to another file has not loaded yet.
    var loadingOrStepping: Bool { lock.withLock { gate.isLoading || stepFlag } }

    /// A step or a playlist row was asked for.
    func beginStepping() { lock.withLock { stepFlag = true } }

    /// The step loaded, failed, was refused or changed nothing.
    func endStepping() { lock.withLock { stepFlag = false } }

    private func beginOpening() {
        changeGate { $0.began() }
        announceLoading()
    }
    private func endOpening() {
        endStepping()
        speech?.openRefused(loading: changeGate { $0.settled() })
        announceLoading()
    }
    /// The player refused a request (see `OpenGate.refusedByPlayer`). The gate changes at once, on the thread that
    /// opened, so that a later request cannot have reached the player yet; `openRefused` tells the rest.
    private func gateRefusedByPlayer() { lock.withLock { gate.refusedByPlayer() } }
    private func openRefused() {
        endStepping()
        speech?.openRefused(loading: changeGate { _ in })
        announceLoading()
    }
    /// Start-up opens its file off the main thread, before there are controls to tell.
    private func announceLoading() {
        if Thread.isMainThread { onLoadingChanged?() }
    }
    /// A file was asked for, or a request ended without a file (main thread). A file that loaded needs no call:
    /// everything that depends on `loading` is set up again for it.
    var onLoadingChanged: (() -> Void)?
    /// Whether a file is still being opened after the change.
    @discardableResult
    private func changeGate(_ change: (inout OpenGate) -> Void) -> Bool {
        let loading = lock.withLock {
            change(&gate)
            return gate.isLoading
        }
        cast?.openingChanged(loading)
        return loading
    }

    /// Creates the player in render-API mode. Throws when libmpv or the data folder cannot be used.
    init() throws {
        let dirs = defaultDirs()
        let loaded = try AppSettingsFile.load(dirs: dirs)
        settings = loaded
        let cacheBase = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSTemporaryDirectory())
        let cacheDir = cacheBase.appendingPathComponent("Lanterna", isDirectory: true)
        player = try Player(
            libmpvPath: LibMpv.path, dataDir: dirs.dataDir, renderApi: true,
            mpvOptions: [], settings: loaded, listener: self, cacheDir: cacheDir.path)
    }

    #if DEBUG
    /// For tests: a controller around a player the test makes itself (it is given the controller to use as the
    /// player's listener), so a test can run the real commands without a window's renderer.
    init(settings: Settings, makePlayer: (PlayerController) throws -> Player) rethrows {
        self.settings = settings
        player = try makePlayer(self)
    }
    #endif

    /// Applies and keeps changed settings: the core re-applies what it can to the current file and the next
    /// ones (the language preferences only from the next video), and the file is written so a restart keeps them.
    func updateSettings(_ new: Settings) {
        let levelChanged = settings?.levelHorizon != new.levelHorizon
        settings = new
        speech?.settingsChanged(new)
        if levelChanged {
            NotificationCenter.default.post(name: .lanternaSphereChanged, object: nil, userInfo: ["levelHorizon": new.levelHorizon])
        }
        run("update settings") { try $0.updateSettings(settings: new) }
        AppSettingsFile.save(new)
        onSettingsChanged?()
    }

    /// Every change of the settings ends here, whoever made it (main thread).
    var onSettingsChanged: (() -> Void)?

    /// Called when a file starts by a way other than `open(_:refused:failed:)`: a step in the folder, a playlist item,
    /// the next episode. A question about another file stops waiting then.
    var onStartingFile: (() -> Void)?

    /// Asked before a step to another file, whoever asks for it (the bar, the menus, a media key): the photo editor can
    /// have changes to save. When it returns true the step waits, and the closure takes it once nothing would be lost.
    var leaveFirst: ((@escaping () -> Void) -> Bool)?

    /// Opens a file before the window exists (start-up, on its own thread): nothing plays yet, so nothing
    /// has to be kept when it fails.
    func open(_ request: MediaFiles.OpenRequest) throws {
        beginOpening()
        lock.withLock { gate.sent() }
        do { try openNow(request) } catch {
            gateRefusedByPlayer()
            openRefused()
            throw error
        }
    }

    private func openNow(_ request: MediaFiles.OpenRequest) throws {
        switch request {
        case .single(let path): try player?.open(path: path)
        case .playlist(let paths): try player?.openFiles(paths: paths)
        }
    }

    /// Opens a request from the window. The checks that can refuse it (a folder, a vanished path) and the
    /// load itself run on the command queue, never on the main thread: a slow or sleeping volume must not
    /// freeze the UI. A request that is refused leaves the TV, the subtitles and the playing file alone and
    /// calls `refused`; any other failure calls `failed`. Both are called on the main thread.
    func open(
        _ request: MediaFiles.OpenRequest,
        refused: @escaping @Sendable (String) -> Void,
        unsupportedRaw: (@Sendable (String) -> Void)? = nil,
        modelRefused: (@Sendable (String, String) -> Void)? = nil,
        failed: @escaping @Sendable (String) -> Void
    ) {
        beginOpening()
        commands.async { [self] in
            if let error = MediaFiles.refusal(for: request) {
                lock.withLock { gate.sent() }
                DispatchQueue.main.async { [self] in
                    endOpening()
                    report(error, refused: refused, unsupportedRaw: unsupportedRaw, modelRefused: modelRefused, failed: failed)
                }
                return
            }
            DispatchQueue.main.async { [self] in
                // A TV keeps playing until the new file has loaded (`ControlsController.fileLoaded`), so a refused
                // open does not end the cast.
                speech?.opening()
                subtitleSync?.tracksChanged()
                commands.async { [self] in
                    lock.withLock { gate.sent() }
                    guard let player else { return DispatchQueue.main.async { [self] in endOpening() } }
                    do {
                        switch request {
                        case .single(let path): try player.open(path: path)
                        case .playlist(let paths): try player.openFiles(paths: paths)
                        }
                    } catch {
                        gateRefusedByPlayer()
                        DispatchQueue.main.async { [self] in
                            openRefused()
                            report(error, refused: refused, unsupportedRaw: unsupportedRaw, modelRefused: modelRefused, failed: failed)
                        }
                    }
                }
            }
        }
    }

    /// Tells the caller why an open did not start: a refusal (nothing changed), an unsupported camera RAW file,
    /// a 3D model it cannot read, or a failure. Main thread.
    private func report(
        _ error: Error, refused: (String) -> Void, unsupportedRaw: ((String) -> Void)?,
        modelRefused: ((String, String) -> Void)?, failed: (String) -> Void
    ) {
        // A 3D model the app cannot open: the file that plays keeps playing, and the notice says why.
        if let refusal = Self.modelRefusal(error) {
            if let modelRefused { modelRefused(refusal.log, refusal.notice) } else { refused(refusal.notice) }
            return
        }
        switch error {
        case LanternaError.UnsupportedRaw(let maker):
            if let unsupportedRaw { unsupportedRaw(maker) } else { refused(Strings.unsupportedRaw(maker)) }
        case LanternaError.OpenRefused(let message): refused(message)
        default: failed("\(error)")
        }
    }

    // MARK: Commands (never on the main thread: a command can wait for mpv)

    private let commands = DispatchQueue(label: "lanterna.commands", qos: .userInitiated)
    private var keyed: [String: @Sendable (Player) throws -> Void] = [:]

    /// Runs `body` on the command queue; failures are logged, not shown.
    func run(_ name: String, _ body: @escaping @Sendable (Player) throws -> Void) {
        commands.async { [self] in
            guard let player else { return }
            do { try body(player) } catch { Log.error("\(name): \(error)") }
        }
    }

    /// Like `run`, but a newer request with the same `key` replaces one that has not started yet: a drag
    /// sends many seeks or volumes, and only the latest matters.
    func runKeyed(_ key: String, _ body: @escaping @Sendable (Player) throws -> Void) {
        let first = lock.withLock {
            let first = keyed[key] == nil
            keyed[key] = body
            return first
        }
        guard first else { return }
        run(key) { [self] player in
            guard let latest = lock.withLock({ keyed.removeValue(forKey: key) }) else { return }
            try latest(player)
        }
    }

    /// Tells the player the screen a photo with a gain map is shown on (`nil`: it shows no HDR). The newest
    /// one wins while the command queue is busy.
    func setHdrScreen(_ screen: HdrScreen?) {
        runKeyed("hdr screen") { try $0.setHdrScreen(screen: screen) }
    }

    func togglePause() {
        if let casting { return casting.togglePause() }
        run("toggle pause") { try $0.togglePause() }
    }
    func play() {
        if let casting { return casting.play() }
        run("play") { try $0.setPaused(paused: false) }
    }
    func pause() {
        if let casting { return casting.pause() }
        run("pause") { try $0.setPaused(paused: true) }
    }
    func setMuted(_ muted: Bool) {
        if let casting { return casting.setMuted(muted) }
        run("mute") { try $0.setMuted(muted: muted) }
    }
    func setVolume(_ volume: Double) {
        if let casting { return casting.setVolume(volume) }
        runKeyed("volume") { try $0.setVolume(volume: volume) }
    }
    func seek(to seconds: Double, precision: SeekPrecision) {
        if let casting {
            // The TV jumps once, when the knob is released: the keyframe seeks of a drag stay on the bar.
            if precision == .exact { casting.seek(to: seconds) }
            return
        }
        onUserSeek?()
        runKeyed("seek") { try $0.seekAbsoluteWith(secs: seconds, precision: precision) }
    }
    func selectSubtitle(_ id: Int64?) {
        // A choice of the user: automatic translation leaves the subtitles of this file alone from now on.
        speech?.userChoseSubtitle()
        subtitleSync?.tracksChanged()
        run("subtitle track") { try $0.selectSubtitle(id: id) }
        cast?.tracksChanged()
    }
    /// Moves to the next or previous file of the folder.
    /// `play` also starts playback: mpv pauses at the end of a file, and a step made by the player itself (repeat
    /// folder) must carry on.
    func stepFile(forward: Bool, play: Bool = false) {
        if let leaveFirst, leaveFirst({ [weak self] in self?.stepFile(forward: forward, play: play) }) { return }
        onStartingFile?()
        speech?.opening()
        subtitleSync?.tracksChanged()
        beginStepping()
        run("change file") { [weak self] player in
            var changed = false
            // Without another file the one that plays goes on, also when the step fails.
            defer {
                if !changed {
                    DispatchQueue.main.async {
                        guard let self else { return }
                        self.endStepping()
                        self.speech?.openRefused(loading: self.loading)
                    }
                }
            }
            do {
                changed = forward ? try player.nextInFolder() : try player.previousInFolder()
                if changed, play { try player.setPaused(paused: false) }
            } catch {
                // A 3D model the app cannot open says why, as any file that is refused does.
                if let refusal = Self.modelRefusal(error) {
                    DispatchQueue.main.async { self?.onOpenRefused?(refusal.log, refusal.notice) }
                }
                throw error
            }
        }
    }

    /// What a refused 3D model says: the line for the log and the text for the screen. `nil` for any other error.
    static func modelRefusal(_ error: Error) -> (log: String, notice: String)? {
        switch error {
        case LanternaError.UnsupportedModel(let feature):
            return ("unsupported 3D model feature (\(feature))", Strings.modelUnsupported(feature))
        case LanternaError.InvalidModel(let message):
            return ("damaged 3D model: \(message)", Strings.text(.modelDamaged))
        default:
            return nil
        }
    }
    /// `(index, count)` of the current file in its folder (index from 0), if known.
    func folderPosition() -> (index: Int, count: Int)? {
        let pos = player?.folderPosition() ?? []
        return pos.count == 2 ? (Int(pos[0]), Int(pos[1])) : nil
    }
    /// The state as the player has it right now (for a view that attaches late).
    func currentState() -> PlaybackState? { player?.state() }

    /// Saves the position and stops the player. Detach the renderer first (see `VideoView.detach`).
    func shutdown() {
        player?.shutdown()
        player = nil
    }

    // MARK: PlayerListener (event thread)

    func onStateChanged(state: PlaybackState) {
        let schedule = lock.withLock {
            pendingState = state
            defer { deliveryScheduled = true }
            return !deliveryScheduled
        }
        guard schedule else { return }
        DispatchQueue.main.async { [self] in
            let latest = lock.withLock {
                deliveryScheduled = false
                defer { pendingState = nil }
                return pendingState
            }
            if let latest { onState?(latest) }
        }
    }

    func onFileLoaded(info: MediaInfo) {
        Timing.markLoaded()
        Timing.mark("fileLoaded")
        DispatchQueue.main.async { [self] in
            endStepping()
            changeGate { $0.loaded() }
            if let handler = onFileLoaded {
                handler(info)
            } else {
                lock.withLock { missedFileInfo = info }
            }
        }
    }

    func onEndOfFile(reason: EndReason) {
        DispatchQueue.main.async { [self] in onEndOfFile?(reason) }
    }

    func onError(message: String) {
        DispatchQueue.main.async { [self] in
            endOpening()
            onError?(message)
        }
    }

    func onAddressError(message: String) {
        DispatchQueue.main.async { [self] in
            endOpening()
            onAddressError?(message)
        }
    }

    func onPlaybackRestarted() {}

    func onFileSkipped(message: String) {
        Log.error("skipped a file of the selection: \(message)")
        DispatchQueue.main.async { [self] in onSkipped?() }
    }

    func onSlowPlayback() {
        DispatchQueue.main.async { [self] in onSlow?() }
    }

    func onLogColorsUnavailable(file: String, reason: String) {
        DispatchQueue.main.async { [self] in onLogColorsGone?(file, reason) }
    }

    func onHdrPictureChanged(shown: Bool) {
        DispatchQueue.main.async { [self] in onHdrPicture?(shown) }
    }

    func onPictureRotationSaved(written: Bool) {
        DispatchQueue.main.async { [self] in onRotationSaved?(written) }
    }

    func onEditReady(failure: EditFailure?) {
        DispatchQueue.main.async { [self] in onPhotoEditReady?(failure) }
    }

    func onEditSaved(end: EditSaveEnd) {
        DispatchQueue.main.async { [self] in onPhotoEditSaved?(end) }
    }

    func onEditEnded(reason: EditEnd) {
        DispatchQueue.main.async { [self] in onPhotoEditEnded?(reason) }
    }

    func onFilePreparing(preparing: Bool) {
        DispatchQueue.main.async { [self] in onPreparing?(preparing) }
    }

    /// A 3D model that was being made ready cannot be opened: the file that was open stays, and the notice says why.
    func onModelRefused(feature: String?) {
        let log: String
        let notice: String
        if let feature {
            log = "unsupported 3D model feature (\(feature))"
            notice = Strings.modelUnsupported(feature)
        } else {
            log = "damaged 3D model"
            notice = Strings.text(.modelDamaged)
        }
        DispatchQueue.main.async { [self] in
            endOpening()
            onOpenRefused?(log, notice)
        }
    }

    func onTracksChanged(tracks: [Track]) {
        DispatchQueue.main.async { [self] in onTracks?(tracks) }
    }

    func onProjectionChanged(projection: Projection) {
        DispatchQueue.main.async { [self] in onProjection?(projection) }
    }
}
