import Foundation

final class Listener: PlayerListener, @unchecked Sendable {
    let loaded = DispatchSemaphore(value: 0)
    var duration = 0.0
    func onStateChanged(state: PlaybackState) {}
    func onFileLoaded(info: MediaInfo) { duration = info.duration; loaded.signal() }
    func onEndOfFile(reason: EndReason) {}
    func onError(message: String) { print("error: \(message)") }
    func onAddressError(message: String) { print("address error: \(message)") }
    func onPlaybackRestarted() {}
    func onTracksChanged(tracks: [Track]) {}
    func onProjectionChanged(projection: Projection) {}
    func onFileSkipped(message: String) {}
    func onSlowPlayback() {}
    func onLogColorsUnavailable(file: String, reason: String) {}
    func onHdrPictureChanged(shown: Bool) {}
    func onPictureRotationSaved(written: Bool) {}
    func onEditReady(failure: EditFailure?) {}
    func onEditSaved(end: EditSaveEnd) {}
    func onEditEnded(reason: EditEnd) {}
    func onFilePreparing(preparing: Bool) {}
    func onModelRefused(feature: String?) {}
}

let args = CommandLine.arguments
let listener = Listener()
let settings = try loadSettings(dir: args[3], language: nil)
let player = try Player(libmpvPath: args[1], dataDir: args[3], renderApi: false,
                        mpvOptions: [MpvOption(key: "ao", value: "null")], settings: settings, listener: listener)
try player.open(path: args[2])
guard listener.loaded.wait(timeout: .now() + 20) == .success else { print("timeout"); exit(1) }
print("swift-smoke OK: duration \(listener.duration)s")
player.shutdown()
