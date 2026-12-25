import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// A small series made with ffmpeg: three episodes with the same 20 s of notes (the "opening") at 4 s, 12 s and
/// 1 s over a different quiet background each, and a fourth without it.
struct IntroClips {
    let folder: URL
    let data: URL
    let episodes: [String]

    static let maker = "/opt/homebrew/bin/ffmpeg"

    private static func notes(_ seed: Double, _ rate: Int, _ level: Double) -> String {
        let voices = (1...6).map {
            "+sin(2*PI*(200+2800*abs(mod(sin(floor(t*\(rate))*(\(seed)+\($0)*7.31))*43758.5453,1)))*t)"
        }.joined()
        return "\(level)*(0\(voices))/6"
    }

    static func make() throws -> IntroClips? {
        guard FileManager.default.isExecutableFile(atPath: maker) else { return nil }
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-intro-\(UUID().uuidString)")
        let folder = root.appendingPathComponent("show")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var episodes: [String] = []
        for (index, at) in [4.0, 12.0, 1.0, nil].enumerated() {
            let path = folder.appendingPathComponent("Intro Show S01E0\(index + 1).mkv").path
            var args = ["-y", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=64x48:rate=5:d=38"]
            args += ["-f", "lavfi", "-i", "aevalsrc=exprs='\(notes(Double(index + 1) * 31 + 3.137, 3, 0.05))+0.02*(random(0)-0.5)':s=16000:d=38"]
            var graph = "[1:a]anull[a]"
            if let at {
                args += ["-f", "lavfi", "-i", "aevalsrc=exprs='\(notes(12.9898, 4, 0.9))':s=16000:d=20"]
                graph = "[2:a]adelay=\(Int(at * 1000))|\(Int(at * 1000))[i];[1:a][i]amix=inputs=2:normalize=0:duration=first[a]"
            }
            args += ["-filter_complex", graph, "-map", "0:v", "-map", "[a]", "-t", "38", "-c:v", "libx264", "-preset", "veryfast"]
            args += ["-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "64k", "-metadata:s:a:0", "language=eng", path]
            let process = Process()
            process.executableURL = URL(fileURLWithPath: maker)
            process.arguments = args
            process.standardOutput = FileHandle.nullDevice
            process.standardError = FileHandle.nullDevice
            process.standardInput = FileHandle.nullDevice
            try process.run()
            process.waitUntilExit()
            guard process.terminationStatus == 0 else { return nil }
            episodes.append(path)
        }
        return IntroClips(folder: root, data: root.appendingPathComponent("data"), episodes: episodes)
    }
}

/// The real window, controls and series controller with the real core marking and searching on clips made on the
/// spot. The player is not playing: the position and the file are set by the test.
@MainActor
final class SeriesIntroTests: XCTestCase {
    private var window: PlayerWindow!
    private var controls: ControlsController!
    private var clips: IntroClips!
    private var announced: [String] = []
    private var seeks: [(Double, Int?)] = []

    override func setUpWithError() throws {
        _ = NSApplication.shared
        guard let made = try IntroClips.make() else { throw XCTSkip("ffmpeg is not installed") }
        clips = made
        window = PlayerWindow()
        window.setContentSize(NSSize(width: 1000, height: 700))
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 1000, height: 700))
        window.contentView = root
        controls = ControlsController(window: window)
        controls.view.frame = root.bounds
        root.addSubview(controls.view)
        Announcer.sink = { [unowned self] in announced.append($0) }
        // The app's own ffmpeg (no raw PCM muxer in the bundled one) when it is there, else Homebrew's.
        let bundled = NSHomeDirectory() + "/Library/Caches/lanterna-deps/universal/bin/ffmpeg"
        let ffmpeg = FileManager.default.isExecutableFile(atPath: bundled) ? bundled : IntroClips.maker
        controls.series.hooks.introFfmpeg = { ffmpeg }
        controls.series.hooks.introDir = { [unowned self] in clips.data.path }
        controls.series.hooks.seek = { [unowned self] in seeks.append(($0, $1)) }
        controls.folder = (0, 4)
        load(0)
    }

