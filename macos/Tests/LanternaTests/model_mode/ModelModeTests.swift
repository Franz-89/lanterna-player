import AppKit
import LanternaCore
import Testing
@testable import Lanterna

private let modelProfile = mediaProfile(kind: .model, duration: 0, image: nil)

@Suite struct ModelRulesTests {
    @Test func aWheelNotchIsOneStepAndASmoothScrollIsInProportion() {
        #expect(ModelRules.scroll(up: 3, deltaX: 0, deltaY: 3, precise: false, shift: false, backingScale: 2) == .zoom(steps: 1))
        #expect(ModelRules.scroll(up: -9, deltaX: 0, deltaY: -9, precise: false, shift: false, backingScale: 2) == .zoom(steps: -1))
        #expect(ModelRules.scroll(up: 12, deltaX: 0, deltaY: 12, precise: true, shift: false, backingScale: 2) == .zoom(steps: 0.5))
        #expect(ModelRules.scroll(up: -48, deltaX: 0, deltaY: -48, precise: true, shift: false, backingScale: 2) == .zoom(steps: -2))
        #expect(ModelRules.scroll(up: 0, deltaX: 4, deltaY: 0, precise: true, shift: false, backingScale: 2) == nil)
    }

    @Test func shiftMakesTheScrollMoveTheModelInPhysicalPixels() {
        #expect(ModelRules.scroll(up: 5, deltaX: 3, deltaY: 5, precise: true, shift: true, backingScale: 2) == .pan(dx: 6, dy: 10))
        // A wheel notch is worth a step's worth of points.
        #expect(
            ModelRules.scroll(up: 1, deltaX: 0, deltaY: 1, precise: false, shift: true, backingScale: 1)
                == .pan(dx: 0, dy: Double(ModelRules.pointsPerStep)))
        #expect(ModelRules.scroll(up: 0, deltaX: 0, deltaY: 0, precise: true, shift: true, backingScale: 2) == nil)
    }

    @Test func theLeftButtonTurnsAndShiftOrTheMiddleButtonMoves() {
        #expect(ModelRules.drag(button: 0, shift: false) == .orbit)
        #expect(ModelRules.drag(button: 0, shift: true) == .pan)
        #expect(ModelRules.drag(button: 2, shift: false) == .pan)
        #expect(ModelRules.drag(button: 2, shift: true) == .pan)
        #expect(ModelRules.drag(button: 1, shift: false) == nil)
        #expect(ModelRules.drag(button: 3, shift: false) == nil)
    }

    @Test func theViewportIsTheViewInPhysicalPixels() {
        let viewport = ModelRules.viewport(CGSize(width: 800, height: 450), backingScale: 2)
        #expect(viewport.width == 1600 && viewport.height == 900)
    }

    @Test func theWheelAlwaysZoomsAModel() {
        for (is360, command, overVolume) in [(false, false, false), (false, true, true), (true, false, false), (true, true, true)] {
            #expect(WheelTarget.of(is360: is360, command: command, overVolumeControl: overVolume, isImage: true, isModel: true) == .modelZoom)
        }
        #expect(WheelTarget.of(is360: false, command: false, overVolumeControl: false) == .volume)
    }

    @Test func theClockNeverGoesBackwards() {
        let first = ModelRules.now()
        #expect(ModelRules.now() >= first)
    }
}

@Suite struct ModelKeysTests {
    private func action(_ code: UInt16, _ chars: String?, _ mods: NSEvent.ModifierFlags = [], _ scope: KeyScope = .model) -> KeyAction? {
        KeyMap.action(keyCode: code, characters: chars, modifiers: mods, scope: scope)
    }

    @Test func theArrowsStepThroughTheModelsSpaceTurnsAndWDrawsTheEdges() {
        #expect(action(KeyMap.left, nil) == .previousFile)
        #expect(action(KeyMap.right, nil) == .nextFile)
        #expect(action(KeyMap.space, " ") == .toggleTurntable)
        #expect(action(255, "w") == .toggleWireframe)
        #expect(action(255, "i") == .showImageInfo)
        #expect(action(255, "i", .shift) == nil)
        #expect(action(255, "i", .command) == nil)
        // In video the same keys seek, and Space and W are not ours.
        #expect(action(KeyMap.left, nil, [], .timed) == .seekStep(direction: -1))
    }

