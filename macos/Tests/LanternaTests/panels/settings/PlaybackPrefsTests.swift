import AppKit
import Foundation
import LanternaCore
import Testing
@testable import Lanterna

@Suite struct PlaybackPrefsTests {
    @Test func delaysAreSignedWholeMilliseconds() {
        #expect(DelayFormat.millis(0.30000000000000004) == 300)
        #expect(DelayFormat.millis(-0.05) == -50)
        #expect(DelayFormat.signed(300) == "+300")
        #expect(DelayFormat.signed(-50) == "\u{2212}50")
        #expect(DelayFormat.signed(0) == "0")
        #expect(DelayFormat.text(300) == "+300 ms")
        #expect(DelayFormat.menuLabel(-0.05) == "Ritardo: \u{2212}50 ms")
        #expect(DelayFormat.message(audio: false, ms: 300) == "Sottotitoli +300 ms")
        #expect(DelayFormat.message(audio: true, ms: 0) == "Audio 0 ms")
    }

    @Test func repeatCyclesOffFileFolder() {
        #expect(RepeatModes.next(after: .off) == .file)
        #expect(RepeatModes.next(after: .file) == .folder)
        #expect(RepeatModes.next(after: .folder) == .off)
        #expect(RepeatModes.message(.folder) == "Ripetizione: Cartella")
    }

    @Test func subtitleSizesAreTheFourOfWindows() {
        #expect(SubtitleSizes.all.map(\.size) == [.small, .normal, .large, .extraLarge])
        #expect(SubtitleSizes.label(.large) == "Grande")
    }

    // MARK: Keys

    @Test func delayAndDialogueKeys() {
        func action(_ key: String, _ mods: NSEvent.ModifierFlags = []) -> KeyAction? {
            KeyMap.action(keyCode: 255, characters: key, modifiers: mods)
        }
        #expect(action("g") == .subtitleDelay(step: -100))
        #expect(action("h") == .subtitleDelay(step: 100))
        #expect(action("g", .shift) == .audioDelay(step: -50))
        #expect(action("H", .shift) == .audioDelay(step: 50))
        #expect(action("d") == .toggleClearerDialogue)
        // Other shifted letters and command chords stay untouched.
        #expect(action("d", .shift) == nil)
        #expect(action("g", .command) == nil)
        #expect(action("g")?.repeats == true, "Windows repeats the delay keys on hold")
    }

    @Test func theShortcutsPanelListsTheNewKeys() {
        let groups = ShortcutGroups.from(KeyBindings.all)
        func entry(_ key: Key) -> ShortcutEntry? { groups.flatMap(\.entries).first { $0.description == Strings.text(key) } }
        #expect(entry(.shortcutSubDelay)?.alternatives == [["G"], ["H"]])
        #expect(entry(.shortcutAudioDelay)?.alternatives == [["⇧", "G"], ["⇧", "H"]])
        #expect(entry(.clearerDialogue)?.alternatives == [["D"]])
        #expect(entry(.shortcutRepeat)?.alternatives == [["⌘", "R"]])
        #expect(MenuKey.of(.cycleRepeat) == MenuKey(KeyChord.char("r", .command)))
    }

    // MARK: Opening files

    @Test func severalMediaFilesBecomeAPlaylistInOrder() {
        let urls = ["/v/b.mp4", "/v/notes.txt", "/v/a.mkv"].map { URL(fileURLWithPath: $0) }
        #expect(MediaFiles.request(from: urls) == .playlist(["/v/b.mp4", "/v/a.mkv"]))
        #expect(MediaFiles.request(from: Array(urls.prefix(2))) == .single("/v/b.mp4"))
        #expect(MediaFiles.request(from: [URL(fileURLWithPath: "/v/notes.txt")]) == .single("/v/notes.txt"))
        #expect(MediaFiles.request(from: []) == nil)
    }
}

@Suite struct RecentRulesTests {
    private func entry(_ name: String, _ position: Double, _ duration: Double) -> RecentEntry {
        RecentEntry(path: "/v/\(name)", position: position, duration: duration, openedAt: 1)
    }

    @Test func progressAndResumeFollowTheWindowsRules() {
        var e = entry("A & B.mkv", 15, 60)
        #expect(RecentRules.name(e) == "A & B.mkv")
        #expect(RecentRules.progress(e) == 0.25)
        #expect(RecentRules.resumePosition(e, endMargin: 30) == 15)
        e.position = 61
        #expect(RecentRules.progress(e) == 1)
        #expect(RecentRules.resumePosition(e, endMargin: 30) == nil)
        e.position = .nan
        #expect(RecentRules.progress(e) == 0)
    }

    @Test func finishedFilesAreNotContinued() {
        var e = entry("a.mkv", 600, 3600)
        #expect(!RecentRules.isFinished(e, endMargin: 30))
        e.position = 3580
        #expect(RecentRules.isFinished(e, endMargin: 30))
        e.position = 3500; e.duration = 3700
        #expect(!RecentRules.isFinished(e, endMargin: 30))
        e.position = 0
        #expect(!RecentRules.isFinished(e, endMargin: 30))
        #expect(RecentRules.resumePosition(e, endMargin: 30) == nil, "never started: nothing to resume")
    }

    @Test func continueListSkipsFinishedFilesAndStopsAtFive() {
        let all = (0..<8).map { entry("\($0).mkv", $0 == 1 ? 3590 : 100, 3600) }
        let rows = RecentRules.continueEntries(all, endMargin: 30)
        #expect(rows.count == RecentRules.continueLimit)
        #expect(!rows.contains { $0.path == "/v/1.mkv" })
        #expect(rows.first?.path == "/v/0.mkv")
    }

    @Test func rowsThatFitInTheWindow() {
        let client = CGSize(width: 683, height: 330)
        #expect(RecentRules.visibleRows(client: client, entries: 5) == 2)
        #expect(RecentRules.visibleRows(client: CGSize(width: 683, height: 120), entries: 5) == 0)
        #expect(RecentRules.visibleRows(client: client, entries: 2) == 2)
        let size = RecentRules.size(client: client, rows: 2)
        #expect(size.height <= client.height - 16)
        #expect(size.width == Theme.emptyW)
        #expect(RecentRules.size(client: CGSize(width: 300, height: 600), rows: 2).width == 280)
        #expect(RecentRules.size(client: client, rows: 0) == CGSize(width: Theme.emptyW, height: Theme.emptyH))
        // The small lantern has priority: more height shows more rows, up to the five of the list.
        #expect(RecentRules.visibleRows(client: CGSize(width: 683, height: 900), entries: 5) == 5)
        #expect(RecentRules.visibleRows(client: CGSize(width: 683, height: 200), entries: 5) == 0)
        #expect(RecentRules.size(client: client, rows: 2).height == RecentRules.lanternSlot + RecentRules.rowsY + 2 * RecentRules.rowPitch + RecentRules.bottomPad)
    }

    @Test func menuListIsLimitedToTen() {
        let all = (0..<15).map { entry("\($0).mp4", 0, 0) }
        #expect(RecentRules.menuFiles(all).count == 10)
    }
}
