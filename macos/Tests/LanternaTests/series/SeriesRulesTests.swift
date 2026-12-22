import AppKit
import LanternaCore
import Testing

@testable import Lanterna

@Suite struct SeriesRulesTests {
    @Test func theMessageOfAMinutesTimerShowsWhatIsLeft() {
        let text = SeriesRules.sleepStateText(.minutes(minutes: 30), minutesLeft: 12)
        #expect(text.contains("12"))
        #expect(!text.contains("30"))
    }

    @Test func onlyEscapeAndTheReturnKeysReachTheNextEpisodeButton() {
        #expect(SeriesRules.nextKey(keyCode: KeyMap.escape) == .escape)
        #expect(SeriesRules.nextKey(keyCode: KeyMap.returnKey) == .enter)
        #expect(SeriesRules.nextKey(keyCode: KeyMap.keypadEnter) == .enter)
        #expect(SeriesRules.nextKey(keyCode: 0) == nil)
    }

    @Test func aCommandControlOptionOrShiftIsAModifiedPress() {
        #expect(!SeriesRules.isModified([]))
        #expect(!SeriesRules.isModified([.capsLock, .numericPad]))
        for flag: NSEvent.ModifierFlags in [.command, .control, .option, .shift] {
            #expect(SeriesRules.isModified(flag))
        }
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