    @Test func zoomAndTheFirstViewHaveTheirKeys() {
        #expect(action(255, "+") == .modelZoom(steps: 1))
        #expect(action(255, "=") == .modelZoom(steps: 1))
        #expect(action(255, "-") == .modelZoom(steps: -1))
        #expect(action(255, "+", .command) == .modelZoom(steps: 1))
        #expect(action(255, "-", .command) == .modelZoom(steps: -1))
        #expect(action(255, "0", .command) == .modelResetView)
        // Pictures and 360 video keep theirs.
        #expect(action(255, "+", .command, .image) == .imageZoom(steps: 1))
        #expect(action(255, "+", .command, .timed) == .zoomView(steps: 1))
    }

    @Test func theLookKeysTurnTheModel() {
        #expect(action(KeyMap.left, nil, .option) == .look(yaw: -1, pitch: 0))
        #expect(action(KeyMap.right, nil, .option) == .look(yaw: 1, pitch: 0))
        #expect(action(KeyMap.up, nil, .option) == .look(yaw: 0, pitch: 1))
        #expect(action(KeyMap.down, nil, .option) == .look(yaw: 0, pitch: -1))
    }

    @Test func keysThatMeanNothingOnAModelDoNothing() {
        #expect(action(KeyMap.down, nil) == nil)
        #expect(action(KeyMap.up, nil) == nil)
        for chars in ["m", "j", "l", "s", "a", "b", "5", ">", "z", "r", "t", "x", "c"] {
            #expect(action(255, chars) == nil, "\(chars)")
        }
    }

    @Test func theKeysOfEveryModeAreGatedByTheProfile() {
        #expect(action(255, "k") == .togglePause)
        #expect(!InputController.profileAllows(.togglePause, modelProfile))
        #expect(!InputController.profileAllows(.frameStep(forward: true), modelProfile))
        #expect(!InputController.profileAllows(.frameOrMinute(forward: true), modelProfile))
        #expect(!InputController.profileAllows(.volumeStep(direction: 1), modelProfile))
        #expect(InputController.profileAllows(.toggleTurntable, modelProfile))
        #expect(InputController.profileAllows(.nextFile, modelProfile))
        #expect(InputController.profileAllows(.toggleFullscreen, modelProfile))
    }

    @Test func aModelIsInTheModelScopeAndItsActionsBelongThere() {
        #expect(keyScopeForState(hasMedia: true, profile: modelProfile) == .model)
        #expect(keyScopeForState(hasMedia: false, profile: modelProfile) == .timed)
        for key in [KeyAction.modelZoom(steps: 1), .modelResetView, .toggleTurntable, .toggleWireframe] {
            #expect(key.scope == .model, "\(key)")
            #expect(key.viewInstead == nil && !key.needs360, "\(key)")
        }
        #expect(KeyAction.modelZoom(steps: 1).repeats)
        #expect(!KeyAction.toggleTurntable.repeats && !KeyAction.toggleWireframe.repeats && !KeyAction.modelResetView.repeats)
        #expect(KeyAction.look(yaw: 1, pitch: 0).scope == .any)
    }

    @Test func theTableListsTheModelKeysUnderTheirOwnHeading() {
        let rows = KeyBindings.all.filter { $0.topic == .models }
        // Left, Right, Space, W, I, +, ⌘+, -, ⌘-, ⌘0.
        #expect(rows.count == 10)
        #expect(rows.allSatisfy { $0.scope == .model })
        #expect(KeyTopic.models.title == Strings.text(.modelFiles))
        #expect(rows.contains { $0.text == .modelAutoRotate && $0.chord == .plain(.space) })
        #expect(rows.contains { $0.text == .modelWireframe && $0.chord == .char("w") })
        #expect(rows.contains { $0.text == .resetView && $0.chord == .char("0", .command) })
        // The row says "Information", not the picture's "Image information".
        #expect(rows.contains { $0.text == .imageInfo && $0.chord == .char("i") })
        #expect(!rows.contains { $0.text == .shortcutImageInfo })
    }

