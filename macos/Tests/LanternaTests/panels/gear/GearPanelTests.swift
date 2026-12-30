import AppKit
import LanternaCore
import Testing
@testable import Lanterna

/// Port of the gear panel tests in `windows/src/panels/gear/gear_panel/tests.rs`.
@Suite struct GearPanelTests {
    private func state(audio: Int, subtitles: Int) -> MenuState {
        var s = MenuState()
        s.hasMedia = true
        s.audio = (0..<audio).map { TrackItem(id: Int64($0 + 1), label: "Audio \($0 + 1)") }
        s.audioCurrent = audio > 0 ? 1 : nil
        s.subtitles = (0..<subtitles).map { TrackItem(id: Int64(11 + $0), label: "Sub \($0 + 1)") }
        s.loadId = 1
        return s
    }

    private func panel(_ s: MenuState, height: CGFloat = 500, keyboard: Bool = false) -> GearPanelModel {
        GearPanelModel(state: s, maxHeight: height, focusVisible: keyboard)
    }

    @Test func rootRowsReflectStateAndHideAudioWithAtMostOneTrack() {
        let one = panel(state(audio: 1, subtitles: 2))
        #expect(one.view == .root)
        // The sleep timer row is always there and always last, as on Windows.
        #expect(one.items.count == 3)
        #expect(one.items[0].label == Strings.speedMenu)
        #expect(one.items[0].valueText == Strings.speedNormalLabel)
        #expect(one.items[1].label == Strings.subtitlesMenu)
        #expect(one.items[1].valueText == Strings.subtitlesNone)
        #expect(one.items[2].label == Strings.text(.menuSleepTimer))
        #expect(one.items[2].target == .sleep)

        var s = state(audio: 2, subtitles: 2)
        s.speed = 1.25
        s.audioCurrent = 2
        s.subtitleCurrent = 12
        let two = panel(s)
        #expect(two.items.count == 4)
        #expect(two.items[0].valueText == Strings.speedLabel(1.25))
        #expect(two.items[1].valueText == "Sub 2")
        #expect(two.items[2].label == Strings.audioTracks)
        #expect(two.items[2].valueText == "Audio 2")
        #expect(two.items[3].label == Strings.text(.menuSleepTimer))
    }

    @Test func theSubtitlesPageOffersTheGenerationToAFileWithoutSubtitles() throws {
        var s = state(audio: 1, subtitles: 0)
        s.speech.canGenerate = true
        var p = panel(s)
        p.openSubpanel(.subtitles, s)
        let row = try #require(p.items.firstIndex { $0.key == .action(.speechToggle) })
        #expect(p.items[row].isInteractive)
        let picked = p.click(.item(row), s)
        #expect(picked == .pick(.speechToggle))

        var with = state(audio: 1, subtitles: 1)
        with.speech.canGenerate = true
        _ = p.refresh(with)
        #expect(!p.items.contains { $0.key == .action(.speechToggle) })
    }

    @Test func subpagesMatchTheChoicesAndCheckedRows() {
        var s = state(audio: 2, subtitles: 2)
        s.speed = 1.5
        s.subtitleCurrent = 11
        var p = panel(s, keyboard: true)

        let r1 = p.key(.right, s)

        #expect(r1 == .navigated)
        #expect(p.view == .speed)
        #expect(p.items.count == 6)
        let checked = p.items.filter { $0.checkedState == true }
        #expect(checked.count == 1)
        #expect(checked[0].label == Strings.speedLabel(1.5))

        let r2 = p.key(.left, s)

        #expect(r2 == .navigated)
        #expect(p.view == .root)
        #expect(p.focus == .item(0))
        _ = p.key(.down, s)
        let r3 = p.key(.activate, s)
        #expect(r3 == .navigated)
        #expect(p.view == .subtitles)
        // Off, two tracks, a divider, "Load subtitles" and the second subtitle.
        #expect(p.items.count == 6)
        #expect(p.items[0].checkedState == false)
        #expect(p.items[1].checkedState == true)
        #expect(p.items[3].isDivider)
        #expect(p.items[4].kind == .action(action: .loadSubtitles, kind: .plain, checked: false))
        #expect(p.items[5].target == .secondarySubtitles)
        #expect(p.items[4].checkedState == nil)

        let r4 = p.key(.back, s)

        #expect(r4 == .navigated)
        #expect(p.view == .root)
        #expect(p.focus == .item(1))
    }

