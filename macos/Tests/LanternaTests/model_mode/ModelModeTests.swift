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
            #expect(wheelTarget(model: true, is360: is360, imageZoom: true, command: command, overVolumeControl: overVolume) == .model)
        }
        #expect(wheelTarget(model: false, is360: false, imageZoom: false, command: false, overVolumeControl: false) == .volume)
    }

    @Test func theClockNeverGoesBackwards() {
        let first = ModelRules.now()
        #expect(ModelRules.now() >= first)
    }
}

/// The keys, the bar and the menus of a model are the core's; here is what the Mac makes of them.
@Suite struct ModelKeysTests {
    private func command(_ code: UInt16, _ chars: String?, _ mods: NSEvent.ModifierFlags = [], _ scope: KeyScope = .model) -> Command? {
        KeyMap.command(keyCode: code, characters: chars, modifiers: mods, scope: scope)
    }

    private func applies(_ command: Command) -> Bool {
        resolveCommand(
            command: command,
            situation: CommandSituation(hasMedia: true, profile: modelProfile, is360: false, paused: false, casting: false)) != nil
    }

    @Test func theArrowsStepThroughTheModelsSpaceTurnsAndWDrawsTheEdges() {
        #expect(command(KeyMap.left, nil) == .previousFile)
        #expect(command(KeyMap.right, nil) == .nextFile)
        #expect(command(49, " ") == .toggleTurntable)
        #expect(command(255, "w") == .toggleWireframe)
        #expect(command(255, "i") == .showImageInfo)
        #expect(command(255, "i", .command) == nil)
        #expect(command(255, "w", .command) == nil, "the menu bar closes the window")
    }

    @Test func zoomAndTheFirstViewHaveTheirKeys() {
        for mods in [NSEvent.ModifierFlags(), .command] {
            #expect(command(255, "+", mods) == .modelZoom(1))
            #expect(command(255, "=", mods) == .modelZoom(1))
            #expect(command(255, "-", mods) == .modelZoom(-1))
        }
        #expect(command(255, "0", .command) == .modelResetView)
        // Pictures and 360 video keep theirs.
        #expect(command(255, "+", .command, .image) == .imageZoom(1))
        #expect(command(255, "+", .command, .timed) == .zoomView(1))
    }

    @Test func theLookKeysTurnTheModel() {
        #expect(command(KeyMap.left, nil, .option) == .lookStep(yaw: -1, pitch: 0))
        #expect(command(KeyMap.up, nil, .option) == .lookStep(yaw: 0, pitch: 1))
        #expect(applies(.lookStep(yaw: 1, pitch: 0)))
    }

    @Test func keysThatMeanNothingOnAModelDoNothing() {
        #expect(command(KeyMap.down, nil) == nil)
        #expect(command(KeyMap.up, nil) == nil)
        for chars in ["m", "j", "l", "s", "a", "b", "5", ">", "z", "r", "t", "x", "c"] {
            #expect(command(255, chars) == nil, "\(chars)")
        }
        for command in [Command.togglePause, .frameStep(1), .frameOrMinute(1), .volumeStep(1), .cycleRepeat, .screenshot, .showStatistics] {
            #expect(!applies(command), "\(command)")
        }
        for command in [Command.toggleTurntable, .nextFile, .toggleFullscreen, .showPlaylist] { #expect(applies(command), "\(command)") }
    }

    @Test func aModelIsInTheModelScope() {
        #expect(keyScopeForState(hasMedia: true, profile: modelProfile) == .model)
        #expect(keyScopeForState(hasMedia: false, profile: modelProfile) == .timed)
    }

    @Test func thePanelListsTheKeysOfAModelOnlyWhileOneIsOpen() {
        let title = Strings.text(.modelFiles)
        #expect(!ShortcutGroups.current().contains { $0.title == title })
        let groups = ShortcutGroups.current(modelOpen: true)
        let lines = groups.first { $0.title == title }?.entries ?? []
        // The look keys, Left, Right, Space, I, W, + and ⌘+, - and ⌘-, ⌘0.
        #expect(lines.count == 9)
        #expect(lines.first { $0.description == Strings.text(.modelWireframe) }?.alternatives == [["W"]])
        #expect(lines.first { $0.description == Strings.resetView }?.alternatives == [["⌘", "0"]])
        // The line says "Information", not the picture's "Image information".
        #expect(lines.contains { $0.description == Strings.text(.imageInfo) })
        let all = groups.flatMap(\.entries).map(\.description)
        for gone in [Strings.text(.statisticsTitle), Strings.text(.shortcutRepeat), Strings.text(.shortcutPlayPause)] {
            #expect(!all.contains(gone), "\(gone)")
        }
    }
}

@Suite struct ModelBarTests {
    private func bar(_ edit: (inout BarModel) -> Void = { _ in }) -> BarModel {
        var bar = BarModel()
        bar.hasMedia = true
        bar.profile = modelProfile
        bar.modelView = ModelViewState(wireframe: true, autoRotate: false)
        edit(&bar)
        return bar
    }

