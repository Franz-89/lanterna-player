import Foundation
import LanternaCore
import Testing
@testable import Lanterna

@Suite struct MenuModelTests {
    private func playing(_ edit: (inout MenuState) -> Void = { _ in }) -> MenuState {
        var s = MenuState()
        s.hasMedia = true
        s.audio = [TrackItem(id: 1, label: "Italiano"), TrackItem(id: 2, label: "Inglese")]
        s.audioCurrent = 2
        s.subtitles = [TrackItem(id: 3, label: "Italiano")]
        edit(&s)
        return s
    }

    private func submenu(_ entries: [MenuEntry], _ title: String) -> (enabled: Bool, items: [MenuEntry])? {
        for case .submenu(let t, let enabled, let items) in entries where t == title { return (enabled, items) }
        return nil
    }

    private func checked(_ entries: [MenuEntry]) -> [String] {
        entries.compactMap { if case .item(_, let title, true, _, _) = $0 { title } else { nil } }
    }

    @Test func contextMenuKeepsTheWindowsOrder() {
        let menu = MenuModel.contextMenu(playing())
        #expect(menu.map { $0.title ?? "-" } == [
            "Audio", "Sottotitoli", Strings.playbackMenu, Strings.videoMenu, "-",
            "Sempre in primo piano", "Picture-in-Picture", "-", "Apri…", "Impostazioni…", "Informazioni su Lanterna",
        ])
        // Playback holds the speed; Video holds the aspect ratio, the 360 view, a separator and the screenshot.
        #expect(submenu(menu, Strings.playbackMenu)?.items.map { $0.title ?? "-" } == [Strings.speedMenu])
        #expect(submenu(menu, Strings.videoMenu)?.items.map { $0.title ?? "-" } == [Strings.aspectMenu, Strings.menu360, "-", Strings.screenshot])
    }

    @Test func theFirstLevelHasNoMoreEntriesThanBefore() {
        // Nine entries (Windows has ten: it also has the cast entry) in three groups: nothing new at the first level.
        #expect(MenuModel.contextMenu(playing()).filter { $0 != .separator }.count == 9)
    }

    @Test func videoEntriesAreOffForAnAudioFileButTheMenuStaysInPlace() {
        let menu = MenuModel.contextMenu(playing { $0.isAudioFile = true })
        let video = submenu(menu, Strings.videoMenu)
        #expect(video?.enabled == false)
        #expect(video?.items.count == 4)
        #expect(submenu(menu, Strings.playbackMenu)?.enabled == true)
    }

    @Test func screenshotShowsItsKey() {
        let video = submenu(MenuModel.contextMenu(playing()), Strings.videoMenu)
        guard case .item(.screenshot, _, _, let enabled, let key)? = video?.items.last else { Issue.record("no screenshot entry"); return }
        #expect(enabled)
        #expect(key == MenuKey(KeyChord.char("s", [.command, .shift])))
    }

    @Test func pictureInPictureNeedsAFileAndLocksTheTopmostEntry() {
        func item(_ s: MenuState, _ action: MenuAction) -> (checked: Bool, enabled: Bool)? {
            for case .item(let a, _, let checked, let enabled, _) in MenuModel.contextMenu(s) where a == action { return (checked, enabled) }
            return nil
        }
        #expect(item(MenuState(), .togglePip)?.enabled == false)
        #expect(item(playing(), .togglePip)?.enabled == true)
        #expect(item(playing(), .togglePip)?.checked == false)
        // Compact, the window is always on top by itself: the entry shows it, and cannot be changed.
        let compact = playing { $0.pip = true }
        #expect(item(compact, .togglePip)?.checked == true)
        #expect(item(compact, .toggleTopmost)?.checked == true)
        #expect(item(compact, .toggleTopmost)?.enabled == false)
    }

    @Test func withoutAFileTheTrackSubmenusAreOff() {
        let menu = MenuModel.contextMenu(MenuState())
        for title in ["Audio", "Sottotitoli", Strings.playbackMenu, Strings.videoMenu] {
            #expect(submenu(menu, title)?.enabled == false, "\(title)")
        }
        #expect(MenuModel.audio(MenuState()) == [.item(action: .audio(0), title: "Nessuna traccia", checked: false, enabled: false, key: nil)])
        // Opening a file and floating the window need no file.
        #expect(menu.contains { if case .item(.toggleTopmost, _, _, true, _) = $0 { true } else { false } })
        #expect(menu.contains { if case .item(.openFile, _, _, true, _) = $0 { true } else { false } })
    }

    @Test func aFileWithoutAudioTracksDisablesJustTheAudioSubmenu() {
        let menu = MenuModel.contextMenu(playing { $0.audio = [] })
        #expect(submenu(menu, "Audio")?.enabled == false)
        #expect(submenu(menu, "Sottotitoli")?.enabled == true)
    }

    @Test func settingsFollowTheirFlag() {
        func settings(_ on: Bool) -> Bool? {
            var s = MenuState(); s.settingsEnabled = on
            for case .item(.openSettings, _, _, let enabled, _) in MenuModel.contextMenu(s) { return enabled }
            return nil
        }
        #expect(settings(false) == false && settings(true) == true)
    }

    @Test func audioAndSubtitleChecksTrackTheCurrentTrack() {
        #expect(checked(MenuModel.audio(playing())) == ["Inglese"])
        #expect(checked(MenuModel.subtitles(playing())) == ["Disattivati"])
        #expect(checked(MenuModel.subtitles(playing { $0.subtitleCurrent = 3 })) == ["Italiano"])
    }

    @Test func subtitlesOffAndLoadNeedAFile() {
        let entries = MenuModel.subtitles(MenuState())
        #expect(entries.first == .item(action: .subtitle(nil), title: "Disattivati", checked: false, enabled: false, key: nil))
        #expect(entries.last == .item(action: .loadSubtitles, title: "Carica sottotitoli…", checked: false, enabled: false, key: nil))
        #expect(MenuModel.subtitles(playing()).last.map { if case .item(_, _, _, true, _) = $0 { true } else { false } } == true)
    }

    @Test func speedPresetsCheckTheCurrentSpeed() {
        let entries = MenuModel.speed(playing { $0.speed = 1.5 })
        #expect(entries.compactMap(\.title) == ["0,5×", "0,75×", "Normale", "1,25×", "1,5×", "2×"])
        #expect(checked(entries) == ["1,5×"])
        #expect(checked(MenuModel.speed(playing())) == ["Normale"])
        // A speed between presets (set with the bracket keys) checks none.
        #expect(checked(MenuModel.speed(playing { $0.speed = 1.75 })).isEmpty)
    }

    @Test func aspectChoicesMatchWindows() {
        let entries = MenuModel.aspect(playing { $0.aspect = .cinema21x9 })
        #expect(entries.compactMap(\.title) == ["Automatico", "16:9", "4:3", "21:9", "1:1"])
        #expect(checked(entries) == ["21:9"])
        #expect(AspectChoice.auto.ratio == nil && AspectChoice.square.ratio == 1)
    }

    @Test func projectionResetNeedsA360Video() {
        func reset(_ s: MenuState) -> Bool? {
            for case .item(.resetView, _, _, let enabled, _) in MenuModel.projection(s) { return enabled }
            return nil
        }
        #expect(reset(playing()) == false)
        #expect(reset(playing { $0.is360 = true }) == true)
        #expect(reset(MenuState()) == false)
        // The four modes need a file; the manual choice is the checked one.
        // ("Level horizon" is checked by default; it is not one of the modes.)
        func modes(_ s: MenuState) -> [MenuEntry] { MenuModel.projection(s).filter { $0.title != Strings.levelHorizon } }
        #expect(checked(modes(playing { $0.projection = .flat })) == ["Disattivato"])
        #expect(checked(modes(playing())) == ["Automatico"])
    }

    @Test func recentsMenuEndsWithClearAndDisablesItWhenEmpty() {
        #expect(MenuModel.recents(MenuState()) == [.item(action: .clearRecents, title: "Cancella menu", checked: false, enabled: false, key: nil)])
        var s = MenuState()
        s.recents = [RecentFile(url: URL(fileURLWithPath: "/v/a.mp4"))]
        let entries = MenuModel.recents(s)
        #expect(entries.compactMap(\.title) == ["a.mp4", "Cancella menu"])
        #expect(entries.contains(.item(action: .openRecent(URL(fileURLWithPath: "/v/a.mp4")), title: "a.mp4", checked: false, enabled: true, key: nil)))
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
