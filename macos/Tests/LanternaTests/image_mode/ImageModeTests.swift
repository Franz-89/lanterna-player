import AppKit
import LanternaCore
import Testing
@testable import Lanterna

@Suite struct ImageRulesTests {
    @Test func aSmoothScrollZoomsInProportionToTheNotchTheCoreDefines() {
        #expect(abs(imageWheelZoomFactor(notches: 1) - 1.2) < 1e-9)
        // Half a notch of travel zooms by the square root of a notch.
        #expect(abs(ImageRules.wheelFactor(points: ImageRules.pointsPerNotch / 2) - 1.2.squareRoot()) < 1e-9)
        #expect(ImageRules.wheelFactor(points: -ImageRules.pointsPerNotch) < 1)
    }

    @Test func thePointerReachesTheCoreInPhysicalPixelsFromTheTopLeft() {
        // A view with the origin at the bottom left (the content view): y is turned over.
        let up = ImageRules.physicalPoint(CGPoint(x: 10, y: 30), height: 100, flipped: false, backingScale: 2)
        #expect(up.x == 20 && up.y == 140)
        let down = ImageRules.physicalPoint(CGPoint(x: 10, y: 30), height: 100, flipped: true, backingScale: 2)
        #expect(down.x == 20 && down.y == 60)
        // A move up on screen is a negative pan; the picture follows the pointer.
        let move = ImageRules.physicalDelta(CGSize(width: 3, height: 4), flipped: false, backingScale: 2)
        #expect(move.dx == 6 && move.dy == -8)
        let flipped = ImageRules.physicalDelta(CGSize(width: 3, height: 4), flipped: true, backingScale: 2)
        #expect(flipped.dx == 6 && flipped.dy == 8)
    }

    @Test func theZoomMessageSaysFitOrThePercentage() {
        #expect(ImageRules.zoomText(ImageViewState(scale: 0.4, fit: true, pannable: false)) == Strings.text(.zoomFit))
        #expect(ImageRules.zoomText(ImageViewState(scale: 1.5, fit: false, pannable: true)) == "150%")
        #expect(ImageRules.zoomText(ImageViewState(scale: 0.001, fit: false, pannable: false)) == "1%")
    }

    @Test func theAppAsksTheCoreWhetherANewFileSizesTheWindow() {
        let all: [WindowSize] = [.half, .original, .double, .custom]
        for mode in all {
            #expect(!shouldFitWindow(enteringImage: true, wasImage: true, fromAudio: false, windowSize: mode, userShaped: false))
        }
        #expect(shouldFitWindow(enteringImage: true, wasImage: false, fromAudio: false, windowSize: .original, userShaped: true))
        #expect(!shouldFitWindow(enteringImage: false, wasImage: false, fromAudio: false, windowSize: .custom, userShaped: true))
        #expect(shouldFitWindow(enteringImage: false, wasImage: false, fromAudio: true, windowSize: .custom, userShaped: true))
    }

    @Test func actualSizeFromAMenuReachesOneToOneFromWhateverTheZoomIs() {
        #expect(imageActualSizeStep(state: ImageViewState(scale: 0.4, fit: true, pannable: false)) == .toggle)
        #expect(imageActualSizeStep(state: ImageViewState(scale: 2, fit: false, pannable: true)) == .zoom(factor: 0.5))
        #expect(imageActualSizeStep(state: ImageViewState(scale: 1.001, fit: false, pannable: false)) == .keep)
    }
}

@Suite struct ImageKeysTests {
    private func action(_ code: UInt16, _ chars: String?, _ mods: NSEvent.ModifierFlags = [], _ scope: KeyScope) -> KeyAction? {
        KeyMap.action(keyCode: code, characters: chars, modifiers: mods, scope: scope)
    }

    @Test func theArrowsStepThroughThePicturesAndSpaceRunsTheSlideshow() {
        #expect(action(KeyMap.left, nil, [], .image) == .previousFile)
        #expect(action(KeyMap.right, nil, [], .image) == .nextFile)
        #expect(action(KeyMap.space, " ", [], .image) == .toggleSlideshow)
        // In video the same keys seek, and Space is left to the menu's play/pause.
        #expect(action(KeyMap.left, nil, [], .timed) == .seekStep(direction: -1))
        #expect(action(KeyMap.space, " ", [], .timed) == nil)
    }