    private func layout(_ width: CGFloat) -> BarFrames {
        BarFrames(
            BarLayoutParams(
                width: width, mode: .model, pipAllowed: false, cast: false, motion: false, playPause: false, timeline: false,
                elapsedWidth: 0, totalWidth: 0))
    }

    @Test func theBarIsAsWideAsItsControls() {
        #expect(BarMode.make(bar: modelProfile.bar, pip: false, fullScreen: false) == .model)
        let wide = layout(960)
        let order = wide.at(volumeOpen: 0).sorted { $0.value.minX < $1.value.minX }
        #expect(order.map(\.key) == [.previous, .next, .resetView, .turntable, .wireframe, .info, .fullscreen])
        #expect(abs(wide.width - ((order.last?.value.maxX ?? 0) + Theme.barPad)) < 0.01)
        #expect(layout(wide.width - 1).at(volumeOpen: 0)[.info] == nil)
    }

    @Test func theButtonsFollowTheSwitchesAndNameTheirKeys() {
        Strings.handOverTexts()
        let states = Dictionary(uniqueKeysWithValues: barControls(facts: bar().facts).map { ($0.control, $0) })
        for control in [BarControl.resetView, .turntable, .wireframe, .info] { #expect(states[control]?.usable == true, "\(control)") }
        #expect(states[.wireframe]?.active == true && states[.turntable]?.active == false)
        #expect(states[.turntable]?.name == Strings.text(.modelAutoRotate))
        #expect(barControls(facts: bar { $0.modelView = nil }.facts).first { $0.control == .wireframe }?.enabled == false)
        func tip(_ control: BarControl) -> String? { barTooltip(control: control, facts: bar().facts, scope: .model) }
        #expect(tip(.wireframe) == "\(Strings.text(.modelWireframe)) (w)")
        #expect(tip(.resetView) == "\(Strings.resetView) (⌘0)")
        #expect(tip(.info) == "\(Strings.text(.imageInfo)) (i)")
        #expect(tip(.turntable)?.hasPrefix(Strings.text(.modelAutoRotate)) == true)
    }
}

@Suite struct ModelMenuTests {
    private func model(_ edit: (inout MenuState) -> Void = { _ in }) -> MenuState {
        var s = MenuState()
        s.hasMedia = true
        s.profile = modelProfile
        s.hasNext = true
        s.playlistCount = 3
        s.model = ModelViewState(wireframe: true, autoRotate: false)
        edit(&s)
        return s
    }

    @Test func aModelHasItsOwnMenuWithoutKeys() {
        let menu = MenuModel.contextMenu(model())
        #expect(menu.map { $0.title ?? "-" } == [
            Strings.playbackMenu, Strings.text(.modelFiles), "-", Strings.alwaysOnTop, "-", Strings.text(.menuOpen), Strings.openRecent,
            Strings.settings, Strings.about,
        ])
        guard case .submenu(_, true, let view) = menu[1] else {
            Issue.record("no model menu")
            return
        }
        let titles = [Strings.resetView, Strings.text(.modelAutoRotate), Strings.text(.modelWireframe), Strings.text(.imageInfo)]
        #expect(view.map { $0.title ?? "-" } == titles)
        for case .item(let action, _, _, let key, _, let checked, let enabled) in view {
            // A bare key would clash with a menu key equivalent.
            #expect(key == nil && enabled, "\(action)")
            #expect(checked == (action == .toggleWireframe), "\(action)")
        }
        // Without a file, or with a video, there is no model menu.
        for other in [model { $0.hasMedia = false }, model { $0.profile = defaultMediaProfile() }] {
            #expect(!MenuModel.contextMenu(other).contains { $0.title == Strings.text(.modelFiles) })
        }
    }

    @Test func theMenuBarCommandsOfAModelNeedAModelAndHaveNoKey() {
        var facts = MenuFacts(profile: modelProfile)
        let own = [MenuCommand.modelResetView, .modelAutoRotate, .modelWireframe]
        for command in own {
            #expect(!MenuRules.isEnabled(command, facts), "\(command) without a file")
            #expect(MenuKey.of(command) == nil && !command.usesBareKey)
        }
        facts.hasMedia = true
        facts.model = ModelViewState(wireframe: false, autoRotate: false)
        for command in own + [.imageInfo, .fullscreen] { #expect(MenuRules.isEnabled(command, facts), "\(command)") }
        for command in [MenuCommand.statistics, .repeatMenu, .volumeUp, .castMenu, .screenshot, .playPause] {
            #expect(!MenuRules.isEnabled(command, facts), "\(command)")
        }
        facts.pip = true
        #expect(!MenuRules.isEnabled(.imageInfo, facts))
    }
}
