import AppKit
import LanternaCore

/// Turns the keyboard, the mouse, the scroll wheel and the trackpad gestures on the video into player
/// commands. Controls the pointer is on handle their own events; what reaches the window (the bare
/// video) comes here. Each change shows the same on-screen message as Windows.
final class InputController {
    private unowned let window: PlayerWindow
    private let controls: ControlsController
    private let player: () -> PlayerController?
    /// Builds the right-click menu (set once the menu bar exists).
    var contextMenu: (() -> NSMenu)?
    /// Shows a menu from the keyboard at a point of the content view; it returns when the menu closes. Tests replace
    /// it, since the real one waits for a person.
    var presentMenu: (NSMenu, NSPoint, NSView) -> Void = { menu, point, view in menu.popUp(positioning: nil, at: point, in: view) }
    /// ⌘V: plays the copied address (set by the app delegate).
    var onPasteAddress: (() -> Void)?

    // Clicks and drags
    private var pressEvent: NSEvent?
    private var dragged = false
    private var pendingPause: DispatchWorkItem?
    /// Where the pointer was at the last step of a drag that pans an enlarged picture; `nil` when none does.
    private var panLast: NSPoint?
    /// A drag that turns or moves a 3D model, with where the pointer was at its last step; `nil` when none goes.
    private var modelDrag: (kind: ModelRules.Drag, last: NSPoint)?

    // Scrolling and pinching
    private var scroll = ScrollTracker()
    private var scrollStart: Double?
    private var scrollEnd: DispatchWorkItem?
    private var pinch = PinchTracker()
    /// The volume last asked for: scroll events outrun the player's own reports.
    private var requestedVolume: (value: Double, at: Date)?

    init(window: PlayerWindow, controls: ControlsController, player: @escaping () -> PlayerController?) {
        self.window = window
        self.controls = controls
        self.player = player
    }

    private var isFullScreen: Bool { window.styleMask.contains(.fullScreen) }
    private var seekStep: Double { Double(player()?.settings?.seekStepSecs ?? 5) }
    private var volumeStep: Double { Double(player()?.settings?.volumeStep ?? 5) }

    // MARK: Keyboard

    /// Returns whether the key was ours. Text being edited keeps its keys.
    func keyDown(_ event: NSEvent) -> Bool {
        if window.firstResponder is NSText { return false }
        guard let action = KeyMap.action(
            keyCode: event.keyCode, characters: event.charactersIgnoringModifiers, modifiers: event.modifierFlags,
            scope: controls.keyScope)
        else { return false }
        if event.isARepeat && !action.repeats { return true }
        return perform(action)
    }