    @Test func zoomFitAndRotationHaveTheirKeys() {
        #expect(action(255, "z", [], .image) == .imageToggleActualSize)
        #expect(action(255, "z", [], .timed) == .toggleFillScreen)
        #expect(action(255, "+", [], .image) == .imageZoom(steps: 1))
        #expect(action(255, "=", [], .image) == .imageZoom(steps: 1))
        #expect(action(255, "-", [], .image) == .imageZoom(steps: -1))
        #expect(action(255, "+", .command, .image) == .imageZoom(steps: 1))
        #expect(action(255, "-", .command, .image) == .imageZoom(steps: -1))
        #expect(action(255, "0", .command, .image) == .imageResetView)
        #expect(action(255, "r", [], .image) == .rotateStep(1))
        #expect(action(255, "r", .shift, .image) == .rotateStep(-1))
        // 360 video keeps its own zoom and reset.
        #expect(action(255, "+", .command, .timed) == .zoomView(steps: 1))
        #expect(action(255, "r", [], .timed) == .resetView)
        // The image keys mean nothing in video.
        #expect(action(255, "-", [], .timed) == nil)
        #expect(action(255, "0", .command, .timed) == nil)
    }

    @Test func iOpensTheInformationOnlyInTheImageAndModelScopes() {
        #expect(action(255, "i", [], .image) == .showImageInfo)
        #expect(action(255, "i", [], .model) == .showImageInfo)
        // In video the same key is Picture-in-Picture; ⌘I is the statistics, a menu key that the key map leaves alone.
        #expect(action(255, "i", [], .timed) == .togglePip)
        for scope in [KeyScope.image, .model, .timed] {
            #expect(action(255, "i", .command, scope) == nil)
            #expect(action(255, "i", .shift, scope) == nil)
        }
        // One action for both modes: only the image and model key maps produce it, so the scope is Any.
        #expect(KeyAction.showImageInfo.scope == .any)
        #expect(!KeyAction.showImageInfo.repeats)
        let row = KeyBindings.all.first { $0.text == .shortcutImageInfo }
        #expect(row?.topic == .images && row?.scope == .image)
        #expect(row?.chord == KeyChord.char("i"))
        let modelRow = KeyBindings.all.first { $0.topic == .models && $0.text == .imageInfo }
        #expect(modelRow?.topic == .models && modelRow?.scope == .model)
        #expect(modelRow?.chord == KeyChord.char("i"))
    }

    @Test func lPlaysTheMotionOfAPictureAndKeepsItsSeekInVideo() {
        #expect(action(255, "l", [], .image) == .toggleMotion)
        #expect(action(255, "l", [], .timed) == .seekSeconds(10))
        // ⌘L is the address, a menu key that the key map leaves alone; ⇧L is nothing.
        for scope in [KeyScope.image, .timed] {
            #expect(action(255, "l", .command, scope) == nil)
            #expect(action(255, "l", .shift, scope) == nil)
        }
        #expect(KeyAction.toggleMotion.scope == .image)
        #expect(!KeyAction.toggleMotion.repeats)
        #expect(KeyAction.toggleMotion.viewInstead == nil)
        let row = KeyBindings.all.first { $0.text == .shortcutMotion }
        #expect(row?.topic == .images && row?.scope == .image)
        #expect(row?.chord == KeyChord.char("l"))
    }

    @Test func keysThatMeanNothingOnAPictureDoNothing() {
        for (code, chars) in [(UInt16(125), nil), (126, nil), (255, "m"), (255, "j"), (255, "s"), (255, "a"), (255, "b"), (255, "5"), (255, ">")]
            as [(UInt16, String?)]
        {
            #expect(action(code, chars, [], .image) == nil, "\(chars ?? "arrow \(code)")")
        }
    }

