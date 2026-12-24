import AppKit
import LanternaCore
import MediaPlayer

/// Publishes playback to the system (Control Center, the lock screen, media keys) and serves the Dock
/// menu. The snapshot is kept up to date from the start (it is cheap); the system side starts lazily,
/// after the first frame, so it never delays the start-up.
final class NowPlaying: NSObject {
    private(set) var snapshot = MediaSnapshot()
    private weak var controller: PlayerController?
    private var started = false
    private var lastSent: NowPlayingModel.Sent?
    private var artwork: MPMediaItemArtwork?
    private var artworkGeneration = 0
    private var currentPath: String?
    private var previewAllowed = false
    private let artworkQueue = DispatchQueue(label: "lanterna.artwork", qos: .utility)

    init(controller: PlayerController) {
        self.controller = controller
        super.init()
    }

    // MARK: Fed by the app

    func fileLoaded(_ info: MediaInfo) {
        let path = info.path
        currentPath = path
        previewAllowed = false
        let pos = controller?.folderPosition()
        snapshot = MediaSnapshot(
            hasMedia: true, title: MediaSnapshot.title(mediaTitle: info.title, path: path),
            artist: info.artist, album: info.album,
            duration: info.duration, position: 0, paused: snapshot.paused, ended: false,
            speed: snapshot.speed,
            hasPrevious: pos.map { canStepInFolder(index: UInt32($0.index), count: UInt32($0.count), forward: false, repeat: .off) } ?? false,
            hasNext: pos.map { canStepInFolder(index: UInt32($0.index), count: UInt32($0.count), forward: true, repeat: .off) } ?? false,
            profile: info.profile, slideshow: false)
        artwork = nil
        lastSent = nil
        publish()
        pendingArtwork = info
        if started { requestArtwork(info) }
        // No frame is drawn for a file with a cover only: do not wait for one forever.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { [weak self] in self?.start() }
    }

    /// Whether the file before and after the current one can be played, as the bar has it (repeat mode included).
    func stepsChanged(hasPrevious: Bool, hasNext: Bool) {
        guard snapshot.hasMedia, snapshot.hasPrevious != hasPrevious || snapshot.hasNext != hasNext else { return }
        snapshot.hasPrevious = hasPrevious
        snapshot.hasNext = hasNext
    }

    func stateChanged(_ state: PlaybackState) {
        guard snapshot.hasMedia else { return }
        snapshot.position = state.position
        if state.duration > 0 { snapshot.duration = state.duration }
        snapshot.paused = state.paused
        snapshot.ended = state.eofReached
        snapshot.speed = state.speed
        // The clip of a motion photo keeps the Mac awake as a slideshow does.
        snapshot.slideshow = state.slideshow || state.motion
        // A network video is read a second time only when the core says it can be (a finite, seekable file).
        previewAllowed = state.path == currentPath && state.addressPreview
        if previewAllowed, started, let info = pendingArtwork { requestArtwork(info) }
        publish()
    }

    /// The cover of the audio file `path` was found (`nil`: it has none).
    func coverReady(_ image: CGImage?, path: String) {
        guard currentPath == path, let image else { return }
        let size = CGSize(width: image.width, height: image.height)
        artwork = MPMediaItemArtwork(boundsSize: size) { _ in NSImage(cgImage: image, size: size) }
        publish(force: true)
    }

    /// The file failed to open or was closed.
    func mediaCleared() {
        snapshot = MediaSnapshot()
        currentPath = nil
        pendingArtwork = nil
        artwork = nil
        artworkGeneration += 1
        lastSent = nil
        publish()
    }

    /// Takes the entry off the system on quit.
    func shutdown() {
        guard started else { return }
        mediaCleared()
    }

    // MARK: System side

    private var pendingArtwork: MediaInfo?

    /// Registers the remote commands; idempotent. Called after the first frame.
    func start() {
        guard !started else { return }
        started = true
        let c = MPRemoteCommandCenter.shared()
        c.playCommand.addTarget { [weak self] _ in self?.setPaused(false) ?? .commandFailed }
        c.pauseCommand.addTarget { [weak self] _ in self?.setPaused(true) ?? .commandFailed }
        c.togglePlayPauseCommand.addTarget { [weak self] _ in
            guard let self, self.snapshot.hasMedia else { return .noActionableNowPlayingItem }
            self.controller?.togglePause()
            return .success
        }
        c.nextTrackCommand.addTarget { [weak self] _ in self?.step(forward: true) ?? .commandFailed }
        c.previousTrackCommand.addTarget { [weak self] _ in self?.step(forward: false) ?? .commandFailed }
        c.changePlaybackPositionCommand.addTarget { [weak self] event in
            guard let self, self.snapshot.hasMedia,
                let event = event as? MPChangePlaybackPositionCommandEvent
            else { return .noActionableNowPlayingItem }
            self.seek(to: event.positionTime)
            return .success
        }
        for (command, delta) in [(c.skipForwardCommand, 1.0), (c.skipBackwardCommand, -1.0)] {
            command.preferredIntervals = [NSNumber(value: NowPlayingModel.skipSeconds)]
            command.addTarget { [weak self] _ in
                guard let self, self.snapshot.hasMedia else { return .noActionableNowPlayingItem }
                let s = self.snapshot
                self.seek(
                    to: NowPlayingModel.skipTarget(
                        from: s.position, by: delta * NowPlayingModel.skipSeconds, duration: s.duration))
                return .success
            }
        }
        lastSent = nil
        publish()
        if let info = pendingArtwork { requestArtwork(info) }
    }