    /// Whether the action applied; keys that need a video (or a fullscreen window) are left alone otherwise. The
    /// phone remote runs its commands through here too.
    func perform(_ action: KeyAction) -> Bool {
        switch action {
        case .toggleFullscreen:
            window.toggleFullScreen(nil)
            return true
        case .leaveFullscreen:
            if window.isPip {
                window.leavePip()
                return true
            }
            guard isFullScreen else { return false }
            window.toggleFullScreen(nil)
            return true
        case .togglePip:
            guard controls.hasMedia, controls.profile.pip else { return false }
            controls.togglePip()
            return true
        // The sleep timer works without a file too.
        case .cycleSleepTimer:
            guard controls.profile.sleepTimer else { return false }
            controls.series.cycleSleepTimer()
            return true
        case .pasteAddress:
            onPasteAddress?()
            return true
        case .showContextMenu:
            return showContextMenuFromKeyboard()
        case .skipChapter:
            guard controls.profile.series else { return false }
            guard controls.hasMedia else { return false }
            controls.series.skipNow()
            return true
        case .markIntro:
            guard controls.profile.series else { return false }
            guard controls.hasMedia else { return false }
            controls.series.markIntro()
            return true
        default: break
        }
        guard controls.hasMedia, let player = player() else { return false }
        if action.scope == .image, !controls.isImageScope { return false }
        if action.scope == .model, !controls.isModelScope { return false }
        guard Self.profileAllows(action, controls.profile) else { return false }
        // A picture shown as a 360 view keeps the keys of a picture; the ones that would zoom or fit it act on the view.
        if controls.look.is360, let instead = action.viewInstead {
            switch instead {
            case .zoom(let steps): controls.look.zoom(notches: Double(steps))
            case .reset: controls.look.resetView()
            }
            return true
        }
        // The look keys turn a 3D model, by the same key step as a 360 view.
        if case .look(let yaw, let pitch) = action, controls.isModelScope {
            controls.orbitModel(yaw: yaw, pitch: pitch)
            return true
        }
        if action.needs360 {
            guard controls.look.is360 else { return false }
            switch action {
            case .look(let yaw, let pitch): controls.look.lookStep(yaw: yaw, pitch: pitch)
            case .zoomView(let steps): controls.look.zoom(notches: Double(steps))
            default: controls.look.resetView()
            }
            return true
        }
        switch action {
        case .togglePause: player.togglePause()
        case .seekStep(let direction): seek(Double(direction) * seekStep)
        case .seekSeconds(let seconds): seek(seconds)
        case .frameOrMinute(let forward):
            if controls.state.paused, controls.profile.frameStep, !controls.cast.isActive {
                player.frameStep(forward: forward)
                controls.osd(forward ? Strings.frameForward : Strings.frameBack)
            } else {
                seek(forward ? 60 : -60)
            }
        case .volumeStep(let direction): stepVolume(by: direction)
        case .toggleMute:
            if controls.passthroughBlocksMute() || !controls.cast.commandsWork { break }
            let muted = !controls.state.muted
            player.setMuted(muted)
            controls.osd(muted ? Strings.muted : Strings.unmuted)
        case .cycleSubtitles: cycleSubtitles(player)
        case .toggleSubtitles: controls.toggleSubtitles()
        case .seekPercent(let tenth): seekPercent(tenth, player)
        case .frameStep(let forward):
            // Only while paused, and never on a file without frame stepping or on a TV.
            guard controls.state.paused, controls.profile.frameStep, !controls.cast.isActive else { break }
            player.frameStep(forward: forward)
            controls.osd(forward ? Strings.frameForward : Strings.frameBack)
        case .speedStep(let direction):
            // The TV has no speed.
            guard !controls.cast.isActive else { break }
            let speed = Self.steppedSpeed(from: controls.state.speed, steps: direction)
            player.setSpeed(speed)
            controls.osd(Strings.speed(speed))
        case .cycleAudio: cycleAudio(player)
        case .subtitleDelay(let step): controls.changeDelay(audio: false, step: step)
        case .audioDelay(let step): controls.changeDelay(audio: true, step: step)
        case .toggleClearerDialogue: controls.toggleClearerDialogue()
        case .repeatAb: controls.cycleAbLoop()
        case .toggleFillScreen: controls.toggleFillScreen()
        case .nextFile: controls.stepFile(forward: true)
        case .previousFile: controls.stepFile(forward: false)
        case .toggleSlideshow: controls.toggleSlideshow()
        case .imageToggleActualSize: controls.toggleImageActualSize()
        case .imageZoom(let steps): controls.zoomImage(steps: steps)
        case .imageResetView: controls.resetImageView()
        case .modelZoom(let steps): controls.zoomModel(steps: steps)
        case .modelResetView: controls.resetModelView()
        case .toggleTurntable: controls.toggleTurntable()
        case .toggleWireframe: controls.toggleWireframe()
        case .rotateStep(let quarters): controls.rotateImage(by: quarters)
        case .showImageInfo: controls.toggleImageInfo()
        case .toggleMotion:
            // Not a picture with a clip: the key is not ours, as it was before L meant something there.
            guard controls.motionOffered else { return false }
            controls.toggleMotion()
        case .toggleFullscreen, .leaveFullscreen, .togglePip, .skipChapter, .markIntro, .cycleSleepTimer, .pasteAddress, .showContextMenu, .look, .zoomView, .resetView: break
        }
        return true
    }

    /// Whether the open file has what the action works on (a picture has no timeline, volume, speed or subtitles).
    static func profileAllows(_ action: KeyAction, _ profile: MediaProfile) -> Bool {
        switch action {
        case .togglePause: profile.playPause
        case .seekStep, .seekSeconds, .seekPercent, .frameOrMinute: profile.timeline
        case .frameStep: profile.frameStep
        case .volumeStep, .toggleMute, .cycleAudio, .audioDelay, .toggleClearerDialogue: profile.volume
        case .speedStep: profile.speed
        case .cycleSubtitles, .toggleSubtitles, .subtitleDelay: profile.subtitles
        case .repeatAb: profile.abLoop
        case .toggleFillScreen: profile.fillScreen
        default: true
        }
    }