    @Test func theKeysOfAnimationsAreForEveryModeAndTheProfileGatesThem() {
        for scope in [KeyScope.timed, .image] {
            #expect(action(255, "k", [], scope) == .togglePause)
            #expect(action(255, ",", [], scope) == .frameStep(forward: false))
            #expect(action(255, ".", [], scope) == .frameStep(forward: true))
            #expect(action(KeyMap.right, nil, .shift, scope) == .frameOrMinute(forward: true))
        }
        let still = mediaProfile(kind: .image, duration: 0, image: nil)
        let video = mediaProfile(kind: .video, duration: 100, image: nil)
        #expect(!InputController.profileAllows(.togglePause, still))
        #expect(!InputController.profileAllows(.frameStep(forward: true), still))
        #expect(!InputController.profileAllows(.volumeStep(direction: 1), still))
        #expect(!InputController.profileAllows(.speedStep(direction: 1), still))
        #expect(!InputController.profileAllows(.seekSeconds(10), still))
        #expect(InputController.profileAllows(.togglePause, video))
        #expect(InputController.profileAllows(.volumeStep(direction: 1), video))
    }

    @Test func noKeyIsBoundTwiceInOneModeAndEveryImageRowIsInTheImagesTopic() {
        let images = KeyBindings.all.filter { $0.topic == .images }
        #expect(images.count == 13)
        #expect(images.allSatisfy { $0.scope == .image })
        #expect(KeyBindings.all.contains { $0.text == .shortcutSlideshow })
        #expect(KeyTopic.images.title == Strings.text(.imageFiles))
    }

    @Test func theWheelZoomsPicturesWhateverTheModifier() {
        #expect(WheelTarget.of(is360: false, command: false, overVolumeControl: false, isImage: true) == .imageZoom)
        #expect(WheelTarget.of(is360: false, command: true, overVolumeControl: true, isImage: true) == .imageZoom)
        #expect(WheelTarget.of(is360: false, command: false, overVolumeControl: false) == .volume)
        #expect(WheelTarget.of(is360: true, command: false, overVolumeControl: false) == .zoom)
    }

    @Test func aPictureShownAs360ZoomsTheViewWithTheWheel() {
        #expect(WheelTarget.of(is360: true, command: false, overVolumeControl: false, isImage: true) == .zoom)
        #expect(WheelTarget.of(is360: true, command: true, overVolumeControl: true, isImage: true) == .zoom)
    }

    @Test func aPictureStaysInTheImageScopeWhateverItsView() {
        let still = mediaProfile(kind: .image, duration: 0, image: nil)
        let video = mediaProfile(kind: .video, duration: 100, image: nil)
        #expect(keyScopeForState(hasMedia: true, profile: still) == .image)
        #expect(keyScopeForState(hasMedia: false, profile: still) == .timed)
        #expect(keyScopeForState(hasMedia: true, profile: video) == .timed)
    }

    @Test func aPictureShownAs360KeepsItsKeysAndTurnsTheView() {
        // The look keys work in the scope of a picture as in that of a video.
        for scope in [KeyScope.timed, .image] {
            #expect(action(KeyMap.left, nil, .option, scope) == .look(yaw: -1, pitch: 0))
            #expect(action(KeyMap.up, nil, .option, scope) == .look(yaw: 0, pitch: 1))
        }
        #expect(KeyAction.look(yaw: 1, pitch: 0).scope == .any)
        // The keys of a picture are the same; the zoom and fit ones act on the view while it is a sphere.
        #expect(action(255, "+", .command, .image)?.viewInstead == .zoom(steps: 1))
        #expect(action(255, "-", [], .image)?.viewInstead == .zoom(steps: -1))
        for (chars, mods) in [("z", NSEvent.ModifierFlags()), ("0", .command), ("r", []), ("r", .shift)] {
            #expect(action(255, chars, mods, .image)?.viewInstead == .reset, "\(chars)")
        }
        // Left, Right, Space, I and L work as on any picture, and so do the animation keys.
        for key in [KeyAction.previousFile, .nextFile, .toggleSlideshow, .showImageInfo, .toggleMotion, .togglePause, .frameStep(forward: true), .togglePip] {
            #expect(key.viewInstead == nil, "\(key)")
        }
    }
}

@Suite struct ImageBarTests {
    private func params(_ width: CGFloat, playPause: Bool = false, timeline: Bool = false, motion: Bool = false) -> BarLayoutParams {
        BarLayoutParams(width: width, mode: .picture, pipAllowed: false, cast: false, playPause: playPause, timeline: timeline, motion: motion)
    }

