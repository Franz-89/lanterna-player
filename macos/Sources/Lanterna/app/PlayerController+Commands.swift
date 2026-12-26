import Foundation
import LanternaCore

/// Commands the menu bar sends that the bar does not (the bar uses the ones in `PlayerController`).
extension PlayerController {
    func seekRelative(_ seconds: Double) {
        if let casting { return casting.seekRelative(seconds) }
        onUserSeek?()
        run("seek") { try $0.seekRelative(secs: seconds) }
    }
    func frameStep(forward: Bool) {
        // A TV has no frames to step through: a minute either way, as the keys do for audio.
        if let casting { return casting.seekRelative(forward ? 60 : -60) }
        run("frame step") { forward ? try $0.frameStep() : try $0.frameBackStep() }
    }
    // Speed and chapters do not exist on the TV.
    func setSpeed(_ speed: Double) {
        guard casting == nil else { return }
        run("speed") { try $0.setSpeed(speed: speed) }
    }
    func nextChapter() {
        guard casting == nil else { return }
        onUserSeek?()
        run("next chapter") { try $0.nextChapter() }
    }
    func previousChapter() {
        guard casting == nil else { return }
        onUserSeek?()
        run("previous chapter") { try $0.previousChapter() }
    }
    func selectAudio(_ id: Int64) {
        subtitleSync?.tracksChanged()
        run("audio track") { try $0.selectAudio(id: id) }
        cast?.tracksChanged()
    }

    /// Sets the delay of the current file in milliseconds; the core saves it with the file's preferences. Ignored
    /// when another file is playing by the time the command runs.
    func setDelay(audio: Bool, ms: Int, path: String) {
        run("delay") { player in
            guard player.state().path == path else { return }
            if audio { try player.setAudioDelay(seconds: Double(ms) / 1000) } else { try player.setSubtitleDelay(seconds: Double(ms) / 1000) }
        }
    }

    /// Reads the delays remembered for `path`; `done` runs on the main thread (nothing when another file plays).
    /// Reads the playback statistics on the command queue (mpv properties can wait); `done` runs on the main thread
    /// with `nil` when nothing is loaded or the file changed during the reading. A request replaces one that has not
    /// started yet.
    func readStatistics(done: @escaping (StatisticsReading?) -> Void) {
        runKeyed("statistics") { player in
            let snapshot = try player.statistics()
            DispatchQueue.main.async { done(snapshot) }
        }
    }

    /// Reads the information of the open picture from its file on the command queue (the disk can be slow); `done`
    /// runs on the main thread with `nil` when no picture is loaded or the file changed during the reading. A request
    /// replaces one that has not started yet.
    func readImageInfo(done: @escaping ([InfoRow]?) -> Void) {
        runKeyed("image info") { player in
            let rows = try player.imageInfo()
            DispatchQueue.main.async { done(rows) }
        }
    }

    /// Reads the subtitles the window draws at this moment (`nil` when there are none); `done` runs on the main thread.
    func readHostSubtitles(done: @escaping (HostSubtitles?) -> Void) {
        run("read subtitle text") { player in
            let text = try? player.hostSubtitles()
            DispatchQueue.main.async { done(text) }
        }
    }

    /// The window draws the subtitles (flat, over a 360 video), or mpv does.
    func setSubtitlesOnHost(_ on: Bool) {
        run("subtitle visibility") { try $0.setSubtitlesOnHost(on: on) }
    }

    func readFilePreferences(path: String, done: @escaping (FilePrefs) -> Void) {
        run("read preferences") { player in
            guard player.state().path == path else { return }
            let prefs = player.filePreferences()
            DispatchQueue.main.async { done(prefs) }
        }
    }

    /// Reads what is remembered about the second subtitle and the synchronized copy of `path`; `done` runs on the
    /// main thread (nothing when another file plays).
    func readSubtitlePreferences(path: String, done: @escaping (SubtitlePreferences) -> Void) {
        run("read subtitle preferences") { player in
            guard player.state().path == path else { return }
            let prefs = player.subtitlePreferences()
            DispatchQueue.main.async { done(prefs) }
        }
    }

    /// Selects the second subtitle track (`nil`: off) of `path`; `done` runs on the main thread afterwards.
    func selectSecondarySubtitle(_ id: Int64?, path: String, done: @escaping () -> Void) {
        run("second subtitle") { player in
            guard player.state().path == path else { return }
            try player.selectSecondarySubtitle(id: id)
            DispatchQueue.main.async { done() }
        }
    }