    private func seek(_ seconds: Double) {
        guard controls.cast.commandsWork else { return }
        player()?.seekRelative(seconds)
        controls.osd(Strings.seekOffset(seconds))
    }

    /// The speed after `steps` steps of a quarter, kept between 0.25 and 4.
    static func steppedSpeed(from current: Double, steps: Int) -> Double {
        min(max(((current * 4).rounded() + Double(steps)) / 4, 0.25), 4)
    }

    /// The time a digit key jumps to: that tenth of the file.
    static func percentTarget(tenth: Int, duration: Double) -> Double { duration * Double(min(max(tenth, 0), 9)) / 10 }

    private func seekPercent(_ tenth: Int, _ player: PlayerController) {
        let duration = controls.state.duration
        guard duration > 0, controls.cast.commandsWork else { return }
        let target = Self.percentTarget(tenth: tenth, duration: duration)
        player.seek(to: target, precision: .exact)
        controls.osd(Strings.seekPercent(percent: tenth * 10, time: TimeFormat.clock(target)))
    }

    /// The volume after `steps` steps of `step` percent, kept between 0 and the limit of the target.
    static func steppedVolume(from base: Double, steps: Int, step: Double, casting: Bool = false) -> Double {
        min(max(base + Double(steps) * step, 0), volumeLimit(casting: casting))
    }

    private func stepVolume(by steps: Int) {
        if controls.passthroughVolumeNotice() || !controls.cast.commandsWork { return }
        let base = requestedVolume.flatMap { Date().timeIntervalSince($0.at) < 0.5 ? $0.value : nil } ?? controls.state.volume
        let volume = Self.steppedVolume(from: base, steps: steps, step: volumeStep, casting: controls.cast.isActive)
        requestedVolume = (volume, Date())
        player()?.setVolume(volume)
        controls.osd(Strings.volume(volume))
    }

    private func label(_ track: Track) -> String { Strings.trackLabel(title: track.title, lang: track.lang, id: track.id) }

    private func cycleSubtitles(_ player: PlayerController) {
        let tracks = controls.info?.tracks.filter { $0.kind == .subtitle } ?? []
        guard !tracks.isEmpty else { return controls.osd(Strings.noSubtitles) }
        if let current = controls.state.subtitleTrack { controls.lastSubtitleTrack = current }
        controls.lastSecondarySubtitleTrack = nil
        let id = TrackCycle.next(ids: tracks.map(\.id), current: controls.state.subtitleTrack, allowOff: true)
        player.selectSubtitle(id)
        if let id, let track = tracks.first(where: { $0.id == id }) {
            controls.osd(Strings.subtitleTrack(label(track)))
        } else {
            controls.osd(Strings.subtitlesOff)
        }
    }

    private func cycleAudio(_ player: PlayerController) {
        let tracks = controls.info?.tracks.filter { $0.kind == .audio } ?? []
        guard !tracks.isEmpty else { return controls.osd(Strings.noAudioTracks) }
        guard let id = TrackCycle.next(ids: tracks.map(\.id), current: controls.state.audioTrack, allowOff: false),
            let track = tracks.first(where: { $0.id == id })
        else { return }
        player.selectAudio(id)
        controls.osd(Strings.audioTrack(label(track)))
    }

    // MARK: Mouse

    /// A click on the video pauses once the double-click interval has passed without a second click; a
    /// double click is fullscreen; a press that moves drags the window (not in fullscreen).
    func mouseDown(_ event: NSEvent) {
        // Control-click is the right click of a one-button mouse or a trackpad.
        if event.modifierFlags.contains(.control) {
            showContextMenu(event)
            return
        }
        pressEvent = event
        dragged = false
        controls.look.cancelMotion()
        if event.clickCount == 2 {
            cancelPendingPause()
            window.toggleFullScreen(nil)
        }
    }

    func rightMouseDown(_ event: NSEvent) { showContextMenu(event) }

