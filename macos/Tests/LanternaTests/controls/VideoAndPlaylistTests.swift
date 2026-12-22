import AppKit
import XCTest
import LanternaCore
import Testing
@testable import Lanterna

@Suite struct AbLoopTests {
    @Test func theThirdPressClears() {
        let a = AbLoop.off.advance(at: 83)
        #expect(a == .point(83))
        #expect(a.range == nil)
        #expect(a.menuKey == .menuSetPointB)
        let active = a.advance(at: 130)
        #expect(active == .range(83, 130))
        #expect(active.menuKey == .menuClearAb)
        #expect(active.advance(at: 90) == .off)
    }

    @Test func reversePointsAreOrderedAndEmptyRangesIgnored() {
        let a = AbLoop.point(9)
        #expect(a.advance(at: 4) == .range(4, 9))
        #expect(a.advance(at: 9) == a)
        #expect(a.advance(at: .nan) == a)
        #expect(AbLoop.off.advance(at: -1) == .off)
    }

    @Test func theBarShowsTheMarkThenTheStretch() {
        #expect(AbLoop.off.barPoints(duration: 100) == nil)
        #expect(AbLoop.point(25).barPoints(duration: 100)?.a == 0.25)
        #expect(AbLoop.point(25).barPoints(duration: 100)?.b == nil)
        let range = AbLoop.range(25, 75).barPoints(duration: 100)
        #expect(range?.a == 0.25 && range?.b == 0.75)
        #expect(AbLoop.point(25).barPoints(duration: 0) == nil)
    }

    @Test func theMessageNamesThePoints() {
        #expect(AbLoop.point(83).message == Strings.format(.abPoint, ["a": "1:23"]))
        #expect(AbLoop.range(83, 130).message == Strings.format(.abRange, ["a": "1:23", "b": "2:10"]))
        #expect(AbLoop.off.message == Strings.text(.abCleared))
    }
}

@MainActor
final class LoopOnTheSeekBarTests: XCTestCase {
    func testTheSliderKeepsTheLoopPoints() {
        let s = SliderView(trackHeight: 4, trackHoverHeight: 6, label: "seek")
        s.frame = CGRect(x: 0, y: 0, width: 200, height: 28)
        XCTAssertNil(s.loopPoints)
        s.loopPoints = (0.25, nil)
        XCTAssertEqual(s.loopPoints?.a, 0.25)
        XCTAssertNil(s.loopPoints?.b)
        s.loopPoints = (0.25, 0.75)
        XCTAssertEqual(s.loopPoints?.b, 0.75)
        s.loopPoints = nil
        XCTAssertNil(s.loopPoints)
    }
}

@Suite struct PlaylistPanelModelTests {
    private func paths(_ count: Int) -> [String] { (0..<count).map { "/folder/file \($0).mp4" } }
    private let rowH = PlaylistPanelModel.rowHeight

    @Test func rowsAreClippedToTheListAndHitOnTheirVisiblePart() {
        let width = PlaylistPanelModel.width(forClient: 290)
        var p = PlaylistPanelModel(width: width, height: Theme.settingsHeaderH + 12 + rowH * 2.5, paths: paths(8), current: 0)
        #expect(p.closeRect.maxX <= width)
        #expect(p.names[0] == "file 0.mp4")
        let list = p.listRect
        let x = list.midX
        #expect(p.hit(x, list.minY - 1) == nil)
        #expect(p.hit(x, list.minY) == .file(0))
        #expect(p.visibleRowRect(2)?.height == rowH / 2)
        #expect(p.hit(x, list.maxY) == nil)
        p.scrollBy(rowH)
        #expect(p.hit(x, list.minY) == .file(1))
        #expect(p.visibleRowRect(0) == nil)
        #expect(p.hit(p.closeRect.midX, p.closeRect.midY) == .close)
    }