    /// Sets the delay of the second subtitle, in milliseconds (a step from the one the core has, or 0 for `nil`).
    func changeSecondaryDelay(step: Int?, path: String, done: @escaping (SubtitlePreferences) -> Void) {
        run("second subtitle delay") { player in
            guard player.state().path == path else { return }
            let old = DelayFormat.millis(player.subtitlePreferences().secondaryDelay ?? 0)
            let ms = step.map { old &+ $0 } ?? 0
            try player.setSecondarySubtitleDelay(seconds: Double(ms) / 1000)
            let prefs = player.subtitlePreferences()
            DispatchQueue.main.async { done(prefs) }
        }
    }

    func setSecondaryPosition(_ position: UInt8, path: String, done: @escaping (SubtitlePreferences) -> Void) {
        run("second subtitle position") { player in
            guard player.state().path == path else { return }
            try player.setSecondarySubtitlePosition(position: position)
            let prefs = player.subtitlePreferences()
            DispatchQueue.main.async { done(prefs) }
        }
    }

    /// Brings back the subtitle a synchronization replaced; `done` runs on the main thread with whether it did.
    func undoSubtitleSync(path: String, done: @escaping (Bool) -> Void) {
        run("undo subtitle sync") { player in
            guard player.state().path == path else { return }
            let undone = (try? player.undoSubtitleSync()) ?? false
            DispatchQueue.main.async { done(undone) }
        }
    }

    /// Whether the audio device `name` is in mpv's list; `done` runs on the main thread, and not at all when the list
    /// is empty or cannot be read (a transient answer never counts as "missing").
    func checkAudioDevice(_ name: String, done: @escaping (Bool) -> Void) {
        run("check audio device") { player in
            guard let list = try? player.audioDevices(), !list.isEmpty else { return }
            let present = list.contains { $0.name == name }
            DispatchQueue.main.async { done(present) }
        }
    }

    // MARK: Video and playlist

    /// Crops the black bars until the picture fills the window (the core keeps it off for 360 video).
    func setFillScreen(_ enabled: Bool) { run("fill screen") { try $0.setFillScreen(enabled: enabled) } }

    /// Reads the log colour conversion of `path` (`off`, a format id or `lut:<path>`); `done` runs on the main thread.
    func readLogColors(path: String, done: @escaping (String) -> Void) {
        run("read log colors") { player in
            guard player.state().path == path else { return }
            let id = player.logColors()
            DispatchQueue.main.async { done(id) }
        }
    }

    /// The load of the file that is open now, to give to `setLogColors` later.
    var fileGeneration: UInt64? { player?.fileGeneration() }

    /// Converts the log recording of the load `generation` with `id` and remembers it; a file that is gone
    /// by then ignores it. `done` runs on the main thread with the reason it could not be applied (nothing
    /// changed then), or `nil`, and the conversion now in place. `finished` runs on the main thread after it,
    /// also when the choice was dropped.
    func setLogColors(_ id: String, generation: UInt64, finished: @escaping () -> Void, done: @escaping (String?, String) -> Void) {
        run("log colors") { player in
            defer { DispatchQueue.main.async { finished() } }
            guard player.fileGeneration() == generation else { return }
            let reason = player.setLogColors(generation: generation, id: id)
            let now = player.logColors()
            // The renderer then reads the transfer curve of the new picture: before that it is still the old one.
            player.waitForLogColors()
            DispatchQueue.main.async { done(reason, now) }
        }
    }

    /// Adds a rotation to the file's own and remembers it. `done` runs on the main thread with the rotation the
    /// picture has now (the file's own plus `degrees`), unless another file plays by then or the rotation is the same.
    /// A picture has no saved preferences to compare with, so `skipsSame: false` turns it whatever the core holds (the
    /// caller compares).
    func rotate(to degrees: UInt32, path: String, skipsSame: Bool = true, done: @escaping (UInt32) -> Void) {
        run("video rotation") { player in
            guard player.state().path == path, !player.projection().isSphere,
                !skipsSame || (player.filePreferences().rotation ?? 0) != degrees else { return }
            try player.setRotation(degrees: degrees)
            let effective = (try player.sourceRotation() + degrees) % 360
            DispatchQueue.main.async { done(effective) }
        }
    }

