import AppKit
import LanternaCore
import Testing

@testable import Lanterna

@Suite struct SeriesRulesTests {
    private func segment(_ kind: ChapterKind, _ start: Double, _ end: Double) -> SkipSegment {
        SkipSegment(kind: kind, start: start, end: end)
    }

    @Test func endSkipYieldsToEligibleAutoplayBeforeTheCountdownShows() {
        let credits = segment(.credits, 1300, 1400)
        let preview = segment(.preview, 1350, 1400)
        let intro = segment(.intro, 60, 150)
        let earlyCredits = segment(.credits, 90, 180)
        #expect(SeriesRules.endSkipYieldsToNext(segment: credits, duration: 1400, nextShown: false, autoplayEligible: true))
        #expect(SeriesRules.endSkipYieldsToNext(segment: preview, duration: 1400, nextShown: false, autoplayEligible: true))
        #expect(SeriesRules.endSkipYieldsToNext(segment: credits, duration: 1400, nextShown: true, autoplayEligible: true))
        // Cancelling or disabling autoplay lets the end skip appear.
        #expect(!SeriesRules.endSkipYieldsToNext(segment: credits, duration: 1400, nextShown: false, autoplayEligible: false))
        #expect(!SeriesRules.endSkipYieldsToNext(segment: preview, duration: 1400, nextShown: false, autoplayEligible: false))
        // Start skips and a credits song in the first half do not yield before the countdown shows.
        #expect(!SeriesRules.endSkipYieldsToNext(segment: intro, duration: 1400, nextShown: true, autoplayEligible: true))
        #expect(!SeriesRules.endSkipYieldsToNext(segment: earlyCredits, duration: 1400, nextShown: false, autoplayEligible: true))
        #expect(SeriesRules.undoYieldsToNext(kind: .credits, nextShown: true))
        #expect(!SeriesRules.undoYieldsToNext(kind: .intro, nextShown: true))
    }

    @Test func theNextEpisodeButtonTakesOnlyFreshUnmodifiedPresses() {
        func key(_ code: UInt16, _ mods: NSEvent.ModifierFlags = [], repeating: Bool = false, focus: Bool = false, active: Bool = true)
            -> SeriesRules.PromptKey?
        {
            SeriesRules.nextPromptKey(keyCode: code, modifiers: mods, isRepeat: repeating, hasFocus: focus, promptActive: active)
        }
        #expect(key(KeyMap.escape) == .cancel)
        // Esc cancels even while another control holds the focus.
        #expect(key(KeyMap.escape, focus: true) == .cancel)
        #expect(key(KeyMap.escape, repeating: true) == nil)
        #expect(key(KeyMap.escape, .control) == nil)
        #expect(key(KeyMap.escape, .option) == nil)
        #expect(key(KeyMap.returnKey) == .playNow)
        #expect(key(KeyMap.keypadEnter) == .playNow)
        // ⌥↩ and ⇧↩ stay what they are; a focused control keeps Return.
        #expect(key(KeyMap.returnKey, .option) == nil)
        #expect(key(KeyMap.returnKey, .shift) == nil)
        #expect(key(KeyMap.returnKey, repeating: true) == nil)
        #expect(key(KeyMap.returnKey, focus: true) == nil)
        #expect(key(KeyMap.escape, active: false) == nil)
    }

    @Test func theEndOfAFileFollowsTheCountdownTheTimerAndTheCancel() {
        func end(_ stopped: Bool = false, held: Bool = false, finished: Bool = false, cancelled: Bool = false, through: Bool = false, last: Bool = false)
            -> SeriesRules.FileEnd
        {
            SeriesRules.fileEnd(
                sleepStopped: stopped, overlayHeld: held, nextFinishedAtEnd: finished, nextCancelled: cancelled,
                sleepPlaysThrough: through, isLast: last)
        }
        // A cancelled countdown stops even with the timer set to the end of the playlist.
        #expect(end(cancelled: true, through: true) == .stop)
        #expect(end(held: true, finished: true, through: true) == .stop)
        #expect(end(through: true) == .advanced)
        #expect(end(finished: true) == .advanced)
        #expect(end() == .carryOn)
        #expect(end(through: true, last: true) == .carryOn)
        #expect(end(true) == .stop)
    }