    private func setPaused(_ paused: Bool) -> MPRemoteCommandHandlerStatus {
        guard snapshot.hasMedia else { return .noActionableNowPlayingItem }
        // While a TV is cast to, the play and pause keys act on the TV (see `PlayerController`).
        if paused { controller?.pause() } else { controller?.play() }
        return .success
    }

    private func step(forward: Bool) -> MPRemoteCommandHandlerStatus {
        guard snapshot.hasMedia, forward ? snapshot.hasNext : snapshot.hasPrevious else {
            return .noActionableNowPlayingItem
        }
        controller?.stepFile(forward: forward)
        return .success
    }

    private func seek(to seconds: Double) {
        // Keep our copy in step so the next publish does not read the seek as a jump back.
        snapshot.position = seconds
        controller?.seek(to: seconds, precision: .exact)
        publish(force: true)
    }

    /// Sends what changed to the system. Buttons are updated every time (cheap); the dictionary only
    /// when the timeline is due, the title or the state changed.
    private func publish(force: Bool = false) {
        guard started else { return }
        let c = MPRemoteCommandCenter.shared()
        let s = snapshot
        let enabled = s.hasMedia
        let canPlay = enabled && s.profile.playPause, canSeek = enabled && s.profile.timeline
        for command in [c.playCommand, c.pauseCommand, c.togglePlayPauseCommand] where command.isEnabled != canPlay {
            command.isEnabled = canPlay
        }
        for command in [c.changePlaybackPositionCommand, c.skipForwardCommand, c.skipBackwardCommand]
        where command.isEnabled != canSeek { command.isEnabled = canSeek }
        let next = s.hasMedia && s.hasNext, previous = s.hasMedia && s.hasPrevious
        if c.nextTrackCommand.isEnabled != next { c.nextTrackCommand.isEnabled = next }
        if c.previousTrackCommand.isEnabled != previous { c.previousTrackCommand.isEnabled = previous }

        let center = MPNowPlayingInfoCenter.default()
        guard s.hasMedia else {
            center.nowPlayingInfo = nil
            center.playbackState = .stopped
            return
        }
        let now = Date()
        guard force || NowPlayingModel.timelineDue(last: lastSent, now: now, state: s) else { return }
        var info = NowPlayingModel.info(for: s) ?? [:]
        if let artwork { info[MPMediaItemPropertyArtwork] = artwork }
        center.nowPlayingInfo = info
        center.playbackState = s.playing || s.slideshow ? .playing : .paused
        lastSent = .init(at: now, position: s.position, playing: s.playing, speed: s.speed)
    }

    // MARK: Artwork

    /// A thumbnail at 10 % of the duration, made off the main thread with the shared artwork
    /// generator.
    private func requestArtwork(_ info: MediaInfo) {
        // An address opens a connection of its own for the picture: wait until the player allows previews for it.
        if !NowPlayingModel.wantsArtwork(path: info.path, previewAllowed: previewAllowed) { return }
        pendingArtwork = nil
        // A frame of the file itself, as the seek bar's preview makes it: a cover is made elsewhere, a picture is its own.
        let profile = info.profile
        // A 3D model has no timeline: its one still is made at 0.
        guard profile.artwork == .frame else { return }
        let seconds: Double?
        if profile.renderer == .model {
            seconds = 0
        } else if profile.seekPreview, info.videoWidth > 0, info.videoHeight > 0 {
            seconds = NowPlayingModel.artworkSeconds(duration: info.duration)
        } else {
            seconds = nil
        }
        guard let secs = seconds else { return }
        artworkGeneration += 1
        let generation = artworkGeneration
        let path = info.path
        artworkQueue.async { [weak self] in
            guard let image = Self.thumbnail(path: path, secs: secs) else { return }
            DispatchQueue.main.async {
                guard let self, self.artworkGeneration == generation, self.currentPath == path else { return }
                let size = CGSize(width: image.width, height: image.height)
                self.artwork = MPMediaItemArtwork(boundsSize: size) { _ in
                    NSImage(cgImage: image, size: size)
                }
                self.publish(force: true)
            }
        }
    }

    private static func thumbnail(path: String, secs: Double) -> CGImage? {
        guard let file = ArtworkGenerator.shared.thumbnail(path: path, secs: secs) else { return nil }
        let options = [kCGImageSourceShouldCacheImmediately: true] as CFDictionary
        guard let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: file) as CFURL, nil) else { return nil }
        return CGImageSourceCreateImageAtIndex(src, 0, options)
    }

    // MARK: Dock menu

    func dockMenu() -> NSMenu? {
        let items = DockMenuModel.items(for: snapshot)
        guard !items.isEmpty else { return nil }
        let menu = NSMenu()
        menu.autoenablesItems = false
        for item in items {
            let entry = NSMenuItem(title: item.title, action: item.action == nil ? nil : #selector(dockAction(_:)), keyEquivalent: "")
            entry.target = self
            entry.isEnabled = item.enabled
            switch item.action {
            case .togglePause: entry.tag = 1
            case .nextFile: entry.tag = 2
            case .previousFile: entry.tag = 3
            case nil: break
            }
            menu.addItem(entry)
        }
        return menu
    }

    @objc private func dockAction(_ sender: NSMenuItem) {
        switch sender.tag {
        case 1: controller?.togglePause()
        case 2: controller?.stepFile(forward: true)
        case 3: controller?.stepFile(forward: false)
        default: break
        }
    }
}