    @Test func navigationAndFocusVisibility() {
        let s = state(audio: 2, subtitles: 1)
        var p = panel(s)
        #expect(!p.focusVisible)
        #expect(p.focus == .item(0))

        // Left and Backspace at the root do nothing, but show the ring.
        let r5 = p.key(.left, s)
        #expect(r5 == .none)
        let r6 = p.key(.back, s)
        #expect(r6 == .none)
        #expect(p.focusVisible)

        // Up, Down and Tab wrap around the four rows (speed, subtitles, audio, sleep timer).
        _ = p.key(.up, s)
        #expect(p.focus == .item(3))
        _ = p.key(.tab(backwards: false), s)
        #expect(p.focus == .item(0))
        _ = p.key(.tab(backwards: true), s)
        #expect(p.focus == .item(3))
        _ = p.key(.up, s)
        #expect(p.focus == .item(2))

        // Into Audio: Back, then both tracks.
        let r7 = p.key(.activate, s)
        #expect(r7 == .navigated)
        #expect(p.view == .audio)
        #expect(p.stops == [.back, .item(0), .item(1)])
        // Esc steps back to the row it came from; Esc at the root closes.
        let r8 = p.key(.escape, s)
        #expect(r8 == .navigated)
        #expect(p.view == .root)
        #expect(p.focus == .item(2))
        let r9 = p.key(.escape, s)
        #expect(r9 == .close)
    }

    @Test func pickingAChoiceReturnsItsActionAndAClickHidesTheRing() {
        let s = state(audio: 2, subtitles: 1)
        var p = panel(s, keyboard: true)
        let r10 = p.click(.item(0), s)
        #expect(r10 == .navigated)
        #expect(!p.focusVisible)
        #expect(p.view == .speed)
        let index = p.items.firstIndex { $0.kind == .action(action: .speed(1.25), kind: .radio, checked: false) }!
        let r11 = p.click(.item(index), s)
        #expect(r11 == .pick(.speed(1.25)))
    }

    @Test func staleOnFileChangeAndRefreshUpdatesOrFallsBack() {
        var s = state(audio: 2, subtitles: 2)
        var p = panel(s)
        #expect(!p.isStale(current: 1))
        #expect(p.isStale(current: 2))
        #expect(p.isStale(current: nil))

        let r12 = p.refresh(s)

        #expect(r12 == .unchanged)
        s.speed = 2
        let r13 = p.refresh(s)
        #expect(r13 == .updated)
        #expect(p.items[0].valueText == Strings.speedLabel(2))

        p.openSubpanel(.audio, s)
        #expect(p.view == .audio)
        s.audio.removeLast()
        let r14 = p.refresh(s)
        #expect(r14 == .structureChanged)
        #expect(p.view == .root)
    }

    @Test func aLongSubpageClampsItsHeightAndScrolls() {
        let s = state(audio: 1, subtitles: 15)
        var p = panel(s, height: 220)
        p.openSubpanel(.subtitles, s)
        #expect(p.height == 220)
        #expect(p.maxScroll > 0)
        #expect(p.visibleItemRect(0) != nil)
        #expect(p.visibleItemRect(15) == nil)

        _ = p.key(.scroll(.end), s)
        #expect(p.scroll == p.maxScroll)
        #expect(p.visibleItemRect(0) == nil)
        #expect(p.visibleItemRect(15) != nil)
    }