    @Test func inPictureInPictureTheNextEpisodeStartsAtTheRealEndWhenTheCountdownWouldHaveBeenAllowed() {
        func end(
            pip: Bool = true, eligible: Bool = true, stopped: Bool = false, held: Bool = false, cancelled: Bool = false,
            finished: Bool = false, last: Bool = false
        ) -> SeriesRules.FileEnd {
            SeriesRules.fileEnd(
                sleepStopped: stopped, overlayHeld: held, nextFinishedAtEnd: finished, nextCancelled: cancelled, sleepPlaysThrough: false,
                isLast: last, pip: pip, pipEligible: eligible)
        }
        #expect(end() == .advanced)
        // Not in picture-in-picture nothing changes: no countdown seen, nothing starts by itself.
        #expect(end(pip: false) == .carryOn)
        // Cancelled with Esc, setting off / repeat / A-B / end-of-file timer / not an episode / last one (not eligible).
        #expect(end(cancelled: true) == .stop)
        #expect(end(eligible: false) == .carryOn)
        #expect(end(eligible: false, last: true) == .carryOn)
        // The sleep timer that just fired, and a panel (or a cast) holding the prompts, win.
        #expect(end(stopped: true) == .stop)
        #expect(end(held: true) == .stop)
        // A countdown that was already running when picture-in-picture began still starts once.
        #expect(end(eligible: false, finished: true) == .advanced)
    }

    @Test func theSleepKeyWalksTheLadderAndComesBackToOff() {
        var setting = SleepSetting.off
        var seen: [SleepSetting] = []
        for _ in SeriesRules.sleepLadder {
            setting = SeriesRules.nextSleepSetting(after: setting)
            seen.append(setting)
        }
        #expect(seen.first == .minutes(minutes: 15))
        #expect(seen.last == .off)
        #expect(seen.contains(.endOfFile))
        #expect(seen.contains(.endOfPlaylist))
        // A value that is not on the ladder restarts it.
        #expect(SeriesRules.nextSleepSetting(after: .minutes(minutes: 7)) == .minutes(minutes: 15))
    }

    @Test func theMessageOfAMinutesTimerShowsWhatIsLeft() {
        let text = SeriesRules.sleepStateText(.minutes(minutes: 30), minutesLeft: 12)
        #expect(text.contains("12"))
        #expect(!text.contains("30"))
    }

    @Test func onlyThePressedButtonOrAnUnansweredDeadlineGoesAhead() {
        #expect(SeriesRules.powerAnswer(chosen: 1, withdrawn: false) == .now)
        #expect(SeriesRules.powerAnswer(chosen: 0, withdrawn: false) == .cancelled)
        #expect(SeriesRules.powerAnswer(chosen: nil, withdrawn: false) == .cancelled)
        #expect(SeriesRules.powerAnswer(chosen: nil, withdrawn: true) == .expired)
        // A Cancel that arrives with the deadline still cancels.
        #expect(SeriesRules.powerAnswer(chosen: 0, withdrawn: true) == .cancelled)
        #expect(SeriesRules.powerGoesAhead(.now, deadlinePassed: false))
        #expect(SeriesRules.powerGoesAhead(.expired, deadlinePassed: true))
        #expect(!SeriesRules.powerGoesAhead(.expired, deadlinePassed: false))
        #expect(!SeriesRules.powerGoesAhead(.cancelled, deadlinePassed: true))
    }

    @Test func theKeysAreInTheTableAndTheMap() {
        func action(_ key: String) -> KeyAction? { KeyMap.action(keyCode: 0, characters: key, modifiers: []) }
        #expect(action("x") == .skipChapter)
        #expect(action("t") == .cycleSleepTimer)
        #expect(KeyBindings.all.contains { $0.chord == .char("x") && $0.text == .shortcutSkip })
        #expect(KeyMap.action(keyCode: 7, characters: "X", modifiers: [.shift]) == .markIntro)
        #expect(KeyBindings.all.contains { $0.chord == KeyChord(modifiers: .shift, key: .char("x")) && $0.text == .shortcutMarkIntro })
        #expect(KeyBindings.all.contains { $0.chord == .char("t") && $0.text == .shortcutSleepTimer })
    }
}