    @Test func theKeyboardScrollsAndSelectsWithoutChangingTheCurrentFile() {
        var p = PlaylistPanelModel(width: 360, height: Theme.settingsHeaderH + 12 + rowH * 3, paths: paths(12), current: 1)
        #expect(!p.focusVisible)
        _ = p.key(.page(1))
        #expect(p.focus == .file(4))
        #expect(p.visibleRowRect(4)?.height == rowH)
        let row = p.key(.activate)
        #expect(row == .file(4))
        #expect(p.current == 1)
        #expect(p.focusVisible)
        _ = p.key(.end)
        _ = p.key(.line(-1))
        #expect(p.focus == .file(10))
        _ = p.key(.page(-1))
        #expect(p.focus == .file(7))
        _ = p.key(.home)
        #expect(p.focus == .file(0) && p.scroll == 0)
        _ = p.key(.tab(backwards: false))
        let close = p.key(.activate)
        #expect(close == .close)
        _ = p.key(.tab(backwards: true))
        #expect(p.focus == .file(0))
        _ = p.key(.tab(backwards: true))
        #expect(p.focus == .close)
        _ = p.key(.tab(backwards: false))
        #expect(p.focus == .file(0))
    }

    @Test func aNewPlaylistRevealsItsCurrentRowAndDropsStalePresses() {
        var p = PlaylistPanelModel(width: 360, height: 180, paths: paths(4), current: 0)
        p.pressed = .file(0)
        let changed = p.replace(paths: paths(12), current: 10)
        #expect(changed)
        #expect(p.current == 10)
        #expect(p.focus == .file(10))
        #expect(p.visibleRowRect(10)?.height == rowH)
        #expect(p.pressed == nil)
        let again = p.replace(paths: paths(12), current: 10)
        #expect(!again)
    }

    @Test func theCloseButtonKeepsItsPressWhenTheListChanges() {
        var p = PlaylistPanelModel(width: 360, height: 180, paths: paths(4), current: 0)
        p.pressed = .close
        let changed = p.replace(paths: paths(5), current: 1)
        #expect(changed)
        #expect(p.pressed == .close)
    }

    @Test func theWidthFollowsTheWindow() {
        #expect(PlaylistPanelModel.width(forClient: 1000) == Theme.settingsW)
        #expect(PlaylistPanelModel.width(forClient: 290) == 290 - 2 * Theme.settingsInset)
    }
}

@Suite struct VideoMenuTests {
    private func state(_ edit: (inout MenuState) -> Void = { _ in }) -> MenuState {
        var s = MenuState()
        s.hasMedia = true
        s.canRepeatAb = true
        s.playlistCount = 3
        edit(&s)
        return s
    }

    @Test func fillScreenAndRotationAreCheckedAndOffForAudioAnd360() {
        let s = state { $0.fillScreen = true; $0.rotation = 90 }
        let options = MenuModel.pictureOptions(s)
        guard case .item(.toggleFillScreen, _, let checked, let enabled, let key) = options[0] else { Issue.record("no fill item"); return }
        #expect(checked && enabled)
        #expect(key == MenuKey(KeyChord.char("z")))
        #expect(MenuModel.rotations(s).map(\.title) == ["0°", "90°", "180°", "270°"])
        #expect(MenuModel.rotations(s).compactMap { if case .item(_, let t, true, _, _) = $0 { t } else { nil } } == ["90°"])
        for edit in [{ (s: inout MenuState) in s.profile = mediaProfile(kind: .audio, duration: 0, image: nil) }, { (s: inout MenuState) in s.is360 = true }] {
            let off = MenuModel.pictureOptions(state(edit))
            guard case .item(_, _, _, false, _) = off[0], case .submenu(_, false, _) = off[1] else { Issue.record("still enabled"); return }
        }
    }

    @Test func logColorsListEveryFormatAndOnlyVideoCanUseThem() {
        let s = state { $0.logColors = "vlog" }
        let entries = MenuModel.logColors(s)
        // Off, the formats of the core, a separator, the file picker.
        #expect(entries.count == logColorFormats().count + 3)
        #expect(entries.compactMap { if case .item(_, let t, true, _, _) = $0 { t } else { nil } } == ["Panasonic V-Log"])
        guard case .item(.loadLut, _, false, true, _) = entries.last! else { Issue.record("no LUT entry"); return }
        // The file picker is checked while a table of the user is on.
        guard case .item(.loadLut, _, true, true, _) = MenuModel.logColors(state { $0.logColors = "lut:/tmp/a.cube" }).last! else {
            Issue.record("the LUT entry is not checked"); return
        }
        let audio = state { $0.profile = mediaProfile(kind: .audio, duration: 0, image: nil) }
        guard case .item(_, _, _, false, _) = MenuModel.logColors(audio)[0] else { Issue.record("still enabled"); return }
    }

