import AppKit
import LanternaCore
import XCTest

@testable import Lanterna

/// Records what the sleep timer asks of the system, so nothing in a test ever sleeps or shuts down.
final class RecordingPower: Power {
    private(set) var calls: [String] = []
    func sleep() throws { calls.append("sleep") }
    func shutDown() throws { calls.append("shutDown") }
}

/// A stand-in for the "going to sleep" dialog: the test answers it.
final class FakeCountdownDialog: CountdownDialog {
    let text: String
    private(set) var texts: [String] = []
    private(set) var closedByApp = false
    let answer: (Int?) -> Void

    init(text: String, answer: @escaping (Int?) -> Void) {
        self.text = text
        self.answer = answer
    }

    func update(_ text: String) { texts.append(text) }

    func close() {
        closedByApp = true
        answer(nil)
    }
}

/// Short clips made with ffmpeg: episodes named like a season, the first with chapters (cold open, intro, story,
/// credits) and a file that is not an episode. The chapters are read back with ffprobe, as the player would.
struct SeriesClips {
    let folder: URL
    let first: String
    let second: String
    let holiday: String
    let chapters: [Chapter]

    static func make() throws -> SeriesClips? {
        let ffmpeg = "/opt/homebrew/bin/ffmpeg", ffprobe = "/opt/homebrew/bin/ffprobe"
        guard FileManager.default.isExecutableFile(atPath: ffmpeg), FileManager.default.isExecutableFile(atPath: ffprobe) else { return nil }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("lanterna-series-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let metadata = """
            ;FFMETADATA1
            [CHAPTER]
            TIMEBASE=1/1000
            START=0
            END=3000
            title=Cold open
            [CHAPTER]
            TIMEBASE=1/1000
            START=3000
            END=10000
            title=Intro
            [CHAPTER]
            TIMEBASE=1/1000
            START=10000
            END=30000
            title=Story
            [CHAPTER]
            TIMEBASE=1/1000
            START=30000
            END=40000
            title=Credits

            """
        let meta = folder.appendingPathComponent("chapters.txt")
        try metadata.write(to: meta, atomically: true, encoding: .utf8)
        func run(_ tool: String, _ args: [String]) throws -> Data {
            let process = Process()
            process.executableURL = URL(fileURLWithPath: tool)
            process.arguments = args
            let out = Pipe()
            process.standardOutput = out
            process.standardError = FileHandle.nullDevice
            process.standardInput = FileHandle.nullDevice
            try process.run()
            let data = out.fileHandleForReading.readDataToEndOfFile()
            process.waitUntilExit()
            return data
        }
        func clip(_ name: String, seconds: Int, chapters: Bool) throws -> String {
            let path = folder.appendingPathComponent(name).path
            var args = ["-y", "-f", "lavfi", "-i", "color=c=0x303030:s=160x90:r=5"]
            if chapters { args += ["-i", meta.path, "-map_metadata", "1", "-map", "0:v"] }
            // `-t` goes after the inputs: before the metadata file it would limit that file, not the picture.
            _ = try run(ffmpeg, args + ["-t", "\(seconds)", "-c:v", "mpeg4", "-q:v", "10", path])
            return path
        }
        let first = try clip("Some Show S01E01 Pilot.mkv", seconds: 40, chapters: true)
        let second = try clip("Some Show S01E02 The Second.mkv", seconds: 40, chapters: false)
        let holiday = try clip("holiday.mkv", seconds: 5, chapters: false)
        let json = try run(ffprobe, ["-v", "quiet", "-print_format", "json", "-show_chapters", first])
        guard let root = try JSONSerialization.jsonObject(with: json) as? [String: Any], let list = root["chapters"] as? [[String: Any]] else {
            return nil
        }
        let chapters = list.compactMap { entry -> Chapter? in
            guard let start = (entry["start_time"] as? String).flatMap(Double.init),
                let title = (entry["tags"] as? [String: String])?["title"]
            else { return nil }
            return Chapter(title: title, start: start)
        }
        return SeriesClips(folder: folder, first: first, second: second, holiday: holiday, chapters: chapters)
    }
}

/// The real window, controls and series controller, driven with synthesized clicks and keys on clips made with
/// ffmpeg. The core is not playing: the clock, the playlist and the actions the controller asks for are replaced
/// by recorders, so what is checked is what the window shows and does.
@MainActor
final class SeriesIntegrationTests: XCTestCase {
    private var window: PlayerWindow!
    private var controls: ControlsController!
    private var clips: SeriesClips!
    private var settings: Settings!
    private var nowMs: UInt64 = 1_000
    private var playlist: (paths: [String], index: Int)?
    private var seeks: [(Double, Int?)] = []
    private var steps = 0
    private var stepLoads: [Int?] = []
    private var selection = false
    private var question = false
    private var pauses = 0
    /// The fade factors the series asked the player for.
    private var volumes: [Double] = []
    private var quits = 0
    private var dialogs: [FakeCountdownDialog] = []
    private var power = RecordingPower()
    private var announced: [String] = []

    override func setUpWithError() throws {
        _ = NSApplication.shared
        guard let made = try SeriesClips.make() else { throw XCTSkip("ffmpeg is not installed") }
        clips = made
        XCTAssertEqual(clips.chapters.map(\.title), ["Cold open", "Intro", "Story", "Credits"])
        settings = Settings(
            audioLanguages: ["it"], subtitleLanguages: ["it"], subtitleMode: .auto, subtitleScale: .normal, subtitleBackground: false,
            volume: 100, rememberPosition: true, rememberRecent: true, clearerDialogue: false, audioPassthrough: false, audioDevice: nil,
            hardwareDecoding: true, seekStepSecs: 5, volumeStep: 5, autoUpdate: nil, uiLanguage: nil, windowSize: .original,
            window: nil, levelHorizon: true, castQuality: .auto, castKnownTvs: [], speechModel: .auto, speechLanguage: nil,
            speechTurboRtf: nil, translationChoice: .auto, translateAuto: false, translateNeverAsk: false,
            saveSubtitlesNextToVideo: true, skipIntro: .ask, autoNextEpisode: true, sleepAction: .pause)
        window = PlayerWindow()
        window.setContentSize(NSSize(width: 1000, height: 700))
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 1000, height: 700))
        window.contentView = root
        controls = ControlsController(window: window)
        controls.view.frame = root.bounds
        root.addSubview(controls.view)
        playlist = ([clips.first, clips.second], 0)
        Announcer.sink = { [unowned self] in announced.append($0) }
        let series = controls.series
        series.power = power
        series.offMain = { $0() }
        series.hooks = SeriesHooks(
            now: { [unowned self] in nowMs }, monotonic: { [unowned self] in Double(nowMs) / 1000 },
            settings: { [unowned self] in settings }, saveSettings: { [unowned self] in settings = $0 },
            playlist: { [unowned self] in playlist }, seek: { [unowned self] in seeks.append(($0, $1)) },
            pause: { [unowned self] in pauses += 1 }, setFadeGain: { [unowned self] in volumes.append($0) },
            stepToNextFile: { [unowned self] in steps += 1; stepLoads.append($0) }, playsSelection: { [unowned self] in selection },
            questionOpen: { [unowned self] in question }, quit: { [unowned self] in quits += 1 },
            presentCountdown: { [unowned self] text, answer in
                let dialog = FakeCountdownDialog(text: text, answer: answer)
                dialogs.append(dialog)
                return dialog
            })
        controls.folder = (0, 2)
        load(clips.first, duration: 40, chapters: clips.chapters)
    }

    override func tearDown() {
        Announcer.sink = nil
        controls?.closeGear()
        if window?.isPip == true { window.leavePip(animated: false) }
        window?.close()
        if let clips { try? FileManager.default.removeItem(at: clips.folder) }
        controls = nil
        window = nil
    }

    private func load(_ path: String, duration: Double, chapters: [Chapter]) {
        controls.fileLoaded(MediaInfo(
            path: path, duration: duration, title: nil, kind: .video, artist: nil, album: nil, videoWidth: 160, videoHeight: 90,
            tracks: [], chapters: chapters, resumePosition: nil, projection: Look360Defaults.flat, insta360MissingTwin: false,
            insta360MissingLens: false, insta360Preview: false, videoRotation: 0))
        controls.localState.path = path
        controls.localState.duration = duration
        controls.view.layoutSubtreeIfNeeded()
        controls.showControls()
    }

    private var series: SeriesController { controls.series }

    private func play(at position: Double, paused: Bool = false) {
        controls.localState.position = position
        controls.localState.paused = paused
        series.tick()
    }

    private func advance(_ ms: UInt64) { nowMs += ms }

    private func key(_ code: UInt16, characters: String = "", repeating: Bool = false, mods: NSEvent.ModifierFlags = []) -> NSEvent {
        NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: mods, timestamp: 0, windowNumber: window.windowNumber, context: nil,
            characters: characters, charactersIgnoringModifiers: characters, isARepeat: repeating, keyCode: code)!
    }

    /// A real click on the middle of a button: found by the view's own hit test, pressed and released.
    private func click(_ prompt: PromptButtonView) {
        let local = CGPoint(x: prompt.buttonRect.midX, y: prompt.buttonRect.midY)
        let inView = prompt.convert(local, to: controls.view)
        let point = controls.view.convert(inView, to: nil)
        XCTAssertTrue(controls.view.hitTest(inView) === prompt, "the click must land on the button")
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = NSEvent.mouseEvent(
                with: type, location: point, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil,
                eventNumber: 0, clickCount: 1, pressure: 1)!
            _ = controls.handle(event)
            if type == .leftMouseDown { prompt.mouseDown(with: event) } else { prompt.mouseUp(with: event) }
        }
    }

    private func settle() { RunLoop.main.run(until: Date().addingTimeInterval(0.4)) }

    private func windowKey(_ characters: String, code: UInt16) -> Bool {
        let input = InputController(window: window, controls: controls, player: { nil })
        return input.keyDown(key(code, characters: characters))
    }

    // MARK: Skip button

    func testTheClipsHaveTheChaptersAndAreRecognisedAsEpisodes() {
        XCTAssertEqual(skipSegments(chapters: clips.chapters, duration: 40).map(\.kind), [.intro, .credits])
        XCTAssertTrue(episodeFollows(current: clips.first, next: clips.second))
        XCTAssertFalse(episodeFollows(current: clips.first, next: clips.holiday))
        XCTAssertEqual(episodeLabel(path: clips.second), "S01E02 · The Second")
        XCTAssertNil(episodeLabel(path: clips.holiday))
    }

    func testTheIntroButtonSitsBottomLeftAboveTheBarAndSkipsWhenClicked() {
        play(at: 1)
        XCTAssertTrue(controls.view.skipPrompt.isHidden)
        play(at: 5)
        let prompt = controls.view.skipPrompt
        XCTAssertFalse(prompt.isHidden)
        XCTAssertEqual(series.skipShown, .offer(.intro))
        XCTAssertEqual(prompt.label, Strings.text(.skipIntro))
        let bar = controls.view.barFrame()
        XCTAssertEqual(prompt.buttonRect.height, 40)
        XCTAssertEqual(prompt.convert(prompt.buttonRect, to: controls.view).minX, bar.minX, accuracy: 0.5)
        XCTAssertEqual(prompt.convert(prompt.buttonRect, to: controls.view).maxY, bar.minY - 14, accuracy: 0.5)
        XCTAssertTrue(announced.contains(Strings.text(.skipIntro)))
        XCTAssertEqual(prompt.accessibilityRole(), .button)
        XCTAssertEqual(prompt.accessibilityLabel(), Strings.text(.skipIntro))
        click(prompt)
        XCTAssertEqual(seeks.count, 1)
        XCTAssertEqual(seeks.first?.0, 10)
        XCTAssertEqual(seeks.first?.1, controls.loadID)
        XCTAssertTrue(prompt.isHidden)
    }

    func testTheXKeySkipsAndSaysWhenThereIsNothingToSkip() {
        play(at: 20)
        XCTAssertTrue(windowKey("x", code: 7))
        XCTAssertTrue(seeks.isEmpty)
        XCTAssertEqual(announced.last, Strings.text(.skipNothing))
        play(at: 5)
        XCTAssertTrue(windowKey("x", code: 7))
        XCTAssertEqual(seeks.first?.0, 10)
    }

    func testNeverModeOffersNothing() {
        settings.skipIntro = .never
        series.settingsChanged()
        play(at: 5)
        XCTAssertTrue(controls.view.skipPrompt.isHidden)
        XCTAssertTrue(seeks.isEmpty)
    }

    func testAutomaticModeCountsDownSkipsAndOffersTheUndo() {
        settings.skipIntro = .auto
        play(at: 5)
        XCTAssertNotNil(controls.view.skipPrompt.message)
        XCTAssertTrue(seeks.isEmpty)
        advance(3_100)
        play(at: 5.3)
        XCTAssertEqual(seeks.first?.0, 10)
        controls.localState.position = 10
        advance(250)
        series.tick()
        XCTAssertEqual(series.skipShown, .undo(.intro))
        XCTAssertEqual(controls.view.skipPrompt.label, Strings.text(.skipUndo))
        XCTAssertEqual(controls.view.skipPrompt.message, Strings.text(.skippedIntro))
        click(controls.view.skipPrompt)
        XCTAssertEqual(seeks.count, 2)
        XCTAssertLessThan(seeks[1].0, 10)
        XCTAssertTrue(controls.view.skipPrompt.isHidden)
    }

    func testTheButtonFollowsTheBarSlideAndFocusWalksThroughIt() {
        play(at: 5)
        let prompt = controls.view.skipPrompt
        let shownY = prompt.frame.minY
        controls.view.setShown(false, animated: false)
        XCTAssertFalse(prompt.isHidden, "the button stays when the bar goes")
        XCTAssertEqual(prompt.frame.minY, shownY + Theme.barSlide, accuracy: 0.01)
        controls.view.setShown(true, animated: false)
        XCTAssertEqual(prompt.frame.minY, shownY, accuracy: 0.01)
        // Tab reaches the button after the bar's controls; Return presses it.
        var steps = 0
        while controls.focusedPrompt == nil, steps < 30 {
            XCTAssertNil(controls.handle(key(48)))
            steps += 1
        }
        XCTAssertTrue(controls.focusedPrompt === prompt)
        XCTAssertNil(controls.handle(key(KeyMap.returnKey)))
        XCTAssertEqual(seeks.count, 1)
        XCTAssertNil(controls.focusedPrompt)
    }

    // MARK: Next episode

    func testTheCountdownButtonShowsAtTheCreditsAndEscCancelsAndReoffersTheSkip() {
        play(at: 31)
        let next = controls.view.nextPrompt
        XCTAssertFalse(next.isHidden)
        XCTAssertTrue(controls.view.skipPrompt.isHidden, "the next episode owns the credits")
        XCTAssertNotNil(next.countdown)
        XCTAssertEqual(next.accessibilityHelp(), Strings.format(.nextEpisodeTitle, ["episode": "S01E02 · The Second"]))
        XCTAssertTrue(announced.contains(Strings.format(.nextEpisodeTitle, ["episode": "S01E02 · The Second"])))
        let bar = controls.view.barFrame()
        XCTAssertEqual(next.convert(next.buttonRect, to: controls.view).maxX, bar.maxX, accuracy: 0.5)
        XCTAssertEqual(next.countdown?.running, true)
        play(at: 31, paused: true)
        XCTAssertEqual(controls.view.nextPrompt.countdown?.running, false)
        play(at: 31)
        XCTAssertNotNil(controls.handle(key(KeyMap.escape, mods: .shift)))
        XCTAssertFalse(controls.view.nextPrompt.isHidden, "a modified Esc does nothing")
        XCTAssertNil(controls.handle(key(KeyMap.escape)))
        XCTAssertTrue(controls.view.nextPrompt.isHidden)
        XCTAssertEqual(series.skipShown, .offer(.credits))
        XCTAssertFalse(controls.view.skipPrompt.isHidden)
        XCTAssertEqual(announced.last, Strings.text(.nextEpisodeCancelled))
        // Cancelled: the file ends and playback stays.
        XCTAssertEqual(series.fileEnded(), .stop)
        XCTAssertEqual(steps, 0)
    }

    func testReturnAndAClickPlayTheNextEpisodeAtOnce() {
        play(at: 31)
        XCTAssertNil(controls.handle(key(KeyMap.returnKey)))
        XCTAssertEqual(steps, 1)
        load(clips.first, duration: 40, chapters: clips.chapters)
        play(at: 31)
        click(controls.view.nextPrompt)
        XCTAssertEqual(steps, 2)
    }

    func testTheCountdownRunsOutAndStartsTheNextEpisode() {
        play(at: 31)
        for _ in 0..<42 {
            advance(250)
            play(at: 31)
        }
        XCTAssertEqual(steps, 1)
        XCTAssertTrue(controls.view.nextPrompt.isHidden)
    }

    /// Nobody touches anything: the countdown runs out by itself and the next episode starts, once.
    func testWithNobodyTouchingTheNextEpisodeStartsWhenTheCountdownRunsOut() {
        play(at: 31)
        XCTAssertFalse(controls.view.nextPrompt.isHidden)
        for _ in 0..<45 {
            advance(250)
            play(at: 31)
        }
        XCTAssertEqual(steps, 1)
        XCTAssertEqual(stepLoads, [controls.loadID])
        XCTAssertTrue(controls.view.nextPrompt.isHidden)
    }

    func testTheLastEpisodeShowsNoCountdownAndStartsNothing() {
        playlist = ([clips.first, clips.second], 1)
        controls.folder = (1, 2)
        load(clips.second, duration: 40, chapters: [])
        series.playlistChanged()
        for position in [26.0, 30, 35, 39.9] {
            advance(5_000)
            play(at: position)
            XCTAssertTrue(controls.view.nextPrompt.isHidden)
        }
        XCTAssertEqual(series.fileEnded(), .continue)
        XCTAssertEqual(steps, 0)
    }

    func testNoCountdownWithoutAFollowingEpisodeOrWithTheSettingOff() {
        playlist = ([clips.first, clips.holiday], 0)
        series.playlistChanged()
        play(at: 31)
        XCTAssertTrue(controls.view.nextPrompt.isHidden)
        XCTAssertEqual(series.skipShown, .offer(.credits))
        XCTAssertTrue(controls.view.skipPrompt.isHidden == false)
        playlist = ([clips.first, clips.second], 0)
        settings.autoNextEpisode = false
        series.settingsChanged()
        series.playlistChanged()
        play(at: 31)
        XCTAssertTrue(controls.view.nextPrompt.isHidden)
        XCTAssertEqual(series.fileEnded(), .continue)
    }

    func testTheEndOfFileAdvancesWhenTheCountdownWasWaiting() {
        play(at: 39.9)
        XCTAssertEqual(series.fileEnded(), .advanced)
        XCTAssertEqual(steps, 1)
    }

    // MARK: Files chosen together

    func testFilesChosenTogetherGoOnWithoutTheNextEpisodeAndStayAfterTheLast() {
        settings.autoNextEpisode = false
        series.settingsChanged()
        play(at: 31)
        XCTAssertEqual(series.fileEnded(), .continue)
        selection = true
        XCTAssertEqual(series.fileEnded(), .advanced)
        XCTAssertEqual(stepLoads, [controls.loadID])
        XCTAssertTrue(series.tvEnded())
        controls.folder = (1, 2)
        XCTAssertEqual(series.fileEnded(), .continue)
        XCTAssertFalse(series.tvEnded())
        XCTAssertEqual(steps, 1)
    }

    func testTheSleepTimerAndACancelledCountdownKeepASelectionAtTheEnd() {
        selection = true
        series.sleepTimer.set(setting: .endOfFile, nowMs: nowMs)
        XCTAssertFalse(series.tvEnded())
        XCTAssertEqual(series.fileEnded(), .stop)
        series.sleepTimer.set(setting: .off, nowMs: nowMs)
        series.sleepStopped = false
        play(at: 31)
        series.nextCancel()
        XCTAssertEqual(series.fileEnded(), .stop)
        XCTAssertFalse(series.tvEnded())
        XCTAssertEqual(steps, 0)
    }

    func testAQuestionHoldsTheNextFileUntilItIsAnswered() {
        selection = true
        question = true
        play(at: 40, paused: true)
        controls.localState.eofReached = true
        XCTAssertEqual(series.fileEnded(), .wait)
        advance(250)
        series.tick()
        XCTAssertEqual(steps, 0)
        question = false
        advance(250)
        series.tick()
        XCTAssertEqual(steps, 1)
        XCTAssertNil(series.heldEnd)
    }

    func testPlayingTheFileAgainForgetsTheHeldEnd() {
        selection = true
        question = true
        play(at: 40, paused: true)
        controls.localState.eofReached = true
        XCTAssertEqual(series.fileEnded(), .wait)
        controls.localState.eofReached = false
        play(at: 2)
        XCTAssertNil(series.heldEnd)
        question = false
        play(at: 3)
        XCTAssertEqual(steps, 0)
    }

    func testRepeatFolderStartsAgainAtTheLastFile() {
        controls.folder = (1, 2)
        controls.setRepeat(.folder)
        XCTAssertEqual(series.fileEnded(), .advanced)
        XCTAssertEqual(steps, 1)
    }

    func testRepeatFileWinsOverASelection() {
        selection = true
        controls.setRepeat(.file)
        XCTAssertFalse(series.tvEnded())
        XCTAssertEqual(series.fileEnded(), .continue)
        XCTAssertEqual(steps, 0)
    }

    // MARK: Picture-in-picture

    private func enterPip() throws {
        window.videoSize = NSSize(width: 160, height: 90)
        window.enterPip()
        try XCTSkipUnless(window.isPip, "picture-in-picture is not available here")
    }

    func testInPictureInPictureNoButtonShowsAndTheNextEpisodeStartsAtTheEnd() throws {
        try enterPip()
        play(at: 31)
        XCTAssertTrue(controls.view.nextPrompt.isHidden)
        for _ in 0..<80 {
            advance(250)
            play(at: 31)
        }
        XCTAssertEqual(steps, 0, "the countdown is not cut short while nobody can see it")
        play(at: 39.9)
        XCTAssertEqual(series.fileEnded(), .advanced)
        XCTAssertEqual(steps, 1)
        XCTAssertEqual(stepLoads, [controls.loadID])
        XCTAssertTrue(window.isPip, "picture-in-picture stays open")
    }

    func testEnteringPictureInPictureDuringTheCountdownHidesItAndTheFileGoesOnToItsEnd() throws {
        play(at: 31)
        XCTAssertFalse(controls.view.nextPrompt.isHidden)
        try enterPip()
        XCTAssertTrue(controls.view.nextPrompt.isHidden)
        advance(15_000)
        play(at: 35)
        XCTAssertEqual(steps, 0)
        XCTAssertEqual(series.fileEnded(), .advanced)
        XCTAssertEqual(steps, 1, "once, not twice")
    }

    func testLeavingPictureInPictureAfterTheTriggerShowsTheCountdownAgain() throws {
        try enterPip()
        play(at: 20)
        play(at: 31)
        window.leavePip(animated: false)
        play(at: 32)
        XCTAssertFalse(controls.view.nextPrompt.isHidden)
        XCTAssertEqual(steps, 0)
        for _ in 0..<45 {
            advance(250)
            play(at: 33)
        }
        XCTAssertEqual(steps, 1, "once")
    }

    func testTheLastEpisodeStartsNothingInPictureInPicture() throws {
        playlist = ([clips.first, clips.second], 1)
        controls.folder = (1, 2)
        load(clips.second, duration: 40, chapters: [])
        series.playlistChanged()
        try enterPip()
        play(at: 39.9)
        XCTAssertEqual(series.fileEnded(), .continue)
        XCTAssertEqual(steps, 0)
    }

    func testAnEscBeforeEnteringPictureInPictureKeepsTheNextEpisodeFromStarting() throws {
        play(at: 31)
        XCTAssertNil(controls.handle(key(KeyMap.escape)))
        try enterPip()
        play(at: 39.9)
        XCTAssertEqual(series.fileEnded(), .stop)
        XCTAssertEqual(steps, 0)
    }

    func testPictureInPictureWithTheSettingOffOrTheSleepTimerOnTheEndOfTheFileStartsNothing() throws {
        try enterPip()
        settings.autoNextEpisode = false
        series.settingsChanged()
        play(at: 39.9)
        XCTAssertEqual(series.fileEnded(), .continue)
        settings.autoNextEpisode = true
        series.settingsChanged()
        series.setSleepTimer(.endOfFile)
        XCTAssertEqual(series.fileEnded(), .stop)
        XCTAssertEqual(steps, 0)
    }

    // MARK: Panels, casting, files

    func testAPanelHidesBothButtonsAndHoldsTheCountdown() {
        play(at: 31)
        XCTAssertFalse(controls.view.nextPrompt.isHidden)
        controls.gearSource = GearSource(
            state: { [unowned self] in
                var state = MenuState()
                state.hasMedia = true
                state.loadId = controls.loadID.map(Int64.init)
                return state
            }, run: { _ in })
        controls.bar.settings.onClick?()
        settle()
        XCTAssertTrue(controls.gearOpen)
        XCTAssertTrue(controls.view.nextPrompt.isHidden)
        XCTAssertTrue(controls.view.skipPrompt.isHidden)
        let before = nowMs
        advance(15_000)
        series.tick()
        XCTAssertTrue(controls.view.nextPrompt.isHidden)
        controls.closeGear()
        settle()
        advance(100)
        series.tick()
        XCTAssertFalse(controls.view.nextPrompt.isHidden, "the held countdown starts again, it did not run out (\(before))")
        XCTAssertEqual(steps, 0)
    }

    func testAnotherFileEmptiesTheButtonsAndALostFileStopsTheClock() {
        play(at: 5)
        XCTAssertFalse(controls.view.skipPrompt.isHidden)
        load(clips.second, duration: 5, chapters: [])
        XCTAssertTrue(controls.view.skipPrompt.isHidden)
        XCTAssertEqual(series.skipShown, .hidden)
        play(at: 4)
        XCTAssertFalse(series.isTicking, "nothing left for the clock to do")
        controls.mediaFailed()
        series.tick()
        XCTAssertFalse(series.isTicking)
        XCTAssertTrue(controls.view.nextPrompt.isHidden)
    }

    func testAnAudioFileGetsNoButtons() {
        controls.fileLoaded(MediaInfo(
            path: clips.second, duration: 40, title: nil, kind: .audio, artist: nil, album: nil, videoWidth: 0, videoHeight: 0,
            tracks: [], chapters: clips.chapters, resumePosition: nil, projection: Look360Defaults.flat, insta360MissingTwin: false,
            insta360MissingLens: false, insta360Preview: false, videoRotation: 0))
        play(at: 5)
        XCTAssertTrue(controls.view.skipPrompt.isHidden)
        play(at: 31)
        XCTAssertTrue(controls.view.nextPrompt.isHidden)
    }

    // MARK: Sleep timer

    func testTheTKeyWalksTheLadderAndSaysWhatItSet() {
        XCTAssertTrue(windowKey("t", code: 17))
        XCTAssertEqual(series.sleepTimer.setting(), .minutes(minutes: 15))
        XCTAssertEqual(announced.last, Strings.format(.osdSleepMinutes, ["minutes": "15"]))
        for _ in 0..<5 { _ = windowKey("t", code: 17) }
        XCTAssertEqual(series.sleepTimer.setting(), .endOfPlaylist)
        _ = windowKey("t", code: 17)
        XCTAssertEqual(series.sleepTimer.setting(), .off)
        XCTAssertEqual(announced.last, Strings.text(.osdSleepOff))
    }

    func testTheMenuAndTheGearPanelListTheTimerAndRunItsChoices() {
        var state = MenuState()
        state.hasMedia = true
        state.loadId = controls.loadID.map(Int64.init)
        state.sleep = SleepMenuState(setting: .minutes(minutes: 30), minutesLeft: 12, action: .suspend)
        let entries = MenuModel.part(.sleep, state)
        XCTAssertEqual(entries.count, 7 + 1 + 4)
        let checked = entries.compactMap { entry -> MenuAction? in
            if case .item(let action, _, _, _, _, true, _) = entry { action } else { nil }
        }
        XCTAssertEqual(checked, [.sleepSetting(.minutes(minutes: 30)), .sleepAction(.suspend)])
        let title = sleepMenuTitle(setting: state.sleep.setting, minutesLeft: state.sleep.minutesLeft)
        XCTAssertTrue(title.contains("12"))
        XCTAssertTrue(MenuModel.playback(state).contains { $0.title == title })
        var model = GearPanelModel(state: state, maxHeight: 400, focusVisible: false)
        let row = model.items.firstIndex { $0.target == .sleep }
        XCTAssertNotNil(row)
        XCTAssertEqual(model.items[row!].valueText, Strings.format(.sleepMinutes, ["minutes": "12"]))
        _ = model.click(.item(row!), state)
        XCTAssertEqual(model.view, .sleep)
        XCTAssertEqual(model.items.filter { !$0.isDivider }.count, 11)
        let pick = model.items.firstIndex { $0.kind == .action(action: .sleepSetting(.endOfFile), kind: .radio, checked: false) }!
        XCTAssertEqual(model.click(.item(pick), state), .pick(.sleepSetting(.endOfFile)))
        // The action chosen is remembered in the settings.
        series.setSleepAction(.shutdown)
        XCTAssertEqual(settings.sleepAction, .shutdown)
    }

    func testAMinutesTimerFadesTheVolumeThenPausesAndGivesTheVolumeBack() {
        controls.localState.volume = 80
        series.setSleepTimer(.minutes(minutes: 15))
        XCTAssertTrue(series.isTicking)
        advance(15 * 60_000 - 5_000)
        play(at: 12)
        XCTAssertEqual(volumes.last ?? 0, 0.5, accuracy: 0.02)
        advance(6_000)
        play(at: 13)
        XCTAssertEqual(pauses, 1)
        XCTAssertEqual(volumes.last, 1, "the fade ends and the user's volume plays again")
        XCTAssertFalse(series.fading)
        XCTAssertEqual(controls.localState.volume, 80, "the fade never touches the user's volume")
        XCTAssertEqual(announced.last, Strings.text(.osdSleepPaused))
    }

    func testPassthroughBeginningDuringTheFadeGivesTheVolumeBack() {
        controls.localState.volume = 70
        series.setSleepTimer(.minutes(minutes: 15))
        advance(15 * 60_000 - 4_000)
        play(at: 12)
        XCTAssertTrue(series.fading)
        let faded = volumes.count
        controls.localState.audioPassthrough = true
        advance(1_000)
        play(at: 13)
        XCTAssertFalse(series.fading, "the receiver has the volume now")
        XCTAssertEqual(volumes.last, 1)
        XCTAssertGreaterThan(volumes.count, faded)
        advance(1_000)
        play(at: 14)
        XCTAssertEqual(volumes.count, faded + 1, "the fade does not touch the volume again")
    }

    func testTurningTheTimerOffGivesTheVolumeBack() {
        controls.localState.volume = 70
        series.setSleepTimer(.minutes(minutes: 15))
        advance(15 * 60_000 - 2_000)
        play(at: 12)
        XCTAssertTrue(series.fading)
        series.setSleepTimer(.off)
        XCTAssertEqual(volumes.last, 1)
        XCTAssertFalse(series.fading)
    }

    func testEndOfFileStopsAtTheEndAndStopsAutomaticAdvance() {
        series.setSleepTimer(.endOfFile)
        play(at: 31)
        XCTAssertTrue(controls.view.nextPrompt.isHidden, "the timer waits for this file's end: no next episode")
        XCTAssertEqual(series.fileEnded(), .stop)
        XCTAssertEqual(pauses, 1)
        XCTAssertEqual(steps, 0)
    }

    func testEndOfPlaylistPlaysThroughAndStopsAfterTheLastFile() {
        series.setSleepTimer(.endOfPlaylist)
        XCTAssertEqual(series.fileEnded(), .advanced)
        XCTAssertEqual(steps, 1)
        controls.folder = (1, 2)
        playlist = ([clips.first, clips.second], 1)
        XCTAssertEqual(series.fileEnded(), .stop)
        XCTAssertEqual(pauses, 1)
    }

    func testCloseQuitsTheAppAndGivesTheVolumeBack() {
        settings.sleepAction = .close
        controls.localState.volume = 90
        series.setSleepTimer(.endOfFile)
        series.fileEnded()
        XCTAssertEqual(quits, 1)
        XCTAssertEqual(pauses, 0)
    }

    func testSleepingTheMacWaitsForTheCountdownAndCancelKeepsItOn() {
        settings.sleepAction = .suspend
        series.setSleepTimer(.endOfFile)
        XCTAssertEqual(series.fileEnded(), .stop)
        XCTAssertEqual(dialogs.count, 1)
        XCTAssertTrue(dialogs[0].text.contains("30"))
        XCTAssertEqual(pauses, 1)
        XCTAssertNotNil(series.countdown)
        XCTAssertTrue(power.calls.isEmpty, "nothing happens before the answer")
        advance(1_100)
        series.tick()
        XCTAssertEqual(announced.last, Strings.format(.sleepCountdownOsdSuspend, ["seconds": "29"]))
        XCTAssertEqual(dialogs[0].texts.last, Strings.format(.sleepCountdownSuspend, ["seconds": "29"]))
        dialogs[0].answer(0)
        XCTAssertNil(series.countdown)
        XCTAssertTrue(power.calls.isEmpty)
        XCTAssertEqual(announced.last, Strings.text(.osdSleepCancelled))
    }

    func testDoItNowAndTheDeadlineCarryTheActionOutOnlyThen() {
        settings.sleepAction = .suspend
        series.setSleepTimer(.endOfFile)
        series.fileEnded()
        dialogs[0].answer(1)
        XCTAssertEqual(power.calls, ["sleep"])

        settings.sleepAction = .shutdown
        series.setSleepTimer(.endOfFile)
        series.fileEnded()
        XCTAssertEqual(dialogs.count, 2)
        XCTAssertTrue(dialogs[1].text.contains(Strings.format(.sleepCountdownShutdown, ["seconds": "30"])))
        advance(31_000)
        series.tick()
        XCTAssertTrue(dialogs[1].closedByApp)
        XCTAssertEqual(power.calls, ["sleep", "shutDown"])
    }

    func testTheNextEpisodeIsStartedForTheFileItWasDecidedFor() {
        play(at: 31)
        XCTAssertNil(controls.handle(key(KeyMap.returnKey)))
        XCTAssertEqual(stepLoads, [controls.loadID])
    }

    func testTheCountdownDoesNotStartTheNextFileInTheTickWhereTheTimerPauses() {
        series.setSleepTimer(.minutes(minutes: 15))
        play(at: 31)
        XCTAssertFalse(controls.view.nextPrompt.isHidden)
        advance(10_300 + 15 * 60_000)
        // The countdown has run out in the same tick where the timer ends: pausing is on its way.
        play(at: 41)
        XCTAssertEqual(pauses, 1)
        XCTAssertEqual(steps, 0)
        // Once the player reports the pause the hold is over, and the paused file keeps the countdown frozen.
        controls.localState.paused = true
        series.stateChanged(old: controls.localState)
        XCTAssertFalse(series.sleepStopped)
    }

    func testADialogThatNeverAppearsEndsAsCancelledAndAnAnswerAtOnceIsKept() {
        settings.sleepAction = .shutdown
        series.hooks.presentCountdown = { _, answer in
            // The window is not there: the answer comes straight away.
            answer(0)
            return FakeCountdownDialog(text: "", answer: answer)
        }
        series.setSleepTimer(.endOfFile)
        series.fileEnded()
        XCTAssertNil(series.countdown)
        XCTAssertTrue(power.calls.isEmpty)
        XCTAssertEqual(announced.last, Strings.text(.osdSleepCancelled))
    }

    func testTheVolumeComesBackWhenCastingStartsOrTheFileGoes() {
        controls.localState.volume = 80
        series.setSleepTimer(.minutes(minutes: 15))
        advance(15 * 60_000 - 5_000)
        play(at: 12)
        XCTAssertTrue(series.fading)
        controls.mediaFailed()
        XCTAssertFalse(series.fading)
        XCTAssertEqual(volumes.last, 1)
        XCTAssertEqual(controls.localState.volume, 80, "what is saved is the user's volume, never the faded one")
    }

    // MARK: Review fixes

    /// A sleep or shut-down countdown is waiting with its sheet up.
    private func armPowerCountdown() -> FakeCountdownDialog {
        settings.sleepAction = .shutdown
        series.setSleepTimer(.endOfFile)
        series.fileEnded()
        XCTAssertNotNil(series.countdown)
        return dialogs[dialogs.count - 1]
    }

    private func assertWithdrawn(_ dialog: FakeCountdownDialog, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertNil(series.countdown, file: file, line: line)
        XCTAssertTrue(dialog.closedByApp, "the sheet is closed too", file: file, line: line)
        advance(40_000)
        series.tick()
        XCTAssertTrue(power.calls.isEmpty, "the Mac is left alone", file: file, line: line)
    }

    func testOpeningAnotherFileWithdrawsTheCountdown() {
        let dialog = armPowerCountdown()
        load(clips.second, duration: 40, chapters: [])
        assertWithdrawn(dialog)
    }

    func testAFileThatFailsWithdrawsTheCountdown() {
        let dialog = armPowerCountdown()
        controls.mediaFailed()
        assertWithdrawn(dialog)
    }

    func testCastingStartingWithdrawsTheCountdownAndGivesTheVolumeBack() {
        controls.localState.volume = 80
        let dialog = armPowerCountdown()
        controls.cast.accept(CastSnapshot(
            devices: [], searching: false,
            session: CastSessionInfo(deviceName: "Salotto", phase: .playing, position: 30, duration: 120, volume: 40, muted: false, leaving: false, takesCommands: true),
            seq: 1))
        series.overlayChanged()
        assertWithdrawn(dialog)
    }

    func testTurningTheTimerOffWithdrawsTheCountdown() {
        let dialog = armPowerCountdown()
        series.setSleepTimer(.off)
        assertWithdrawn(dialog)
    }

    func testTheEndOfFileDoesNotStartTheNextEpisodeWhenTheTimerJustFired() {
        play(at: 39.9)
        series.sleepStopped = true
        XCTAssertEqual(series.fileEnded(), .stop)
        XCTAssertEqual(steps, 0)
    }

    func testAFileAlreadyPausedWhenTheTimerFiresIsFreeAgainWhenTheUserResumes() {
        controls.localState.paused = true
        series.setSleepTimer(.minutes(minutes: 15))
        advance(15 * 60_000 + 1_000)
        series.tick()
        XCTAssertTrue(series.sleepStopped)
        let old = controls.localState
        controls.localState.paused = false
        series.stateChanged(old: old)
        XCTAssertFalse(series.sleepStopped)
    }

    func testAStaleNextStepDoesNothingAtAll() {
        controls.folder = (1, 2)
        let load = controls.loadID
        let before = announced.count
        controls.stepFile(forward: true, play: true, expecting: (load ?? 0) + 1)
        XCTAssertEqual(announced.count, before, "not even the last-file notice")
        controls.stepFile(forward: true, play: true, expecting: load)
        XCTAssertEqual(announced.last, Strings.lastFile)
    }

    func testTheSheetAnswersEscWhateverTheLanguage() {
        let sheet = SheetCountdown(window: nil, text: "x") { _ in }
        XCTAssertEqual(sheet.alert.buttons[0].keyEquivalent, "\u{1b}")
        XCTAssertEqual(sheet.alert.buttons[1].keyEquivalent, "")
    }

    func testAnEscapedOrClosedDialogKeepsTheMacOn() {
        settings.sleepAction = .shutdown
        series.setSleepTimer(.endOfFile)
        series.fileEnded()
        dialogs[0].answer(nil)
        XCTAssertTrue(power.calls.isEmpty)
    }

    // MARK: Settings and playlist

    func testTheSettingsPanelHasTheTwoRowsAndTheirChoicesAreApplied() {
        let rows = SettingsRows.rows(for: settings)
        let skip = rows.first { $0.id == .skipIntro }
        XCTAssertEqual(skip?.label, Strings.text(.settingSkipIntro))
        XCTAssertEqual(skip?.selected, 0)
        XCTAssertEqual(rows.first { $0.id == .autoNextEpisode }?.selected, 1)
        var changed = settings!
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .skipIntro, index: 1), to: &changed))
        XCTAssertEqual(changed.skipIntro, .auto)
        XCTAssertTrue(SettingsRows.apply(SettingsChange(row: .autoNextEpisode, index: 0), to: &changed))
        XCTAssertFalse(changed.autoNextEpisode)
    }

    func testThePlaylistShowsEpisodeLabelsAndPlainNamesForOtherFiles() {
        let model = PlaylistPanelModel(width: 400, height: 400, paths: [clips.first, clips.second, clips.holiday], current: 0)
        XCTAssertEqual(model.names, ["S01E01 · Pilot", "S01E02 · The Second", "holiday.mkv"])
    }
}