    @Test func theTooltipsNameTheKeysOfTheModelButtons() {
        #expect(BarTooltips.keyHint(for: .modelResetView) == "⌘0")
        #expect(BarTooltips.keyHint(for: .toggleWireframe) == "w")
        #expect(BarTooltips.keyHint(for: .showImageInfo) == "i")
        let context = BarTooltips.Context()
        #expect(BarTooltips.text(.wireframe, context).contains(Strings.text(.modelWireframe)))
        #expect(BarTooltips.text(.turntable, context).contains(Strings.text(.modelAutoRotate)))
        #expect(BarTooltips.text(.resetView, context).contains(Strings.resetView))
        #expect(BarTooltips.text(.info, context) == "\(Strings.text(.imageInfo)) (i)")
    }
}

@Suite struct ModelBarTests {
    private func params(_ width: CGFloat) -> BarLayoutParams {
        BarLayoutParams(width: width, mode: .model, pipAllowed: false, cast: false)
    }

    private var contentWidth: CGFloat {
        // Reset view, turntable, wireframe, information and fullscreen: 5 buttons and 4 gaps.
        let right = 5 * Theme.buttonSize + 4 * Theme.barButtonGap
        return Theme.barPad + 2 * Theme.buttonSize + Theme.barButtonGap + Theme.barGroupGap + right + Theme.barPad
    }

