import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// Short clips for the network tests, made with ffmpeg: an MP4 with sound, a short HLS playlist, and two files of a
/// folder for the playlist steps. They are made once per test run (the tests only read them).
struct NetworkClips {
    let folder: URL
    /// What the server serves: `clip.mp4`, `hls/vod.m3u8` with its segments, `nested/dir/clip.mp4`.
    let served: URL
    /// Two local files in one folder, and one in another.
    let first: String
    let second: String
    let outside: String

    nonisolated(unsafe) private static var cached: NetworkClips?

    static func make() throws -> NetworkClips {
        if let cached { return cached }
        let ffmpeg = "/opt/homebrew/bin/ffmpeg"
        guard FileManager.default.isExecutableFile(atPath: ffmpeg) else { throw XCTSkip("ffmpeg is not installed") }
        guard FileManager.default.fileExists(atPath: LibMpv.path) else { throw XCTSkip("libmpv is not installed") }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-network-\(UUID().uuidString)")
        let served = folder.appendingPathComponent("served"), local = folder.appendingPathComponent("local")
        let other = folder.appendingPathComponent("other")
        for dir in [served.appendingPathComponent("hls"), served.appendingPathComponent("nested/dir"), local, other] {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        }
        func run(_ args: [String]) throws {
            let process = Process()
            process.executableURL = URL(fileURLWithPath: ffmpeg)
            process.arguments = ["-y", "-loglevel", "error"] + args
            process.standardOutput = FileHandle.nullDevice
            process.standardError = FileHandle.nullDevice
            process.standardInput = FileHandle.nullDevice
            try process.run()
            process.waitUntilExit()
            guard process.terminationStatus == 0 else { throw XCTSkip("ffmpeg could not make the test clips") }
        }
        let source = ["-f", "lavfi", "-i", "testsrc=s=160x90:r=10", "-f", "lavfi", "-i", "sine=f=440:r=44100"]
        let encode = ["-c:v", "mpeg4", "-q:v", "8", "-c:a", "aac", "-ac", "2", "-shortest"]
        try run(source + ["-t", "30"] + encode + ["-movflags", "+faststart", served.appendingPathComponent("clip.mp4").path])
        try run(source + ["-t", "30"] + encode + ["-movflags", "+faststart", served.appendingPathComponent("nested/dir/clip.mp4").path])
        try run(source + ["-t", "6"] + encode + [
            "-f", "hls", "-hls_time", "2", "-hls_playlist_type", "vod", "-hls_segment_filename",
            served.appendingPathComponent("hls/seg%d.ts").path, served.appendingPathComponent("hls/vod.m3u8").path,
        ])
        for (dir, name) in [(local, "Show S01E01.mkv"), (local, "Show S01E02.mkv"), (other, "Elsewhere.mkv")] {
            try run(source + ["-t", "30"] + encode + [dir.appendingPathComponent(name).path])
        }
        let made = NetworkClips(
            folder: folder, served: served, first: local.appendingPathComponent("Show S01E01.mkv").path,
            second: local.appendingPathComponent("Show S01E02.mkv").path, outside: other.appendingPathComponent("Elsewhere.mkv").path)
        cached = made
        return made
    }
}

/// The real application object, window, controls and player (libmpv), started the way `main` starts them but with the
/// person's data folder, recent items and media keys left alone: `HOME` points to a folder of its own for the test.
@MainActor
final class AppFixture {
    let delegate: AppDelegate
    let home: URL
    private let oldHome: String?
    private(set) var announced: [String] = []
    private(set) var logged: [String] = []
    let systemRecents = RecordingRecents()
    let pasteboard = NSPasteboard.withUniqueName()

    var controls: ControlsController { delegate.controls }
    var window: PlayerWindow { delegate.window }

    final class RecordingRecents: RecentStore {
        var noted: [URL] = []
        var urls: [URL] { noted }
        func note(_ url: URL) { noted.append(url) }
        func clear() { noted = [] }
    }

    init() throws {
        _ = NSApplication.shared
        oldHome = ProcessInfo.processInfo.environment["HOME"]
        home = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-home-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        setenv("HOME", home.path, 1)
        let startup = Startup()
        startup.begin(request: nil)
        delegate = AppDelegate(initialFile: nil, measure: false, startup: startup)
        delegate.integratesWithSystem = false
        delegate.systemRecents = systemRecents
        delegate.pasteboard = pasteboard
        Announcer.sink = { [unowned self] in announced.append($0) }
        Log.observer = { [unowned self] in logged.append($0) }
        delegate.prepare()
        guard Self.wait(timeout: 20, { self.delegate.controller != nil }) else {
            close()
            throw XCTSkip("the player could not start here")
        }
    }

    /// What was said before no longer counts.
    func announcedForget() { announced = [] }

    /// Runs the main loop until `condition` holds or `timeout` seconds pass.
    @discardableResult
    static func wait(timeout: TimeInterval = 10, _ condition: () -> Bool) -> Bool {
        let end = Date().addingTimeInterval(timeout)
        while !condition() {
            if Date() > end { return false }
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
        }
        return true
    }

    func close() {
        delegate.applicationWillTerminate(Notification(name: NSApplication.willTerminateNotification))
        window.close()
        Announcer.sink = nil
        Log.observer = nil
        if let oldHome { setenv("HOME", oldHome, 1) } else { unsetenv("HOME") }
        try? FileManager.default.removeItem(at: home)
    }
}

extension Settings {
    /// Settings with the defaults the tests rely on, changed by `edit`.
    static func forTests(_ edit: (inout Settings) -> Void = { _ in }) -> Settings {
        var s = Settings(
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
            volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioPassthrough: false, audioDevice: nil,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5,
            autoUpdate: nil, uiLanguage: nil, windowSize: .original, window: nil, levelHorizon: true, castQuality: .auto, castAutoSearch: true, castKnownTvs: [],
            speechModel: .auto, speechLanguage: nil, speechTurboRtf: nil, translationChoice: .auto, translateAuto: false,
            translateNeverAsk: false, saveSubtitlesNextToVideo: true, skipIntro: .ask, autoNextEpisode: true, sleepAction: .pause)
        edit(&s)
        return s
    }
}