    /// The menu of the video. Not while a 360 drag is looking around, which a stray click must not interrupt.
    private func showContextMenu(_ event: NSEvent) {
        guard !controls.look.isDragging, let menu = contextMenu?(), let view = window.contentView else { return }
        controls.look.cancelMotion()
        NSMenu.popUpContextMenu(menu, with: event, for: view)
    }

    /// ⇧F10, the Menu key, ⌃↩: the menu of the video opens by the control the keyboard is on, else in the middle of
    /// the video, with nothing chosen: the arrows move into it. Not while a sheet is up or a 360 drag is looking around.
    /// Text being edited never gets here (`keyDown`), and a menu that is open keeps its own keys.
    func showContextMenuFromKeyboard() -> Bool {
        guard window.attachedSheet == nil, !controls.look.isDragging, !controls.menuOpen, let view = window.contentView,
            let menu = contextMenu?()
        else { return false }
        controls.look.cancelMotion()
        // As on Windows, the menu takes the place of the gear.
        controls.closeGear()
        presentMenu(menu, Self.menuSpot(in: view, focus: controls.keyboardFocusView), view)
        return true
    }

    /// The point a keyboard menu opens at: the bottom left of the focused control (its top left when the view is not
    /// flipped), else the middle of the view, as on Windows.
    static func menuSpot(in view: NSView, focus: NSView?) -> NSPoint {
        guard let focus, focus.window === view.window else { return NSPoint(x: view.bounds.midX, y: view.bounds.midY) }
        let frame = view.convert(focus.bounds, from: focus)
        return NSPoint(x: frame.minX, y: view.isFlipped ? frame.maxY : frame.minY)
    }

    func mouseDragged(_ event: NSEvent) {
        // On a 3D model the drag turns or moves the model (also in fullscreen), and never the window.
        if modelDrag != nil {
            stepModelDrag(to: event.locationInWindow)
            return
        }
        // On 360 video the drag looks around (also in fullscreen) instead of moving the window.
        if panLast != nil {
            panPicture(to: event.locationInWindow)
            return
        }
        if controls.look.isDragging {
            controls.look.dragMoved(to: event.locationInWindow)
            return
        }
        guard let press = pressEvent, !dragged, press.clickCount == 1,
            DragRule.isDrag(from: press.locationInWindow, to: event.locationInWindow)
        else { return }
        if controls.isModelScope {
            // The left button turns the model, Shift with it (or the middle button) moves it; any other button is not ours.
            guard let kind = ModelRules.drag(button: press.buttonNumber, shift: press.modifierFlags.contains(.shift)) else { return }
            dragged = true
            cancelPendingPause()
            controls.beginModelDrag()
            modelDrag = (kind, press.locationInWindow)
            stepModelDrag(to: event.locationInWindow)
            return
        }
        if controls.hasMedia, controls.look.is360 {
            dragged = true
            cancelPendingPause()
            controls.look.beginDrag(from: press.locationInWindow)
            controls.look.dragMoved(to: event.locationInWindow)
            return
        }
        // An enlarged picture is moved inside the window; a picture that fits moves the window like any video.
        if controls.imageViewState?.pannable == true {
            dragged = true
            cancelPendingPause()
            beginPan(from: press.locationInWindow)
            panPicture(to: event.locationInWindow)
            return
        }
        guard !isFullScreen else { return }
        dragged = true
        cancelPendingPause()
        window.performDrag(with: press)
    }

    /// The middle button: a drag moves a 3D model; on anything else the button does nothing.
    func otherMouseDown(_ event: NSEvent) {
        guard event.buttonNumber == 2, controls.isModelScope else { return }
        pressEvent = event
        dragged = false
    }

    func otherMouseDragged(_ event: NSEvent) {
        guard event.buttonNumber == 2, controls.isModelScope else { return }
        mouseDragged(event)
    }

    func otherMouseUp(_ event: NSEvent) {
        guard event.buttonNumber == 2, controls.isModelScope || modelDrag != nil else { return }
        mouseUp(event)
    }

    // MARK: 3D models