@Suite struct PromptLayoutTests {
    private typealias Content = PromptLayout.Content

    @Test func startAndEndButtonsAlignWithTheBar() {
        for (label, end) in [("Skip intro", false), ("Skip recap", false), ("Skip credits", true), ("Skip preview", true)] {
            for y in [CGFloat(600), 611] {
                let bar = CGRect(x: 145, y: y, width: 960, height: 60)
                let placed = PromptLayout.layout(skip: Content(label: label, message: nil, end: end), next: nil, bar: bar, available: true)
                let rect = placed.skip!.rect
                #expect(rect.maxY == y - PromptLayout.gapAboveBar)
                #expect(rect.height == 40)
                #expect(end ? rect.maxX == bar.maxX : rect.minX == bar.minX)
            }
        }
    }

    @Test func nextAndStartButtonsShareARowAtOppositeEdges() {
        let bar = CGRect(x: 28, y: 260, width: 424, height: 60)
        let placed = PromptLayout.layout(
            skip: Content(label: "Skip intro", message: nil, end: false), next: Content(label: "Next episode", message: nil, end: true),
            bar: bar, available: true)
        #expect(placed.next!.rect.maxX == bar.maxX)
        #expect(placed.skip!.rect.minY == placed.next!.rect.minY)
        #expect(placed.skip!.rect.maxX < placed.next!.rect.minX)
    }

    @Test func nextWinsOverEndSkipAndItsRemovalRestoresTheSkip() {
        let bar = CGRect(x: 28, y: 260, width: 424, height: 60)
        let credits = Content(label: "Skip credits", message: nil, end: true)
        let both = PromptLayout.layout(skip: credits, next: Content(label: "Next episode", message: nil, end: true), bar: bar, available: true)
        #expect(!both.skip!.visible)
        #expect(both.next!.visible)
        let alone = PromptLayout.layout(skip: credits, next: nil, bar: bar, available: true)
        #expect(alone.skip!.visible)
        #expect(alone.skip!.rect.maxX == bar.maxX)
    }

    @Test func aNarrowCollisionHidesTheStartButtonAndAPanelHidesBoth() {
        let narrow = CGRect(x: 8, y: 200, width: 210, height: 60)
        let skip = Content(label: "Skip intro and credits", message: nil, end: false)
        let next = Content(label: "Next episode", message: nil, end: true)
        let collided = PromptLayout.layout(skip: skip, next: next, bar: narrow, available: true)
        #expect(!collided.skip!.visible)
        #expect(collided.next!.rect.maxX == narrow.maxX)
        let covered = PromptLayout.layout(skip: skip, next: next, bar: narrow, available: false)
        #expect(!covered.skip!.visible && !covered.next!.visible)
        let wide = PromptLayout.layout(skip: skip, next: next, bar: CGRect(x: 8, y: 200, width: 424, height: 60), available: true)
        #expect(wide.skip!.visible && wide.next!.visible)
    }

    @Test func aButtonThatDoesNotFitAboveTheBarIsNotShown() {
        let placed = PromptLayout.layout(skip: Content(label: "Skip", message: nil, end: false), next: nil, bar: CGRect(x: 0, y: 30, width: 400, height: 60), available: true)
        #expect(!placed.skip!.visible)
    }

    @Test func theCountdownFillsFromLeftToRightAndFreezesWhilePaused() {
        let total = nextEpisodeCountdownMs()
        #expect(CountdownClock.progress(remainingMs: total + 1, total: total) == 0)
        #expect(CountdownClock.progress(remainingMs: total / 2, total: total) == 0.5)
        #expect(CountdownClock.progress(remainingMs: 0, total: total) == 1)
        let running = CountdownClock(remainingMs: total, capturedAt: 100, running: true)
        #expect(running.progress(at: 100, total: total) == 0)
        #expect(abs(running.progress(at: 101.25, total: total) - 0.125) < 1e-9)
        #expect(running.progress(at: 115, total: total) == 1)
        let paused = CountdownClock(remainingMs: 4000, capturedAt: 100, running: false)
        #expect(abs(paused.progress(at: 100, total: total) - 0.6) < 1e-9)
        #expect(abs(paused.progress(at: 103, total: total) - 0.6) < 1e-9)
    }
}
