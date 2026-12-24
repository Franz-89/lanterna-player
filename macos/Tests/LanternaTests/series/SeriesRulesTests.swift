import AppKit
import LanternaCore
import Testing

@testable import Lanterna

@Suite struct SeriesRulesTests {
    @Test func theMessageOfAMinutesTimerShowsWhatIsLeft() {
        let text = Strings.sleepState(.minutes(minutes: 30), minutesLeft: 12)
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

    @Test func theKeysOfTheSeriesReachTheirCommands() {
        func action(_ key: String) -> Command? { KeyMap.command(keyCode: 0, characters: key, modifiers: []) }
        #expect(action("x") == .skipIntro)
        #expect(action("t") == .cycleSleepTimer)
        #expect(KeyMap.command(keyCode: 7, characters: "X", modifiers: [.shift]) == .markIntro)
    }
}

