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
            "Sempre in primo piano", "Picture-in-Picture", Strings.text(.menuCast), "-", Strings.text(.menuOpen), "Apri recenti", "Impostazioni…", "Informazioni su Lanterna",
        ])
        // Playback holds the speed and the repeat modes; Video holds the aspect ratio, the Log colors, the 360 view, a separator and the screenshot.
        #expect(submenu(menu, Strings.playbackMenu)?.items.map { $0.title ?? "-" } == [
            Strings.speedMenu, Strings.text(.menuRepeat), Strings.text(.menuRepeatAb), Strings.text(.menuShuffle), Strings.text(.playlistTitle),
            Strings.text(.menuIntro), Strings.text(.menuSleepTimer), Strings.text(.remoteMenu),
        ])
        // Open holds the file and the address, as on Windows.
        #expect(submenu(menu, Strings.text(.menuOpen))?.items.map { $0.title ?? "-" } == [Strings.text(.menuOpenFile), Strings.text(.menuAddress)])
        #expect(submenu(menu, Strings.videoMenu)?.items.map { $0.title ?? "-" } == [
            Strings.text(.statisticsTitle), Strings.aspectMenu, Strings.text(.menuFillScreen), Strings.text(.menuRotate), Strings.text(.menuLogColors), Strings.menu360, "-", Strings.screenshot,
        ])
    }

    @Test func playbackListsTheChaptersWithTheirTimesAndChecksTheCurrentOne() {
        let chapters = [Chapter(title: "Chapter 01", start: 0), Chapter(title: "Titoli", start: 75), Chapter(title: "", start: 3661)]
        let menu = MenuModel.contextMenu(playing { $0.chapters = chapters; $0.chapterCurrent = 1; $0.loadID = 4 })
        let list = submenu(submenu(menu, Strings.playbackMenu)?.items ?? [], Strings.text(.accChapters))
        #expect(list?.enabled == true)
        #expect(list?.items.map { $0.title ?? "-" } == [
            "\(Strings.chapter(index: 0, title: ""))  (0:00)", "\(Strings.chapter(index: 1, title: "Titoli"))  (1:15)",
            "\(Strings.chapter(index: 2, title: ""))  (1:01:01)",
        ])
        #expect(checked(list?.items ?? []) == ["\(Strings.chapter(index: 1, title: "Titoli"))  (1:15)"])
        // No chapters, no list.
        let plain = MenuModel.contextMenu(playing { $0.loadID = 4 })
        #expect(submenu(submenu(plain, Strings.playbackMenu)?.items ?? [], Strings.text(.accChapters)) == nil)
        // While a TV plays the list stays but cannot be used.
        let cast = MenuModel.contextMenu(playing { $0.chapters = chapters; $0.loadID = 4; $0.cast.casting = true })
        let items = submenu(submenu(cast, Strings.playbackMenu)?.items ?? [], Strings.text(.accChapters))?.items ?? []
        #expect(!items.isEmpty && items.allSatisfy { if case .item(_, _, _, false, _) = $0 { true } else { false } })
    }

    @Test func theChaptersSubmenuOfTheMenuBarFollowsTheChapters() {
        var c = MenuContext()
        #expect(!MenuRules.isEnabled(.chaptersMenu, c))
        c.hasMedia = true
        #expect(!MenuRules.isEnabled(.chaptersMenu, c))
        c.chapterCount = 2
        #expect(MenuRules.isEnabled(.chaptersMenu, c))
    }

    @Test func theIntroSubmenuMarksTheEndOnlyAfterAStartAndForgetsOnlyAMark() {
        func intro(_ edit: (inout IntroMenuState) -> Void) -> [MenuEntry] {
            let menu = MenuModel.contextMenu(playing { edit(&$0.intro) })
            let items = submenu(menu, Strings.playbackMenu)?.items ?? []
            return submenu(items, Strings.text(.menuIntro))?.items ?? []
        }
        func enabled(_ entries: [MenuEntry], _ action: MenuAction) -> Bool? {
            for case .item(let a, _, _, let on, _) in entries where a == action { return on }
            return nil
        }
        let none = intro { _ in }
        #expect(none.count == 4 && none[2] == .separator)
        #expect(enabled(none, .markIntroStart) == false)
        #expect(enabled(intro { $0.canMark = true }, .markIntroStart) == true)
        #expect(enabled(intro { $0.canMark = true }, .markIntroEnd) == false)
        #expect(enabled(intro { $0.canMark = true }, .forgetIntro) == false)
        let started = intro { $0.canMark = true; $0.startAt = 65; $0.hasMark = true }
        #expect(enabled(started, .markIntroEnd) == true)
        #expect(enabled(started, .forgetIntro) == true)
        #expect(started[1].title == Strings.format(.introMarkEndFrom, ["time": TimeFormat.clock(65)]))
        #expect(none[1].title == Strings.text(.introMarkEnd))
        // The start entry shows the shortcut; a search going on can be forgotten while nothing can be marked.
        if case .item(_, _, _, _, let key) = none[0] { #expect(key?.modifiers == .shift && key?.key == "x") }
        #expect(enabled(intro { $0.hasMark = true }, .forgetIntro) == true)
    }

    @Test func theFirstLevelHasNoMoreEntriesThanBefore() {
        // Eleven entries, like Windows, in three groups.
        #expect(MenuModel.contextMenu(playing()).filter { $0 != .separator }.count == 11)
    }

    @Test func videoEntriesAreOffForAnAudioFileButTheMenuStaysInPlace() {
        let menu = MenuModel.contextMenu(playing { $0.profile = mediaProfile(kind: .audio, duration: 0, image: nil) })
        let video = submenu(menu, Strings.videoMenu)
        #expect(video?.enabled == false)
        #expect(video?.items.count == 8)
        // Log colors is part of the Video menu and is off for audio.
        #expect(submenu(video?.items ?? [], Strings.text(.menuLogColors))?.enabled == false)
        #expect(submenu(menu, Strings.playbackMenu)?.enabled == true)
    }

    @Test func screenshotShowsItsKey() {
        let video = submenu(MenuModel.contextMenu(playing()), Strings.videoMenu)
        guard case .item(.screenshot, _, _, let enabled, let key)? = video?.items.last else { Issue.record("no screenshot entry"); return }
        #expect(enabled)
        #expect(key == MenuKey(key: "s", modifiers: [.command, .shift]))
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
        for title in [Strings.playbackMenu, Strings.videoMenu] {
            #expect(submenu(menu, title)?.enabled == false, "\(title)")
        }
        // Audio and Subtitles stay open: the output device and the subtitle size need no file.
        for title in ["Audio", "Sottotitoli"] {
            #expect(submenu(menu, title)?.enabled == true, "\(title)")
        }
        #expect(MenuModel.audioTracks(MenuState()) == [.item(action: .audio(0), title: "Nessuna traccia", checked: false, enabled: false, key: nil)])
        // Opening a file and floating the window need no file.
        #expect(menu.contains { if case .item(.toggleTopmost, _, _, true, _) = $0 { true } else { false } })
        let open = submenu(menu, Strings.text(.menuOpen))
        #expect(open?.enabled == true)
        #expect(open?.items.contains { if case .item(.openFile, _, _, true, _) = $0 { true } else { false } } == true)
        #expect(open?.items.contains { if case .item(.openAddress, _, _, true, _) = $0 { true } else { false } } == true)
        // The statistics need a file.
        #expect(submenu(menu, Strings.videoMenu)?.items.contains { if case .item(.showStatistics, _, _, false, _) = $0 { true } else { false } } == true)
    }

    @Test func aFileWithoutAudioTracksStillOpensTheAudioSubmenuButCannotDelayIt() {
        let menu = MenuModel.contextMenu(playing { $0.audio = [] })
        let audio = submenu(menu, "Audio")
        #expect(audio?.enabled == true)
        for case .item(.resetAudioDelay, _, _, let enabled, _) in audio?.items ?? [] { #expect(!enabled) }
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
        #expect(checked(MenuModel.audioTracks(playing())) == ["Inglese"])
        #expect(checked(MenuModel.subtitles(playing())) == ["Disattivati"])
        #expect(checked(MenuModel.subtitles(playing { $0.subtitleCurrent = 3 })) == ["Italiano"])
    }

    @Test func subtitlesOffAndLoadNeedAFile() {
        func entry(_ s: MenuState, _ action: MenuAction) -> MenuEntry? {
            MenuModel.subtitles(s).first { if case .item(let a, _, _, _, _) = $0 { a == action } else { false } }
        }
        #expect(entry(MenuState(), .subtitle(nil)) == .item(action: .subtitle(nil), title: "Disattivati", checked: true, enabled: false, key: nil))
        #expect(entry(MenuState(), .loadSubtitles) == .item(action: .loadSubtitles, title: "Carica sottotitoli…", checked: false, enabled: false, key: nil))
        guard case .item(_, _, _, let enabled, _)? = entry(playing(), .loadSubtitles) else { Issue.record("no load entry"); return }
        #expect(enabled)
        // Audio files show no subtitles: nothing to load or delay.
        guard case .item(_, _, _, let audioEnabled, _)? = entry(playing { $0.profile = mediaProfile(kind: .audio, duration: 0, image: nil) }, .loadSubtitles) else { return }
        #expect(!audioEnabled)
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

    // MARK: Second subtitle, delay and synchronization

    private func actionsOf(_ entries: [MenuEntry]) -> [MenuAction] {
        entries.compactMap { entry -> MenuAction? in
            if case .item(let action, _, _, _, _) = entry { action } else { nil }
        }
    }

    @Test func theSubtitlesMenuKeepsTheWindowsOrder() {
        let entries = MenuModel.subtitles(playing())
        #expect(entries.map { $0.title ?? "-" } == [
            "Disattivati", "Italiano", "-", Strings.loadSubtitles, "Ritardo: 0 ms", Strings.text(.subtitleAppearance),
            Strings.text(.secondSubtitle), Strings.text(.subtitleSyncAudio), Strings.text(.menuSpeechGenerate),
            Strings.text(.menuSpeechLanguage), Strings.format(.menuTranslate, ["language": ""]),
        ])
    }

    @Test func theDelayMenuStepsByAHundredAndTheSecondOnesByFifty() {
        let first = submenu(MenuModel.subtitles(playing { $0.subtitleDelay = -0.1 }), "Ritardo: \u{2212}100 ms")?.items
        #expect(actionsOf(first ?? []) == [
            .subtitleDelay(-100), .subtitleDelay(100), .resetSubtitleDelay,
        ])
        let entries = MenuModel.subtitles(playing { $0.subtitles.append(TrackItem(id: 4, label: "Inglese")); $0.secondary.current = 4; $0.secondary.delay = 0.05 })
        let second = submenu(submenu(entries, Strings.text(.secondSubtitle))?.items ?? [], "Ritardo: +50 ms")
        #expect(second?.enabled == true)
        #expect(actionsOf(second?.items ?? []) == [
            .secondaryDelay(-50), .secondaryDelay(50), .secondaryDelay(nil),
        ])
    }

    @Test func theSecondSubtitleListsTheOtherTracksAndNeedsOneToBeEnabled() {
        var state = playing { $0.subtitleCurrent = 3 }
        #expect(submenu(MenuModel.subtitles(state), Strings.text(.secondSubtitle))?.enabled == false, "no other track")
        state.subtitles.append(TrackItem(id: 4, label: "Inglese"))
        let second = submenu(MenuModel.subtitles(state), Strings.text(.secondSubtitle))
        #expect(second?.enabled == true)
        #expect(second?.items.prefix(2).map { $0.title ?? "-" } == ["Disattivati", "Inglese"])
        #expect(checked(second?.items ?? []) == ["Disattivati"])
        // Off and the position and delay choices wait for a second track.
        let position = second?.items.compactMap { entry -> (Bool, [MenuEntry])? in
            if case .submenu(let title, let enabled, let items) = entry, title.contains("82") { (enabled, items) } else { nil }
        }.first
        #expect(position?.0 == false)
        state.secondary.current = 4
        #expect(checked(submenu(MenuModel.subtitles(state), Strings.text(.secondSubtitle))?.items ?? []) == ["Inglese"])
    }

    @Test func thePositionStepsStayInsideTheScreenAndResetOnlyWhenMoved() {
        func actions(_ position: UInt8?) -> [(action: MenuAction, enabled: Bool)] {
            var s = playing { $0.subtitles.append(TrackItem(id: 4, label: "Inglese")); $0.secondary.current = 4 }
            s.secondary.position = position
            let items = submenu(MenuModel.subtitles(s), Strings.text(.secondSubtitle))?.items ?? []
            for case .submenu(_, _, let inner) in items where actionsOf(inner).contains(where: { if case .secondaryPosition = $0 { true } else { false } }) {
                return inner.compactMap { if case .item(let a, _, _, let e, _) = $0 { (a, e) } else { nil } }
            }
            return []
        }
        let standard = secondarySubtitleDefaultPosition()
        let top = secondarySubtitleMaxPosition()
        #expect(actions(nil).map(\.action) == [.secondaryPosition(standard - 5), .secondaryPosition(standard + 5), .secondaryPosition(standard)])
        #expect(actions(nil).map(\.enabled) == [true, true, false])
        #expect(actions(top).map(\.action)[1] == .secondaryPosition(top), "never lower than the lowest")
        #expect(actions(top).map(\.enabled) == [true, false, true])
        #expect(actions(0).map(\.action)[0] == .secondaryPosition(0))
        #expect(actions(0).map(\.enabled)[0] == false)
    }

    @Test func theTranslationOriginalCanBeShownAsSecond() {
        var state = playing { $0.subtitleCurrent = 3; $0.subtitles.append(TrackItem(id: 4, label: "Inglese")); $0.secondary.original = 4 }
        func original() -> (checked: Bool, enabled: Bool)? {
            for case .item(.showOriginalSubtitle(4), _, let checked, let enabled, _) in submenu(MenuModel.subtitles(state), Strings.text(.secondSubtitle))?.items ?? [] {
                return (checked, enabled)
            }
            return nil
        }
        #expect(original()?.checked == false)
        #expect(original()?.enabled == true)
        state.secondary.current = 4
        #expect(original()?.checked == true)
        state.secondary.original = nil
        #expect(original() == nil)
    }

    @Test func theSyncEntryIsOfferedCancelsWhileRunningAndTurnsIntoUndo() {
        func entry(_ sync: SyncMenuState, media: Bool = true) -> MenuEntry? {
            var s = playing { $0.subtitleSync = sync; $0.hasMedia = media }
            s.profile = mediaProfile(kind: .video, duration: 0, image: nil)
            return MenuModel.subtitles(s).first {
                if case .item(let a, _, _, _, _) = $0 { a == .subtitleSync || a == .undoSubtitleSync } else { false }
            }
        }
        #expect(entry(SyncMenuState(enabled: true)) == .item(
            action: .subtitleSync, title: Strings.text(.subtitleSyncAudio), checked: false, enabled: true, key: nil))
        #expect(entry(SyncMenuState(enabled: false)) == .item(
            action: .subtitleSync, title: Strings.text(.subtitleSyncAudio), checked: false, enabled: false, key: nil))
        #expect(entry(SyncMenuState(enabled: false, progress: 35)) == .item(
            action: .subtitleSync, title: Strings.format(.subtitleSyncCancel, ["percent": "35"]), checked: false, enabled: true, key: nil))
        #expect(entry(SyncMenuState(enabled: true, progress: nil, undo: true)) == .item(
            action: .undoSubtitleSync, title: Strings.text(.subtitleSyncUndo), checked: false, enabled: true, key: nil))
    }

    @Test func delaysShowSignedValuesAndResetOnlyWhenNeeded() {
        var state = playing { $0.subtitleDelay = 0.30000000000000004; $0.audioDelay = -0.05 }
        func lines(_ entries: [MenuEntry]) -> [String] {
            entries.compactMap { if case .item(.delayValue, let title, _, false, _) = $0 { title } else { nil } }
        }
        // The subtitle delay is a submenu named by its value, with earlier, later and reset below it.
        #expect(submenu(MenuModel.subtitles(state), "Ritardo: +300 ms")?.items.count == 3)
        #expect(lines(MenuModel.audioOptions(state)) == ["Ritardo: \u{2212}50 ms"])
        func reset(_ entries: [MenuEntry], _ action: MenuAction) -> Bool? {
            for case .item(let a, _, _, let enabled, _) in entries where a == action { return enabled }
            return nil
        }
        #expect(reset(submenu(MenuModel.subtitles(state), "Ritardo: +300 ms")?.items ?? [], .resetSubtitleDelay) == true)
        state.subtitleDelay = 0
        #expect(reset(submenu(MenuModel.subtitles(state), "Ritardo: 0 ms")?.items ?? [], .resetSubtitleDelay) == false)
        #expect(reset(MenuModel.audioOptions(state), .resetAudioDelay) == true)
    }

    @Test func sizeBackgroundRepeatDeviceAndClearerDialogueShowTheCurrentChoice() {
        var state = playing {
            $0.subtitleSize = .extraLarge; $0.subtitleBackground = true; $0.repeatMode = .folder; $0.clearerDialogue = true
            $0.audioDevice = "coreaudio/b"
            $0.audioDevices = [AudioDevice(name: "auto", description: "Ignored"), AudioDevice(name: "coreaudio/a", description: "Speakers"),
                               AudioDevice(name: "coreaudio/b", description: "Headphones")]
        }
        let subs = MenuModel.subtitles(state)
        let appearance = submenu(subs, Strings.text(.subtitleAppearance))?.items ?? []
        #expect(checked(submenu(appearance, "Dimensione")?.items ?? []) == ["Molto grande"])
        #expect(checked(appearance).contains("Sfondo scuro"))
        #expect(checked(MenuModel.repeatModes(state)) == ["Cartella"])
        let audio = MenuModel.audio(state)
        #expect(checked(audio).contains("Dialoghi più chiari"))
        let devices = submenu(audio, Strings.text(.menuOutputDevice))?.items ?? []
        #expect(devices.compactMap(\.title) == [Strings.text(.windowsDefault), "Speakers", "Headphones"])
        #expect(checked(devices) == ["Headphones"])
        state.audioDevice = nil
        #expect(checked(submenu(MenuModel.audio(state), Strings.text(.menuOutputDevice))?.items ?? []) == [Strings.text(.windowsDefault)])
    }

    @Test func recentsFollowTheSettingThatKeepsThem() {
        var s = MenuState()
        s.recents = [RecentFile(url: URL(fileURLWithPath: "/v/a.mp4"))]
        s.rememberRecent = false
        #expect(MenuModel.recents(s).compactMap(\.title) == ["Cancella menu"])
        let menu = MenuModel.contextMenu(s)
        #expect(submenu(menu, "Apri recenti")?.enabled == false)
        s.rememberRecent = true
        #expect(submenu(MenuModel.contextMenu(s), "Apri recenti")?.enabled == true)
    }

    @Test func recentsMenuEndsWithClearAndDisablesItWhenEmpty() {
        #expect(MenuModel.recents(MenuState()) == [.item(action: .clearRecents, title: "Cancella menu", checked: false, enabled: false, key: nil)])
        var s = MenuState()
        s.recents = [RecentFile(url: URL(fileURLWithPath: "/v/a.mp4"))]
        let entries = MenuModel.recents(s)
        #expect(entries.compactMap(\.title) == ["a.mp4", "Cancella menu"])
        #expect(entries.contains(.item(action: .openRecent("/v/a.mp4"), title: "a.mp4", checked: false, enabled: true, key: nil)))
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

    // MARK: Generated and translated subtitles

    private func speechEntries(_ speech: SpeechMenuState, hasMedia: Bool = true) -> [MenuEntry] {
        var state = MenuState()
        state.hasMedia = hasMedia
        state.speech = speech
        return MenuModel.subtitles(state).filter {
            switch $0 {
            case .item(let action, _, _, _, _): [.speechToggle, .translateToggle].contains(action)
            case .submenu(let title, _, _): title == Strings.text(.menuSpeechLanguage)
            case .separator: false
            }
        }
    }

    private func idle(canGenerate: Bool, translate: TranslateAvailability) -> SpeechMenuState {
        SpeechMenuState(run: .idle, language: nil, canGenerate: canGenerate, translateRun: .idle, translateTarget: "it", translate: translate)
    }

    @Test func theSubtitlesMenuEndsWithGenerateSpokenLanguageAndTranslate() {
        let entries = speechEntries(idle(canGenerate: true, translate: .ready))
        #expect(entries.count == 3)
        guard case .item(.speechToggle, let generate, false, true, _) = entries[0] else { Issue.record("generate: \(entries[0])"); return }
        #expect(generate == Strings.text(.menuSpeechGenerate))
        guard case .submenu(_, true, let languages) = entries[1] else { Issue.record("language"); return }
        // Automatic, then the ten languages; Automatic is the one that is checked.
        #expect(languages.count == 11)
        guard case .item(.spokenLanguage(nil), _, true, _, _) = languages[0] else { Issue.record("automatic"); return }
        guard case .item(.translateToggle, let translate, false, true, _) = entries[2] else { Issue.record("translate: \(entries[2])"); return }
        #expect(translate == Strings.format(.menuTranslate, ["language": Strings.languageName("it") ?? ""]))
    }

    @Test func generatingShowsTheProgressAndStopsThere() {
        var speech = idle(canGenerate: false, translate: .noSubtitle)
        speech.run = .generating(percent: 42)
        guard case .item(.speechToggle, let stop, true, true, _) = speechEntries(speech)[0] else { Issue.record("stop"); return }
        #expect(stop == Strings.format(.menuSpeechStop, ["percent": "42"]))
        speech.run = .downloading(percent: 7)
        guard case .item(.speechToggle, let cancel, true, true, _) = speechEntries(speech)[0] else { Issue.record("cancel"); return }
        #expect(cancel == Strings.format(.menuSpeechCancelDownload, ["percent": "7"]))
    }

    @Test func theGenerateEntryIsOffWhenNothingCanBeGenerated() {
        guard case .item(_, _, _, false, _) = speechEntries(idle(canGenerate: false, translate: .ready))[0] else { Issue.record("enabled"); return }
    }

    @Test func theTranslateEntryNamesWhyItIsOff() {
        let name = Strings.languageName("it") ?? ""
        for (avail, key) in [(TranslateAvailability.sameLanguage, Key.menuTranslateSame), (.pictures, .menuTranslatePictures)] {
            guard case .item(.translateToggle, let title, _, false, _) = speechEntries(idle(canGenerate: true, translate: avail))[2] else { Issue.record("\(avail)"); return }
            #expect(title == Strings.format(key, ["language": name]))
        }
        var running = idle(canGenerate: true, translate: .ready)
        running.translateRun = .translating(percent: 30)
        guard case .item(.translateToggle, let stop, true, true, _) = speechEntries(running)[2] else { Issue.record("stop"); return }
        #expect(stop == Strings.format(.menuTranslateStop, ["percent": "30"]))
    }
}