    @Test func chaptersRowAppearsWithChaptersAndOpensTheCheckedPage() {
        var s = state(audio: 1, subtitles: 1)
        #expect(!panel(s).items.contains { $0.target == .chapters })

        s.chapters = [Chapter(title: "Chapter 01", start: 0), Chapter(title: "  Titoli di testa  ", start: 12), Chapter(title: "00:05:00", start: 300)]
        s.chapterCurrent = 0
        var p = panel(s, keyboard: true)
        let row = p.items.firstIndex { $0.target == .chapters }!
        #expect(p.items[row].label == Strings.text(.accChapters))
        #expect(p.items[row].valueText == Strings.chapter(index: 0, title: ""))

        s.chapterCurrent = 1
        let r15 = p.refresh(s)
        #expect(r15 == .updated)
        #expect(p.items[row].valueText == Strings.chapter(index: 1, title: "Titoli di testa"))

        let r16 = p.click(.item(row), s)

        #expect(r16 == .navigated)
        #expect(p.view == .chapters)
        #expect(p.items.map(\.label) == [
            Strings.chapter(index: 0, title: ""), Strings.chapter(index: 1, title: "Titoli di testa"), Strings.chapter(index: 2, title: ""),
        ])
        #expect(p.items.map(\.checkedState) == [false, true, false])
        let r17 = p.click(.item(2), s)
        #expect(r17 == .pick(.chapter(2)))

        // Chapters that vanish while their page is open send the panel back to the root.
        s.chapters = []
        let r18 = p.refresh(s)
        #expect(r18 == .structureChanged)
        #expect(p.view == .root)
    }

    @Test func theSubtitlesRowAndTheOffChoiceFollowTheTracksThatAreOn() {
        var s = state(audio: 1, subtitles: 2)
        s.secondary.current = 12
        #expect(panel(s).items[1].valueText == "Sub 2", "only the second subtitle is on")
        s.subtitleCurrent = 11
        #expect(panel(s).items[1].valueText == "Sub 1")
        s.subtitleCurrent = nil
        s.secondary.current = nil
        var off = GearPanelModel.build(.subtitles, s).rows
        #expect(off.first?.checkedState == true)
        s.hasMedia = false
        off = GearPanelModel.build(.subtitles, s).rows
        #expect(off.first?.checkedState == true, "Off is checked whenever no track is selected")
        s.hasMedia = true
        s.subtitleCurrent = 11
        #expect(GearPanelModel.build(.subtitles, s).rows.first?.checkedState == false)
    }

    @Test func the360PageHasTheFourModesAndResetViewOnlyFor360Files() {
        var s = state(audio: 1, subtitles: 1)
        s.profile = mediaProfile(kind: .image, duration: 0, image: nil)
        let flat = GearPanelModel.build(.view360, s).rows
        #expect(flat.count == 4)
        s.is360 = true
        let sphere = GearPanelModel.build(.view360, s).rows
        #expect(sphere.count == 6, "the four modes, a divider and Reset view")
        #expect(sphere.last?.label == Strings.resetView)
        #expect(!sphere.contains { $0.label == Strings.levelHorizon })
    }

    @Test func chaptersAreOffWhileCasting() {
        var s = state(audio: 1, subtitles: 1)
        s.chapters = [Chapter(title: "A", start: 0)]
        s.cast.casting = true
        let p = panel(s)
        let row = p.items.first { $0.target == .chapters }
        #expect(row?.enabled == false)
    }

    @Test func refreshKeepsTheFocusedTrackAndDropsAReplacedPress() {
        var s = state(audio: 1, subtitles: 3)
        var p = panel(s, keyboard: true)
        p.openSubpanel(.subtitles, s)
        let r19 = p.focusStop(.item(2))
        #expect(r19)
        p.pressed = .item(2)
        s.subtitles.remove(at: 0)
        let r20 = p.refresh(s)
        #expect(r20 == .structureChanged)
        #expect(p.focus == .item(1))
        #expect(p.pressed == nil)
        let r21 = p.key(.right, s)
        #expect(r21 == .pick(.subtitle(12)))

        p.pressed = .item(1)
        s.subtitleCurrent = 12
        let r22 = p.refresh(s)
        #expect(r22 == .updated)
        #expect(p.pressed == .item(1))
    }

    @Test func shrinkingTheViewportKeepsTheKeyboardRowVisibleAndHittable() {
        var s = state(audio: 1, subtitles: 0)
        s.chapters = (0..<1000).map { Chapter(title: "Scene \($0)", start: Double($0)) }
        s.chapterCurrent = 900
        for keyboard in [false, true] {
            var p = panel(s, keyboard: keyboard)
            p.openSubpanel(.chapters, s)
            p.setMaxHeight(150)
            #expect(p.focus == .item(900))
            let rect = p.visibleItemRect(900)!
            #expect(p.hit(rect.midX, rect.midY) == .item(900))
            #expect(p.visibleRange.contains(900))
            #expect(p.visibleRange.count <= 4)
        }
    }

    @Test func aNarrowWindowTakesTheInsetsFromThePanelAndItsRows() {
        #expect(CGFloat(gearWidth(clientW: 1280)) == Theme.gearW)
        var p = panel(state(audio: 1, subtitles: 0))
        p.width = CGFloat(gearWidth(clientW: Float(Theme.minimumContentSize.width)))
        #expect(p.width == Theme.minimumContentSize.width - 2 * Theme.settingsInset)
        #expect(p.itemRect(0).maxX == p.width - Theme.gearPad)
    }

    @Test func theHitTestFindsBackAndRowsAndNothingOutside() {
        let s = state(audio: 1, subtitles: 2)
        var p = panel(s)
        let first = p.itemRect(0)
        #expect(p.hit(first.midX, first.midY) == .item(0))
        #expect(p.hit(first.midX, 1) == nil)
        p.openSubpanel(.speed, s)
        let back = p.backRect!
        #expect(p.hit(back.midX, back.midY) == .back)
    }
}