    /// Turns or moves the model by what the pointer has moved since the last step.
    private func stepModelDrag(to location: NSPoint) {
        guard let drag = modelDrag else { return }
        modelDrag = (drag.kind, location)
        // `locationInWindow` has its y axis pointing up whatever the view does.
        let move = ImageRules.physicalDelta(
            CGSize(width: location.x - drag.last.x, height: location.y - drag.last.y),
            flipped: false, backingScale: window.backingScaleFactor)
        controls.dragModel(drag.kind, dx: move.dx, dy: move.dy)
    }

    /// The wheel or a smooth scroll over a model zooms towards the pointer (with Shift it moves the model). Momentum after
    /// the fingers lift is ignored.
    private func scrollModel(_ event: NSEvent, up: CGFloat) {
        guard event.momentumPhase.isEmpty,
            let result = ModelRules.scroll(
                up: up, deltaX: event.scrollingDeltaX, deltaY: event.scrollingDeltaY, precise: event.hasPreciseScrollingDeltas,
                shift: event.modifierFlags.contains(.shift), backingScale: window.backingScaleFactor)
        else { return }
        switch result {
        case .zoom(let steps):
            guard let point = imagePoint(event.locationInWindow) else { return }
            controls.zoomModel(steps: steps, at: (point.x, point.y))
        case .pan(let dx, let dy):
            controls.dragModel(.pan, dx: dx, dy: dy)
        }
    }

    // MARK: Pictures

    /// A point of the window (`locationInWindow`) as the core wants it: physical pixels from the top left of the video.
    private func imagePoint(_ location: NSPoint) -> ImagePoint? {
        guard let view = window.contentView else { return nil }
        return ImageRules.physicalPoint(
            view.convert(location, from: nil), height: view.bounds.height, flipped: view.isFlipped,
            backingScale: window.backingScaleFactor)
    }

    private func beginPan(from location: NSPoint) {
        panLast = location
        NSCursor.closedHand.push()
    }

    /// Moves the picture by what the pointer has moved since the last step.
    private func panPicture(to location: NSPoint) {
        guard let last = panLast else { return }
        panLast = location
        // `locationInWindow` has its y axis pointing up whatever the view does.
        let move = ImageRules.physicalDelta(
            CGSize(width: location.x - last.x, height: location.y - last.y),
            flipped: false, backingScale: window.backingScaleFactor)
        controls.panImage(dx: move.dx, dy: move.dy)
    }

    /// Ends a pan; false when none was going.
    private func endPan() -> Bool {
        guard panLast != nil else { return false }
        panLast = nil
        NSCursor.pop()
        return true
    }

    /// The wheel or a smooth scroll over a picture zooms around the pointer: a notch is one step, a smooth scroll in
    /// proportion to how far it goes. Momentum after the fingers lift is ignored.
    private func scrollImage(_ event: NSEvent, up: CGFloat) {
        guard up != 0, event.momentumPhase.isEmpty else { return }
        let factor = event.hasPreciseScrollingDeltas
            ? ImageRules.wheelFactor(points: up) : imageWheelZoomFactor(notches: up > 0 ? 1 : -1)
        controls.zoomImage(by: factor, at: imagePoint(event.locationInWindow))
    }

    func mouseUp(_ event: NSEvent) {
        defer { pressEvent = nil }
        if let drag = modelDrag {
            modelDrag = nil
            controls.endModelDrag(drag.kind)
            return
        }
        if endPan() { return }
        if controls.look.endDrag(coast: true) { return }
        // A click on a file without click-to-pause pauses nothing.
        guard !dragged, pressEvent?.clickCount == 1, event.clickCount == 1, controls.hasMedia, controls.profile.clickToPause else { return }
        let work = DispatchWorkItem { [weak self] in
            self?.pendingPause = nil
            self?.player()?.togglePause()
        }
        pendingPause = work
        DispatchQueue.main.asyncAfter(deadline: .now() + NSEvent.doubleClickInterval, execute: work)
    }

    private func cancelPendingPause() {
        pendingPause?.cancel()
        pendingPause = nil
    }

    // MARK: Scrolling