    private func contentWidth(playPause: Bool, motion: Bool = false) -> CGFloat {
        let lw = 2 * Theme.buttonSize + Theme.barButtonGap + (playPause ? Theme.barButtonGap + Theme.playSize : 0)
        let count: CGFloat = motion ? 7 : 6
        let rw = count * Theme.buttonSize + (count - 1) * Theme.barButtonGap
        return Theme.barPad + lw + Theme.barGroupGap + rw + Theme.barPad
    }

    @Test func withoutATimelineTheBarIsAsWideAsItsControls() {
        for playPause in [false, true] {
            let layout = BarLayout.imageLayout(params(960, playPause: playPause))
            #expect(abs(layout.width - contentWidth(playPause: playPause)) < 0.01)
            #expect(layout.frames[.seek] == nil && layout.frames[.elapsed] == nil && layout.frames[.total] == nil)
            #expect(layout.frames[.mute] == nil && layout.frames[.volume] == nil && layout.frames[.subtitles] == nil)
            #expect((layout.frames[.playPause] != nil) == playPause)
            for item in [BarItem.previous, .next, .zoom, .rotate, .slideshow, .info, .settings, .fullscreen] {
                #expect(layout.frames[item] != nil, "\(item)")
            }
            for rect in layout.frames.values { #expect(rect.minX >= 0 && rect.maxX <= layout.width + 0.01) }
        }
    }

    @Test func theOrderOfThePictureControlsIsPreviousNextPlayPauseThenZoomRotateSlideshowInfoSettingsFullscreen() {
        let order = BarLayout.imageLayout(params(960, playPause: true)).frames.sorted { $0.value.minX < $1.value.minX }.map(\.key)
        #expect(order == [.previous, .next, .playPause, .zoom, .rotate, .slideshow, .info, .settings, .fullscreen])
    }

    @Test func aNarrowBarHidesTotalElapsedInfoRotateZoomThenPreviousAndNext() {
        let full = BarLayout.imageLayout(params(Theme.barMaxW, playPause: true, timeline: true))
        for item in [BarItem.elapsed, .seek, .total, .previous, .next, .playPause, .zoom, .rotate, .slideshow, .info, .settings, .fullscreen] {
            #expect(full.frames[item] != nil, "\(item)")
        }
        #expect(full.width == Theme.barMaxW)
        let watched: [BarItem] = [.total, .elapsed, .info, .rotate, .zoom, .previous]
        var dropped: [BarItem] = []
        for w in stride(from: Int(Theme.barMaxW), through: 200, by: -1) {
            let layout = BarLayout.imageLayout(params(CGFloat(w), playPause: true, timeline: true))
            #expect((layout.frames[.previous] != nil) == (layout.frames[.next] != nil))
            for item in watched where layout.frames[item] == nil && !dropped.contains(item) { dropped.append(item) }
            for item in [BarItem.slideshow, .settings, .fullscreen] { #expect(layout.frames[item] != nil, "\(item) at \(w)") }
        }
        #expect(dropped == watched)
    }

    @Test func withoutATimelineANarrowBarLosesTheInformationButtonFirst() {
        let width = contentWidth(playPause: true)
        let exact = BarLayout.imageLayout(params(width, playPause: true))
        #expect(exact.frames[.info] != nil && exact.frames[.rotate] != nil)
        let narrower = BarLayout.imageLayout(params(width - 1, playPause: true))
        #expect(narrower.frames[.info] == nil)
        for item in [BarItem.rotate, .zoom, .previous, .next, .slideshow, .settings, .fullscreen] {
            #expect(narrower.frames[item] != nil, "\(item)")
        }
    }

    @Test func theMotionButtonIsOnlyThereForAPictureWithAClipAndSitsBeforeTheSlideshow() {
        #expect(BarLayout.imageLayout(params(960, playPause: true)).frames[.motion] == nil)
        let layout = BarLayout.imageLayout(params(960, playPause: true, motion: true))
        let order = layout.frames.sorted { $0.value.minX < $1.value.minX }.map(\.key)
        #expect(order == [.previous, .next, .playPause, .zoom, .rotate, .motion, .slideshow, .info, .settings, .fullscreen])
        // Without a timeline the bar is as wide as its controls, so it grows by the button.
        #expect(abs(layout.width - contentWidth(playPause: true, motion: true)) < 0.01)
        #expect(layout.width > BarLayout.imageLayout(params(960, playPause: true)).width)
        #expect(BarLayout.frames(BarLayoutParams(width: 960, mode: .full, motion: true))[.motion] == nil)
    }

    @Test func aNarrowPictureBarWithAMotionButtonHidesTotalElapsedInfoMotionRotateZoomThenPreviousAndNext() {
        let watched: [BarItem] = [.total, .elapsed, .info, .motion, .rotate, .zoom, .previous]
        var dropped: [BarItem] = []
        for w in stride(from: Int(Theme.barMaxW), through: 200, by: -1) {
            let layout = BarLayout.imageLayout(params(CGFloat(w), playPause: true, timeline: true, motion: true))
            for item in watched where layout.frames[item] == nil && !dropped.contains(item) { dropped.append(item) }
            for item in [BarItem.slideshow, .settings, .fullscreen] { #expect(layout.frames[item] != nil, "\(item) at \(w)") }
        }
        #expect(dropped == watched)
    }

    @Test func theInformationButtonIsOnlyOnThePictureBar() {
        #expect(BarLayout.frames(BarLayoutParams(width: 960, mode: .full))[.info] == nil)
    }

    @Test func theBarModeHasTheFullBarsHeight() {
        #expect(BarMode.picture.height == BarMode.full.height)
        #expect(BarMode.picture.margin == BarMode.full.margin)
        #expect(BarLayout.frames(params(960, playPause: true))[.zoom] != nil)
    }
}

@Suite struct ImageMenuTests {
    private func picture(_ edit: (inout MenuState) -> Void = { _ in }) -> MenuState {
        var s = MenuState()
        s.hasMedia = true
        s.profile = mediaProfile(kind: .image, duration: 0, image: nil)
        s.hasPrevious = true
        s.hasNext = true
        s.canSlideshow = true
        edit(&s)
        return s
    }

    private func submenu(_ entries: [MenuEntry], _ title: String) -> (enabled: Bool, items: [MenuEntry])? {
        for case .submenu(let t, let enabled, let items) in entries where t == title { return (enabled, items) }
        return nil
    }

    private func actions(_ entries: [MenuEntry]) -> [MenuAction] {
        entries.compactMap { if case .item(let action, _, _, _, _) = $0 { action } else { nil } }
    }

    @Test func aPictureMenuHasNavigationSlideshowZoomRotate360AndScreenshot() {
        let menu = MenuModel.contextMenu(picture())
        let playback = submenu(menu, Strings.playbackMenu)
        #expect(Array(actions(playback?.items ?? []).prefix(3)) == [.previousFile, .nextFile, .toggleSlideshow])
        let video = submenu(menu, Strings.videoMenu)
        #expect(video?.enabled == true)
        let zoom = submenu(video?.items ?? [], Strings.text(.menuZoom))
        #expect(actions(zoom?.items ?? []) == [.imageFit, .imageActualSize, .imageZoomIn, .imageZoomOut])
        #expect(zoom?.enabled == true)
        #expect(submenu(video?.items ?? [], Strings.text(.menuRotate))?.enabled == true)
        #expect(submenu(video?.items ?? [], Strings.menu360)?.enabled == true)
        let videoActions = actions(video?.items ?? [])
        #expect(videoActions.contains(.screenshot))
    }

    @Test func audioSubtitlesSpeedAndCastAreOffOnAPicture() {
        let menu = MenuModel.contextMenu(picture())
        #expect(submenu(menu, Strings.audioTracks)?.enabled == false)
        #expect(submenu(menu, Strings.subtitlesMenu)?.enabled == false)
        #expect(submenu(submenu(menu, Strings.playbackMenu)?.items ?? [], Strings.speedMenu)?.enabled == false)
        #expect(submenu(menu, Strings.text(.menuCast))?.enabled == false)
    }

    @Test func aVideoMenuHasNoPictureEntries() {
        var s = MenuState()
        s.hasMedia = true
        let menu = MenuModel.contextMenu(s)
        #expect(submenu(menu, Strings.audioTracks)?.enabled == true)
        let video = submenu(menu, Strings.videoMenu)
        #expect(submenu(video?.items ?? [], Strings.text(.menuZoom)) == nil)
        let playbackActions = actions(submenu(menu, Strings.playbackMenu)?.items ?? [])
        #expect(!playbackActions.contains(.toggleSlideshow))
    }

    @Test func theSlideshowEntryNeedsMoreThanOnePictureAndShowsWhenItRuns() {
        func entry(_ s: MenuState) -> (checked: Bool, enabled: Bool)? {
            for case .item(.toggleSlideshow, _, let checked, let enabled, _) in submenu(MenuModel.contextMenu(s), Strings.playbackMenu)?.items ?? [] {
                return (checked, enabled)
            }
            return nil
        }
        #expect(entry(picture())?.enabled == true)
        #expect(entry(picture { $0.canSlideshow = false })?.enabled == false)
        #expect(entry(picture { $0.slideshow = true })?.checked == true)
    }

    @Test func theMotionEntryFollowsTheSlideshowOnlyForAPictureWithAClip() {
        func playback(_ s: MenuState) -> [MenuEntry] { submenu(MenuModel.contextMenu(s), Strings.playbackMenu)?.items ?? [] }
        #expect(!actions(playback(picture())).contains(.toggleMotion))
        #expect(!actions(playback(picture { $0.motion = true })).contains(.toggleMotion))
        let items = playback(picture { $0.canMotion = true })
        let order = actions(items)
        #expect(order.firstIndex(of: .toggleMotion) == order.firstIndex(of: .toggleSlideshow).map { $0 + 1 })
        guard case .item(_, let title, let checked, let enabled, let key)? = items.first(where: {
            if case .item(.toggleMotion, _, _, _, _) = $0 { true } else { false }
        }) else {
            Issue.record("no motion entry")
            return
        }
        #expect(title == Strings.text(.motionPlay) && !checked && enabled && key == nil)
        for case .item(.toggleMotion, let playing, let on, _, _) in playback(picture { $0.canMotion = true; $0.motion = true }) {
            #expect(playing == Strings.text(.motionStop) && !on)
        }
        // No picture open: nothing to offer.
        var empty = picture { $0.canMotion = true }
        empty.hasMedia = false
        #expect(!actions(playback(empty)).contains(.toggleMotion))
    }

    @Test func theMotionCommandOfTheMenuBarNeedsAPictureWithAClipAndHasNoKey() {
        var c = MenuContext()
        c.profile = mediaProfile(kind: .image, duration: 0, image: nil)
        c.canMotion = true
        #expect(!MenuRules.isEnabled(.motion, c))
        c.hasMedia = true
        #expect(MenuRules.isEnabled(.motion, c))
        c.canMotion = false
        #expect(!MenuRules.isEnabled(.motion, c))
        #expect(MenuKey.of(.motion) == nil)
        #expect(!MenuCommand.motion.usesBareKey)
    }

    @Test func theInformationEntryFollowsZoomIsNeverCheckedAndShowsNoKey() {
        let entries = submenu(MenuModel.contextMenu(picture()), Strings.videoMenu)?.items ?? []
        let zoomAt = entries.firstIndex { if case .submenu(let title, _, _) = $0 { title == Strings.text(.menuZoom) } else { false } }
        guard let zoomAt, entries.indices.contains(zoomAt + 1),
            case .item(let action, let title, let checked, let enabled, let key) = entries[zoomAt + 1]
        else {
            Issue.record("no entry after the zoom submenu")
            return
        }
        #expect(action == .showImageInfo && title == Strings.text(.imageInfo))
        #expect(!checked && enabled)
        // The plain key would clash with a menu key equivalent, so the menus show none.
        #expect(key == nil)
    }

    @Test func theInformationEntryIsOnlyForAPictureAndNotInPictureInPicture() {
        func entry(_ s: MenuState) -> Bool? {
            for case .item(.showImageInfo, _, _, let enabled, _) in submenu(MenuModel.contextMenu(s), Strings.videoMenu)?.items ?? [] {
                return enabled
            }
            return nil
        }
        #expect(entry(picture()) == true)
        #expect(entry(picture { $0.pip = true }) == false)
        #expect(entry(picture { $0.is360 = true }) == true)
        var video = MenuState()
        video.hasMedia = true
        #expect(entry(video) == nil)
        #expect(entry(MenuState()) == nil)
    }

    @Test func theInformationCommandOfTheMenuBarNeedsAPictureAndHasNoKey() {
        var c = MenuContext()
        #expect(!MenuRules.isEnabled(.imageInfo, c))
        c.hasMedia = true
        for kind in [MediaKind.video, .audio] {
            c.profile = mediaProfile(kind: kind, duration: 100, image: nil)
            #expect(!MenuRules.isEnabled(.imageInfo, c), "\(kind)")
        }
        c.profile = mediaProfile(kind: .image, duration: 0, image: nil)
        #expect(MenuRules.isEnabled(.imageInfo, c))
        c.is360 = true
        #expect(MenuRules.isEnabled(.imageInfo, c))
        c.pip = true
        #expect(!MenuRules.isEnabled(.imageInfo, c))
        #expect(MenuKey.of(.imageInfo) == nil)
        #expect(!MenuCommand.imageInfo.usesBareKey)
    }

    @Test func theZoomSubmenuChecksFitOrActualSize() {
        func checks(_ view: ImageViewState?) -> [Bool] {
            let video = submenu(MenuModel.contextMenu(picture { $0.imageView = view }), Strings.videoMenu)
            let zoom = submenu(video?.items ?? [], Strings.text(.menuZoom))
            return (zoom?.items ?? []).prefix(2).compactMap { if case .item(_, _, let checked, _, _) = $0 { checked } else { nil } }
        }
        #expect(checks(ImageViewState(scale: 0.5, fit: true, pannable: false)) == [true, false])
        #expect(checks(ImageViewState(scale: 1, fit: false, pannable: true)) == [false, true])
        #expect(checks(ImageViewState(scale: 2, fit: false, pannable: true)) == [false, false])
    }

    @Test func theMenuBarKeysThatDoNotApplyToAPictureAreOff() {
        var c = MenuContext()
        c.hasMedia = true
        c.profile = mediaProfile(kind: .image, duration: 0, image: nil)
        for command in [MenuCommand.playPause, .seekForward, .seekBack, .volumeUp, .volumeDown, .mute, .speedUp, .speedDown, .speedMenu, .sleepMenu, .introMenu] {
            #expect(!MenuRules.isEnabled(command, c), "\(command)")
        }
        c.canSlideshow = true
        #expect(MenuRules.isEnabled(.slideshow, c))
        for command in [MenuCommand.zoomMenu, .zoomFit, .zoomActual, .zoomIn, .zoomOut] { #expect(MenuRules.isEnabled(command, c), "\(command)") }
        c.is360 = true
        #expect(!MenuRules.isEnabled(.zoomIn, c))
        var video = MenuContext()
        video.hasMedia = true
        for command in [MenuCommand.playPause, .seekForward, .volumeUp, .speedUp, .sleepMenu] { #expect(MenuRules.isEnabled(command, video), "\(command)") }
        #expect(!MenuRules.isEnabled(.zoomIn, video))
    }

    @Test func theGearOfAPictureHoldsRotationThe360ModeAndTheIntervalOnly() {
        var s = picture { $0.slideshowIntervalSecs = 10; $0.rotation = 90 }
        var targets = GearPanelModel.build(.root, s).items.compactMap(\.subpanelTarget)
        #expect(targets == [.rotate, .view360, .slideshowInterval])
        #expect(GearPanelModel.build(.root, s).items.compactMap(\.valueText).first == "90°")
        #expect(GearPanelModel.build(.root, s).items.last?.valueText == Strings.seekStep(10))
        s.profile.view360 = false
        targets = GearPanelModel.build(.root, s).items.compactMap(\.subpanelTarget)
        #expect(targets == [.rotate, .slideshowInterval])
        let interval = GearPanelModel.build(.slideshowInterval, s).items
        #expect(interval.count == 7)
        #expect(interval.compactMap(\.checkedState).filter { $0 }.count == 1)
        #expect(interval.first { $0.checkedState == true }?.label == Strings.seekStep(10))
    }

    @Test func theIntervalChoicesAreTheSevenPresetsWithAnUnlistedValueInItsPlace() {
        #expect(MenuModel.slideshowIntervalChoices(current: 5) == [2, 3, 5, 10, 20, 30, 60])
        #expect(MenuModel.slideshowIntervalChoices(current: 15) == [2, 3, 5, 10, 15, 20, 30, 60])
    }
}