    @Test func theBarIsAsWideAsItsControlsAndHasNoTimeline() {
        let layout = BarLayout.modelLayout(params(960))
        #expect(abs(layout.width - contentWidth) < 0.01)
        for item in [BarItem.seek, .elapsed, .total, .playPause, .mute, .volume, .subtitles, .settings, .pip, .cast, .zoom, .rotate, .slideshow, .motion] {
            #expect(layout.frames[item] == nil, "\(item)")
        }
        for rect in layout.frames.values { #expect(rect.minX >= 0 && rect.maxX <= layout.width + 0.01) }
    }

    @Test func theOrderIsPreviousNextResetTurntableWireframeInfoFullscreen() {
        let order = BarLayout.modelLayout(params(960)).frames.sorted { $0.value.minX < $1.value.minX }.map(\.key)
        #expect(order == [.previous, .next, .resetView, .turntable, .wireframe, .info, .fullscreen])
    }

    @Test func aNarrowBarHidesInfoWireframeTurntableResetViewThenPreviousAndNext() {
        let watched: [BarItem] = [.info, .wireframe, .turntable, .resetView, .previous]
        var dropped: [BarItem] = []
        for w in stride(from: Int(contentWidth), through: 40, by: -1) {
            let layout = BarLayout.modelLayout(params(CGFloat(w)))
            #expect((layout.frames[.previous] != nil) == (layout.frames[.next] != nil))
            #expect(layout.frames[.fullscreen] != nil, "fullscreen at \(w)")
            for item in watched where layout.frames[item] == nil && !dropped.contains(item) { dropped.append(item) }
        }
        #expect(dropped == watched)
    }

    /// One point narrower than all five right controls drops only the information button (as the picture bar drops
    /// its information first); a whole button and gap narrower (`step`) keeps the wireframe still, one more drops it.
    @Test func oneStepNarrowerLosesTheInfoFirstThenTheWireframe() {
        let narrower = BarLayout.modelLayout(params(contentWidth - 1))
        #expect(narrower.frames[.info] == nil)
        for item in [BarItem.previous, .next, .resetView, .turntable, .wireframe, .fullscreen] { #expect(narrower.frames[item] != nil, "\(item)") }
        // Without info the content is contentWidth - (button + gap).
        let step = Theme.buttonSize + Theme.barButtonGap
        let withoutInfo = BarLayout.modelLayout(params(contentWidth - step))
        #expect(withoutInfo.frames[.info] == nil && withoutInfo.frames[.wireframe] != nil)
        #expect(abs(withoutInfo.width - (contentWidth - step)) < 0.01)
        let withoutWireframe = BarLayout.modelLayout(params(contentWidth - step - 1))
        #expect(withoutWireframe.frames[.wireframe] == nil && withoutWireframe.frames[.turntable] != nil)
    }

    @Test func theInfoButtonSitsBetweenTheWireframeAndFullscreen() {
        let frames = BarLayout.modelLayout(params(960)).frames
        guard let wireframe = frames[.wireframe], let info = frames[.info], let fullscreen = frames[.fullscreen] else {
            Issue.record("a control is missing")
            return
        }
        #expect(abs(info.minX - (wireframe.maxX + Theme.barButtonGap)) < 0.01)
        #expect(abs(fullscreen.minX - (info.maxX + Theme.barButtonGap)) < 0.01)
        // The picture bar keeps its own button.
        #expect(BarLayout.frames(BarLayoutParams(width: 960, mode: .picture))[.info] != nil)
    }

    @Test func theModelBarKeepsTheFullBarsHeightAndOnlyItsOwnModeUsesIt() {
        #expect(BarMode.model.height == BarMode.full.height)
        #expect(BarMode.model.margin == BarMode.full.margin)
        #expect(BarLayout.frames(params(960))[.resetView] != nil)
        #expect(BarLayout.frames(BarLayoutParams(width: 960, mode: .full))[.resetView] == nil)
        #expect(BarLayout.frames(BarLayoutParams(width: 960, mode: .picture))[.wireframe] == nil)
    }
}

@Suite struct ModelMenuTests {
    private func model(_ edit: (inout MenuState) -> Void = { _ in }) -> MenuState {
        var s = MenuState()
        s.hasMedia = true
        s.profile = modelProfile
        s.hasPrevious = true
        s.hasNext = true
        s.playlistCount = 3
        s.modelView = ModelViewState(wireframe: false, autoRotate: false)
        edit(&s)
        return s
    }

    private func submenu(_ entries: [MenuEntry], _ title: String) -> (enabled: Bool, items: [MenuEntry])? {
        for case .submenu(let t, let enabled, let items) in entries where t == title { return (enabled, items) }
        return nil
    }

    private func actions(_ entries: [MenuEntry]) -> [MenuAction] {
        var found: [MenuAction] = []
        for case .item(let action, _, _, _, _) in entries { found.append(action) }
        return found
    }

    @Test func aModelMenuHasPlaybackAndTheModelGroupAndNothingOfVideo() {
        let menu = MenuModel.contextMenu(model())
        #expect(actions(submenu(menu, Strings.playbackMenu)?.items ?? []) == [.previousFile, .nextFile, .openPlaylist])
        #expect(actions(submenu(menu, Strings.text(.modelFiles))?.items ?? []) == [.modelResetView, .modelAutoRotate, .modelWireframe, .showImageInfo])
        for title in [Strings.audioTracks, Strings.subtitlesMenu, Strings.videoMenu] {
            #expect(submenu(menu, title) == nil, "\(title)")
        }
        let top = actions(menu)
        #expect(top.contains(.openSettings) && top.contains(.openAbout) && top.contains(.toggleTopmost))
        #expect(!top.contains(.togglePip) && !top.contains(.screenshot))
        #expect(submenu(submenu(menu, Strings.playbackMenu)?.items ?? [], Strings.speedMenu) == nil)
    }

    @Test func theTurntableAndTheWireframeAreCheckedWhileTheyAreOn() {
        func checks(_ s: MenuState) -> [Bool] {
            var found: [Bool] = []
            for case .item(_, _, let checked, _, _) in submenu(MenuModel.contextMenu(s), Strings.text(.modelFiles))?.items ?? [] {
                found.append(checked)
            }
            return found
        }
        // The information entry is last and never checked.
        #expect(checks(model()) == [false, false, false, false])
        #expect(checks(model { $0.modelView = ModelViewState(wireframe: true, autoRotate: false) }) == [false, false, true, false])
        #expect(checks(model { $0.modelView = ModelViewState(wireframe: false, autoRotate: true) }) == [false, true, false, false])
    }

    @Test func previousAndNextFollowTheFolderAndTheModelEntriesNeedAModel() {
        let menu = MenuModel.contextMenu(model { $0.hasPrevious = false })
        for case .item(.previousFile, _, _, let enabled, _) in submenu(menu, Strings.playbackMenu)?.items ?? [] { #expect(!enabled) }
        for case .item(.nextFile, _, _, let enabled, _) in submenu(menu, Strings.playbackMenu)?.items ?? [] { #expect(enabled) }
        let none = MenuModel.modelView(model { $0.modelView = nil })
        for case .item(let action, _, _, let enabled, _) in none where action != .showImageInfo { #expect(!enabled) }
    }

    @Test func theInformationEntryNeedsAModelOutsidePictureInPictureAndShowsNoKey() {
        func entry(_ s: MenuState) -> (title: String, checked: Bool, enabled: Bool, key: MenuKey?)? {
            for case .item(.showImageInfo, let title, let checked, let enabled, let key) in
                submenu(MenuModel.contextMenu(s), Strings.text(.modelFiles))?.items ?? [] {
                return (title, checked, enabled, key)
            }
            return nil
        }
        let shown = entry(model())
        #expect(shown?.title == Strings.text(.imageInfo))
        #expect(shown?.checked == false && shown?.enabled == true)
        // A bare key would clash with a menu key equivalent.
        #expect(shown?.key == nil)
        #expect(entry(model { $0.pip = true })?.enabled == false)
        // Without a file there is no model menu at all.
        #expect(entry(model { $0.hasMedia = false }) == nil)
    }

    @Test func theMenuBarInformationCommandIsOfferedForAModel() {
        var c = MenuContext()
        c.profile = modelProfile
        #expect(!MenuRules.isEnabled(.imageInfo, c), "without a file")
        c.hasMedia = true
        #expect(MenuRules.isEnabled(.imageInfo, c))
        c.pip = true
        #expect(!MenuRules.isEnabled(.imageInfo, c))
    }

    @Test func aVideoOrAPictureGetsNoModelMenu() {
        var video = MenuState()
        video.hasMedia = true
        #expect(submenu(MenuModel.contextMenu(video), Strings.text(.modelFiles)) == nil)
        #expect(submenu(MenuModel.contextMenu(video), Strings.audioTracks) != nil)
        var picture = MenuState()
        picture.hasMedia = true
        picture.profile = mediaProfile(kind: .image, duration: 0, image: nil)
        #expect(submenu(MenuModel.contextMenu(picture), Strings.text(.modelFiles)) == nil)
    }

    @Test func theMenuBarCommandsOfAModelNeedAModelAndHaveNoKey() {
        var c = MenuContext()
        c.profile = modelProfile
        for command in [MenuCommand.modelResetView, .modelAutoRotate, .modelWireframe] {
            #expect(!MenuRules.isEnabled(command, c), "\(command) without a file")
            #expect(MenuKey.of(command) == nil)
            #expect(!command.usesBareKey)
        }
        c.hasMedia = true
        for command in [MenuCommand.modelResetView, .modelAutoRotate, .modelWireframe] {
            #expect(MenuRules.isEnabled(command, c), "\(command)")
            c.profile = mediaProfile(kind: .video, duration: 100, image: nil)
            #expect(!MenuRules.isEnabled(command, c), "\(command) on a video")
            c.profile = modelProfile
        }
    }

    @Test func aModelHasNoStatisticsAndNoGearPanel() {
        var c = MenuContext()
        c.hasMedia = true
        #expect(MenuRules.isEnabled(.statistics, c))
        c.profile = modelProfile
        #expect(!MenuRules.isEnabled(.statistics, c))
        #expect(GearPanelModel.build(.root, model()).items.isEmpty)
    }
}