    @Test func playbackShowsTheLoopStateAndWhatThePlaylistAllows() {
        var s = state { $0.playlistCount = 1 }
        for (loop, key, checked) in [(AbLoop.off, Key.menuRepeatAb, false), (.point(1), .menuSetPointB, true), (.range(1, 2), .menuClearAb, true)] {
            s.abLoop = loop
            let items = MenuModel.playbackExtras(s)
            guard case .item(.repeatAb, let title, let c, true, let k) = items[0] else { Issue.record("no A-B item"); return }
            #expect(title == Strings.text(key) && c == checked)
            #expect(k == MenuKey(KeyChord.char("b")))
            // One file: nothing to shuffle, but the playlist still opens.
            guard case .item(.toggleShuffle, _, _, false, _) = items[1], case .item(.openPlaylist, _, _, true, let pk) = items[2] else {
                Issue.record("wrong shuffle or playlist entry"); return
            }
            #expect(pk == MenuKey(KeyChord.char("p", .command)))
        }
        s.playlistCount = 3
        s.shuffled = true
        s.pip = true
        s.canRepeatAb = false
        let items = MenuModel.playbackExtras(s)
        guard case .item(.repeatAb, _, _, false, _) = items[0], case .item(.toggleShuffle, _, true, true, _) = items[1],
            case .item(.openPlaylist, _, _, false, _) = items[2]
        else { Issue.record("wrong state"); return }
    }

    @Test func theMenuRulesFollowThePicture() {
        var c = MenuContext(hasMedia: true, canRepeatAb: true, playlistCount: 2)
        #expect(MenuRules.isEnabled(.fillScreen, c) && MenuRules.isEnabled(.rotateMenu, c))
        #expect(MenuRules.isEnabled(.repeatAb, c) && MenuRules.isEnabled(.shuffle, c) && MenuRules.isEnabled(.playlist, c))
        c.is360 = true
        #expect(!MenuRules.isEnabled(.fillScreen, c) && !MenuRules.isEnabled(.rotateMenu, c))
        c.pip = true
        #expect(!MenuRules.isEnabled(.playlist, c))
        c.playlistCount = 1
        #expect(!MenuRules.isEnabled(.shuffle, c))
    }

    @Test func theNewKeysAreInTheTable() {
        #expect(KeyMap.action(keyCode: 255, characters: "b", modifiers: []) == .repeatAb)
        #expect(KeyMap.action(keyCode: 255, characters: "z", modifiers: []) == .toggleFillScreen)
        #expect(KeyMap.action(keyCode: 255, characters: "p", modifiers: []) == .previousFile)
        #expect(KeyMap.action(keyCode: 255, characters: "p", modifiers: .command) == nil)
        #expect(MenuKey.of(.playlist) == MenuKey(KeyChord.char("p", .command)))
        let groups = ShortcutGroups.from(KeyBindings.all)
        let video = groups.first { $0.title == Strings.text(.menuVideo) }
        #expect(video?.entries.map(\.description) == [Strings.text(.shortcutFillScreen)])
        #expect(video?.entries.first?.alternatives == [["Z"]])
        let all = groups.flatMap(\.entries)
        #expect(all.first { $0.description == Strings.text(.shortcutRepeatAb) }?.alternatives == [["B"]])
        #expect(all.first { $0.description == Strings.text(.shortcutPlaylist) }?.alternatives == [["⌘", "P"]])
    }

    @Test func aRotatedPictureSwapsItsSides() {
        func info(_ rotation: UInt32) -> CGSize {
            var i = MediaInfo(
                path: "x", duration: 1, title: nil, kind: .video, artist: nil, album: nil, videoWidth: 1920, videoHeight: 1080, tracks: [],
                chapters: [], resumePosition: nil, projection: Look360Defaults.flat, insta360MissingTwin: false, insta360MissingLens: false,
                insta360Preview: false, videoRotation: rotation)
            i.videoRotation = rotation
            return i.displaySize
        }
        #expect(info(0) == CGSize(width: 1920, height: 1080))
        #expect(info(90) == CGSize(width: 1080, height: 1920))
        #expect(info(180) == CGSize(width: 1920, height: 1080))
        #expect(info(270) == CGSize(width: 1080, height: 1920))
    }
}