    /// Loops `range` of the file at `path`, or clears the loop. `refused` runs on the main thread when a loop was
    /// asked for a file that is no longer the loaded one.
    func setAbLoop(path: String, range: (Double, Double)?, refused: @escaping () -> Void) {
        run("A-B repeat") { player in
            let applied = try player.setAbLoop(path: path, start: range?.0, end: range?.1)
            if !applied, range != nil { DispatchQueue.main.async { refused() } }
        }
    }

    /// Shuffles the playlist (the playing file stays first), or puts it back in order from the playing file.
    /// `done` runs on the main thread once the core has changed it.
    func setShuffle(_ enabled: Bool, done: @escaping () -> Void) {
        run("shuffle") { player in
            try player.setShuffle(enabled: enabled)
            DispatchQueue.main.async { done() }
        }
    }

    var isShuffled: Bool { player?.isShuffled() ?? false }

    /// The files of the playlist in playing order, and the position of the playing one.
    func playlist() -> (paths: [String], index: Int)? {
        player?.playlist().map { ($0.items, Int($0.index)) }
    }

    /// Plays row `index` of the playlist, which must still hold `path`. A finished file left paused starts again
    /// with the new one. `failed` runs on the main thread when the file cannot be opened.
    func playPlaylistItem(index: Int, path: String, resume: Bool, failed: @escaping () -> Void) {
        onStartingFile?()
        beginStepping()
        run("play playlist item") { [weak self] player in
            do {
                let changed = try player.playPlaylistItem(index: UInt64(index), path: path)
                if changed, resume { try player.setPaused(paused: false) }
                if !changed { DispatchQueue.main.async { self?.endStepping() } }
            } catch {
                DispatchQueue.main.async {
                    self?.endStepping()
                    failed()
                }
                throw error
            }
        }
    }

    func setRepeat(_ mode: Repeat) { run("repeat") { try $0.setRepeat(repeat: mode) } }

    /// Opens several files as one playlist, in order.

    /// Moves to a position of the current file (resuming from "Continue watching").
    func seekAbsolute(_ seconds: Double) { run("seek") { try $0.seekAbsolute(secs: seconds) } }

    /// The audio devices mpv lists now (empty when unknown). Read from the player's own mpv, like Windows does.
    /// Answers from a cache and refreshes it in the background: the enumeration can wait on a sleeping
    /// Bluetooth or AirPlay device, and the menus ask on the main thread.
    func audioDevices() -> [AudioDevice] {
        // The very first ask (nothing cached yet) reads synchronously once, so the menu is never empty.
        let cached = lock.withLock { audioDeviceCache }
        if cached.isEmpty, let list = try? player?.audioDevices(), !list.isEmpty {
            lock.withLock { audioDeviceCache = list }
            return list
        }
        refreshAudioDevices()
        return cached
    }

    /// Reads mpv's device list on the command queue and keeps it for the menus.
    func refreshAudioDevices() {
        run("audio device list") { [self] player in
            let list = (try? player.audioDevices()) ?? []
            lock.withLock { audioDeviceCache = list }
        }
    }

    /// Puts the output on mpv's default device, or back on `name`, without touching the saved setting.
    func useAudioDevice(_ name: String) { run("audio device") { try $0.setMpvProperty(name: "audio-device", value: name) } }

    /// Loads an external subtitle file; `done` is called on the main thread with the failure, if any.
    func addSubtitleFile(_ path: String, done: @escaping (Error?) -> Void) {
        subtitleSync?.tracksChanged()
        perform { try $0.addSubtitleFile(path: path) } done: { done($0) }
    }

    /// Saves the current frame to `path` (the folder must exist); `done` runs on the main thread.
    func screenshot(to path: String, done: @escaping (Error?) -> Void) {
        perform { try $0.screenshot(path: path) } done: { done($0) }
    }

    private func perform(_ body: @escaping @Sendable (Player) throws -> Void, done: @escaping @Sendable (Error?) -> Void) {
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            var failure: Error?
            if let player {
                do { try body(player) } catch { failure = error }
            } else {
                failure = CocoaError(.fileNoSuchFile)
            }
            DispatchQueue.main.async { done(failure) }
        }
    }
}
