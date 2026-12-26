import AppKit
import LanternaCore
import Testing
@testable import Lanterna

/// What the Mac adds to the menus of the core: their texts, their key equivalents and the rules of the menu bar.
@Suite struct MenuModelTests {
    private func playing(_ edit: (inout MenuState) -> Void = { _ in }) -> MenuState {
        var s = MenuState()
        s.hasMedia = true
        s.loadId = 1
        edit(&s)
        return s
    }

    private func submenu(_ entries: [MenuEntry], _ title: String) -> [MenuEntry] {
        for case .submenu(let t, _, let items) in entries where t == title { return items }
        return []
    }

    @Test func theContextMenuUsesTheMacTexts() {
        let menu = MenuModel.contextMenu(playing())
        #expect(menu.map { $0.title ?? "-" } == [
            "Audio", "Sottotitoli", Strings.playbackMenu, Strings.videoMenu, "-",
            "Sempre in primo piano", "Picture-in-Picture", Strings.text(.menuCast), "-", Strings.text(.menuOpen), Strings.text(.convert), "Apri recenti",
            "Impostazioni…",
            "Informazioni su Lanterna",
        ])
    }

    @Test func theChaptersShowTheirTimesAsTheMacWritesThem() {
        let s = playing {
            $0.chapters = [Chapter(title: "Opening", start: 0), Chapter(title: "", start: 65)]
            $0.chapterCurrent = 1
        }
        #expect(MenuModel.part(.chapters, s).map(\.shownTitle) == ["Capitolo 1: Opening  (0:00)", "Capitolo 2  (1:05)"])
        #expect(submenu(MenuModel.contextMenu(s), Strings.playbackMenu).last?.title == Strings.text(.accChapters))
    }

    @Test func anEntryCarriesItsKeyEquivalent() {
        func key(_ wanted: MenuAction) -> MenuKey? {
            for case .submenu(_, _, let items) in MenuModel.contextMenu(playing()) {
                for case .item(let action, _, _, let chord?, _, _, _) in items where action == wanted { return MenuKey(chord) }
            }
            return nil
        }
        #expect(key(.screenshot) == MenuKey(key: "s", modifiers: [.command, .shift]))
        #expect(key(.openAddress) == MenuKey(key: "l", modifiers: .command))
        #expect(key(.repeatAb) == MenuKey(key: "b"))
    }

    @Test func theTextsFollowTheLanguageOfTheInterface() {
        #expect(AspectChoice.auto.label == Strings.text(.aspectAuto))
        #expect(AspectChoice.wide16x9.label == "16:9")
        #expect(AbLoop.point(3).menuTitle == Strings.text(.menuSetPointB))
        #expect(MenuModel.cast(CastMenuState()).first?.title == Strings.text(.menuCastNone))
    }

    @Test func recentsAreListedByTitleAndEndWithClear() {
        let s = playing { $0.recents = [RecentItem(path: "/v/a.mp4", title: "a.mp4")] }
        let list = MenuModel.part(.recent, s)
        #expect(list.map { $0.title ?? "-" } == ["a.mp4", "-", Strings.clearRecents])
        guard case .item(.openRecent("/v/a.mp4"), _, _, _, _, _, true)? = list.first else {
            Issue.record("the first entry opens the file")
            return
        }
    }
}

@Suite struct RecentFilesTests {
    private final class Store: RecentStore {
        var urls: [URL]
        init(_ paths: [String]) { urls = paths.map { URL(fileURLWithPath: $0) } }
        func note(_ url: URL) { urls.removeAll { $0 == url }; urls.insert(url, at: 0) }
        func clear() { urls = [] }
    }

    @Test func listSkipsMissingFilesAndRepeats() {
        let store = Store(["/v/a.mp4", "/v/gone.mp4", "/v/b.mp4", "/v/a.mp4"])
        let list = RecentFiles.list(store) { $0.lastPathComponent != "gone.mp4" }
        #expect(list.map(\.title) == ["a.mp4", "b.mp4"])
    }

    @Test func listIsCappedAtTheLimit() {
        let store = Store((0..<25).map { "/v/\($0).mp4" })
        #expect(RecentFiles.list(store) { _ in true }.count == RecentFiles.limit)
    }

    @Test func newestComesFirstAndClearEmptiesTheList() {
        let store = Store(["/v/a.mp4", "/v/b.mp4"])
        store.note(URL(fileURLWithPath: "/v/b.mp4"))
        #expect(RecentFiles.list(store) { _ in true }.map(\.title) == ["b.mp4", "a.mp4"])
        store.clear()
        #expect(RecentFiles.list(store) { _ in true }.isEmpty)
    }
}