    override func tearDown() {
        controls?.series.closeIntro()
        Announcer.sink = nil
        window?.close()
        if let clips { try? FileManager.default.removeItem(at: clips.folder) }
        controls = nil
        window = nil
    }

    private var series: SeriesController { controls.series }

    private func load(_ index: Int, audio: Bool = true, selected: Bool = true) {
        let path = clips.episodes[index]
        let track = Track(id: 1, kind: .audio, title: nil, lang: "eng", codec: "aac", default: true, forced: false, external: false, albumart: false)
        // The player's state is of the new file only after it loaded: the audio track comes with it.
        controls.localState.path = path
        controls.localState.duration = 38
        controls.localState.audioTrack = audio && selected ? 1 : nil
        controls.localState.position = 0
        controls.fileLoaded(MediaInfo(
            path: path, duration: 38, title: nil, kind: .video, artist: nil, album: nil, videoWidth: 64, videoHeight: 48,
            tracks: audio ? [track] : [], chapters: [], resumePosition: nil, projection: Look360Defaults.flat, insta360MissingTwin: false,
            insta360MissingLens: false, insta360Preview: false, videoRotation: 0))
        series.introStateChanged()
    }

    private func key(_ characters: String) -> Bool {
        let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [.shift], timestamp: 0, windowNumber: window.windowNumber, context: nil,
            characters: characters, charactersIgnoringModifiers: characters.lowercased(), isARepeat: false, keyCode: 7)!
        return InputController(window: window, controls: controls, player: { nil }).keyDown(event)
    }

    private func wait(_ what: String, timeout: TimeInterval = 90, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(timeout)
        while !done() && Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
        XCTAssertTrue(done(), "timed out waiting for \(what)")
    }

    private let foundIn = { Strings.format(.introFoundIn, ["found": "2", "total": "3"]) }

    /// Marks 4-24 s of the first episode with the key, twice.
    private func markFirst() {
        controls.localState.position = 4
        XCTAssertTrue(key("X"))
        controls.localState.position = 24
        XCTAssertTrue(key("X"))
    }

    /// Whether the skip button offers the intro with the video at `position`.
    private func offers(at position: Double) -> Bool {
        controls.localState.position = position
        series.tick()
        return series.skipShown == .offer(kind: .intro)
    }

    /// Where a press on the skip button at `position` seeks to.
    private func skipTarget(at position: Double) -> Double? {
        controls.localState.position = position
        seeks = []
        series.skipNow()
        return seeks.last?.0
    }

    func testTheSubmenuFollowsTheMarkingAndTheKeyMarksStartThenEnd() {
        XCTAssertTrue(series.introMenuState.canMark)
        XCTAssertNil(series.introMenuState.startAt)
        XCTAssertFalse(series.introMenuState.hasMark)
        controls.localState.position = 4
        XCTAssertTrue(key("X"))
        XCTAssertEqual(announced.last, Strings.format(.introStartSet, ["time": "0:04"]))
        XCTAssertEqual(series.introMenuState.startAt, 4)
        XCTAssertTrue(series.introMenuState.hasMark)
        // Too short: refused, the start stays.
        controls.localState.position = 6
        XCTAssertTrue(key("X"))
        XCTAssertEqual(announced.last, Strings.text(.introBadRange))
        controls.localState.position = 24
        XCTAssertTrue(key("X"))
        XCTAssertEqual(announced.last, Strings.text(.introLearning))
        XCTAssertNil(series.introMenuState.startAt)
        XCTAssertTrue(series.introMenuState.hasMark, "a search can be forgotten")
        wait("the search") { announced.last == foundIn() }
    }

    func testAMarkInOneEpisodeShowsTheSkipButtonInTheOthersAndForgetTakesItAway() throws {
        markFirst()
        wait("the search") { announced.last == foundIn() }
        // The marked episode offers its own stretch.
        XCTAssertTrue(offers(at: 5))
        XCTAssertEqual(try XCTUnwrap(skipTarget(at: 5)), 24, accuracy: 0.01)
        for (index, start) in [(1, 12.0), (2, 1.0)] {
            load(index)
            wait("the intro of episode \(index + 1)") { offers(at: start + 1) }
            XCTAssertEqual(try XCTUnwrap(skipTarget(at: start + 1)), start + 20, accuracy: 1.5)
        }
        // The episode without the opening offers nothing.
        load(3)
        RunLoop.main.run(until: Date().addingTimeInterval(1.5))
        XCTAssertFalse(offers(at: 5))
        // Forget: the button goes at once and the mark stays gone, also for a file opened afterwards.
        load(1)
        wait("the intro again") { offers(at: 13) }
        series.forgetIntro()
        XCTAssertFalse(offers(at: 13))
        XCTAssertEqual(series.skipShown, .hidden)
        XCTAssertEqual(announced.last, Strings.text(.introCleared))
        XCTAssertFalse(series.introMenuState.hasMark)
        load(2)
        RunLoop.main.run(until: Date().addingTimeInterval(1.5))
        XCTAssertFalse(offers(at: 2))
        let marks = clips.data.appendingPathComponent("marks")
        XCTAssertTrue(((try? FileManager.default.contentsOfDirectory(atPath: marks.path)) ?? []).isEmpty)
    }

    func testMarkingAgainInTheOpenEpisodeReplacesTheRangeOnTheButton() throws {
        markFirst()
        wait("the first range") { announced.last == foundIn() }
        wait("the first range offered") { offers(at: 5) }
        XCTAssertEqual(try XCTUnwrap(skipTarget(at: 5)), 24, accuracy: 0.01)
        announced = []
        controls.localState.position = 4
        XCTAssertTrue(key("X"))
        controls.localState.position = 30
        XCTAssertTrue(key("X"))
        wait("the new range marked") { announced.contains(Strings.text(.introSearching)) }
        XCTAssertTrue(offers(at: 5))
        XCTAssertEqual(try XCTUnwrap(skipTarget(at: 5)), 30, accuracy: 0.01)
    }

    func testAnAnswerForAFileThatWasReplacedIsNotApplied() throws {
        markFirst()
        wait("the search") { announced.last == foundIn() }
        // The second episode is replaced by a file of another size before it is opened: its kept answer is void.
        let path = clips.episodes[1]
        try Data(count: 10).write(to: URL(fileURLWithPath: path), options: .atomic)
        load(1)
        RunLoop.main.run(until: Date().addingTimeInterval(1.5))
        XCTAssertFalse(offers(at: 13))
    }

    func testClosingTheSearchSaysNothingMoreAndAppliesNothing() {
        markFirst()
        // The window closes, the app quits: the run stops and says nothing more.
        series.closeIntro()
        RunLoop.main.run(until: Date().addingTimeInterval(3))
        XCTAssertNotEqual(announced.last, foundIn())
    }

    func testAnEpisodeOpenedInTheMiddleOfTheSearchGetsItsAnswer() {
        markFirst()
        load(1)
        wait("the intro of the second episode") { offers(at: 13) }
        wait("the end of the search") { announced.contains(foundIn()) }
    }

    func testNothingCanBeMarkedWithoutAnAudioTrack() {
        load(0, audio: false)
        XCTAssertFalse(series.introMenuState.canMark)
        XCTAssertTrue(key("X"))
        XCTAssertEqual(announced.last, Strings.text(.introUnavailable))
        XCTAssertNil(series.introMenuState.startAt)
    }

    func testAFileWhoseAudioTrackIsKnownLaterIsLookedUpThen() {
        markFirst()
        wait("the search") { announced.last == foundIn() }
        // The file opens before the player says which audio track plays: nothing to look up yet.
        load(1, selected: false)
        XCTAssertTrue(series.session.introWanted())
        XCTAssertFalse(offers(at: 13))
        controls.localState.audioTrack = 1
        series.introStateChanged()
        wait("the intro of the second episode") { offers(at: 13) }
    }
}