    /// Wheel: one volume step (zoom step on a 360 video) per notch. Trackpad: vertical changes the volume or zooms, horizontal seeks in
    /// proportion to the distance (keyframes while the fingers move, an exact seek when they lift).
    func scrollWheel(_ event: NSEvent) {
        guard controls.hasMedia else { return }
        let inverted = event.isDirectionInvertedFromDevice
        let up = inverted ? -event.scrollingDeltaY : event.scrollingDeltaY
        let forward = inverted ? event.scrollingDeltaX : -event.scrollingDeltaX
        // On a 360 video the scroll zooms (⌘ also over the volume controls); otherwise it is the volume.
        let target = WheelTarget.of(
            is360: controls.look.is360,
            command: event.modifierFlags.contains(.command),
            overVolumeControl: isOverVolumeControl(event), isImage: controls.isImageScope, isModel: controls.isModelScope)
        if target == .modelZoom {
            scrollModel(event, up: up)
            return
        }
        if target == .imageZoom {
            scrollImage(event, up: up)
            return
        }
        guard event.hasPreciseScrollingDeltas else {
            if up != 0 { applyWheel(target, steps: up > 0 ? 1 : -1) }
            return
        }
        guard event.momentumPhase.isEmpty else { return }
        if event.phase.contains(.began) || event.phase.contains(.mayBegin) { finishScroll(); scroll.reset() }
        let steps = scroll.add(forward: forward, up: up)
        if steps != 0 { applyWheel(target, steps: steps) }
        if scroll.axis == .horizontal { seekWithScroll() }
        if event.phase.contains(.ended) || event.phase.contains(.cancelled) {
            finishScroll()
        } else {
            // Devices that send no phases: the gesture ends when the events stop.
            scrollEnd?.cancel()
            let work = DispatchWorkItem { [weak self] in self?.finishScroll() }
            scrollEnd = work
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3, execute: work)
        }
    }

    /// `steps` notches (positive: up) of the wheel for the zoom or the volume.
    private func applyWheel(_ target: WheelTarget, steps: Int) {
        switch target {
        case .zoom: controls.look.zoom(notches: Double(steps))
        case .volume: stepVolume(by: steps)
        case .imageZoom, .modelZoom: break
        }
    }

    /// True when the pointer of a scroll event is on the speaker button or the volume slider.
    private func isOverVolumeControl(_ event: NSEvent) -> Bool {
        let bar = controls.bar
        guard !bar.isHidden, bar.alphaValue > 0 else { return false }
        let point = bar.convert(event.locationInWindow, from: nil)
        return bar.mute.frame.contains(point) || bar.volume.frame.contains(point)
    }

    private func seekWithScroll() {
        let duration = controls.state.duration
        guard duration > 0, controls.cast.commandsWork, let player = player() else { return }
        let start = scrollStart ?? controls.state.position
        scrollStart = start
        let target = scroll.seekTarget(from: start, duration: duration)
        player.seek(to: target, precision: .keyframes)
        controls.osd(Strings.seekOffset(target - start))
    }

    /// The fingers lifted: land exactly where the scroll ended.
    private func finishScroll() {
        scrollEnd?.cancel()
        scrollEnd = nil
        defer {
            scrollStart = nil
            scroll.reset()
        }
        let duration = controls.state.duration
        guard scroll.axis == .horizontal, let start = scrollStart, duration > 0 else { return }
        player()?.seek(to: scroll.seekTarget(from: start, duration: duration), precision: .exact)
    }

    // MARK: Pinch

    func magnify(_ event: NSEvent) {
        // On a 3D model the pinch zooms towards the pointer.
        if controls.isModelScope {
            if let point = imagePoint(event.locationInWindow) {
                controls.zoomModel(factor: 1 + Double(event.magnification), at: (point.x, point.y))
            }
            return
        }
        // On a flat picture the pinch zooms around the pointer.
        if controls.isFlatPicture {
            controls.zoomImage(by: 1 + Double(event.magnification), at: imagePoint(event.locationInWindow))
            return
        }
        // On a 360 video or picture the pinch zooms; fullscreen stays on the button, ⌃⌘F and the menu.
        if controls.hasMedia, controls.look.is360 {
            controls.look.zoom(factor: 1 + Double(event.magnification))
            return
        }
        if event.phase.contains(.began) { pinch.reset() }
        guard let result = pinch.add(event.magnification) else { return }
        switch result {
        case .enterFullscreen: if !isFullScreen { window.toggleFullScreen(nil) }
        case .leaveFullscreen: if isFullScreen { window.toggleFullScreen(nil) }
        }
    }
}
