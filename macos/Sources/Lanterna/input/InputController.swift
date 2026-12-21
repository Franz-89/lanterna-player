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
            keyCode: event.keyCode, characters: event.charactersIgnoringModifiers, modifiers: event.modifierFlags)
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
            guard controls.hasMedia, !controls.isAudio else { return false }
            controls.togglePip()
            return true
        // The sleep timer works without a file too.
        case .cycleSleepTimer:
            controls.series.cycleSleepTimer()
            return true
        case .pasteAddress:
            onPasteAddress?()
            return true
        case .showContextMenu:
            return showContextMenuFromKeyboard()
        case .skipChapter:
            guard controls.hasMedia else { return false }
            controls.series.skipNow()
            return true
        case .markIntro:
            guard controls.hasMedia else { return false }
            controls.series.markIntro()
            return true
        default: break
        }
        guard controls.hasMedia, let player = player() else { return false }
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
            // Audio has no frames: a minute either way, paused or not (as on Windows).
            if controls.state.paused, !controls.isAudio, !controls.cast.isActive {
                player.frameStep(forward: forward)
                controls.osd(forward ? Strings.frameForward : Strings.frameBack)
            } else {
                seek(forward ? 60 : -60)
            }
        case .volumeStep(let direction): stepVolume(by: direction)
        case .toggleMute:
            if controls.passthroughBlocksMute() { break }
            let muted = !controls.state.muted
            player.setMuted(muted)
            controls.osd(muted ? Strings.muted : Strings.unmuted)
        case .cycleSubtitles: cycleSubtitles(player)
        case .toggleSubtitles: controls.toggleSubtitles()
        case .seekPercent(let tenth): seekPercent(tenth, player)
        case .frameStep(let forward):
            // Only while paused, and never on audio or a TV, which have no frames.
            guard controls.state.paused, !controls.isAudio, !controls.cast.isActive else { break }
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
        case .toggleFullscreen, .leaveFullscreen, .togglePip, .skipChapter, .markIntro, .cycleSleepTimer, .pasteAddress, .showContextMenu, .look, .zoomView, .resetView: break
        }
        return true
    }

    private func seek(_ seconds: Double) {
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
        guard duration > 0 else { return }
        let target = Self.percentTarget(tenth: tenth, duration: duration)
        player.seek(to: target, precision: .exact)
        controls.osd(Strings.seekPercent(percent: tenth * 10, time: TimeFormat.clock(target)))
    }

    /// Highest volume the keys reach, the same on every platform (the saved setting allows it too).
    static let maxVolume = 130.0

    /// The volume after `steps` steps of `step` percent, kept between 0 and `maxVolume`.
    static func steppedVolume(from base: Double, steps: Int, step: Double, casting: Bool = false) -> Double {
        min(max(base + Double(steps) * step, 0), casting ? 100 : maxVolume)
    }

    private func stepVolume(by steps: Int) {
        if controls.passthroughVolumeNotice() { return }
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
        // On 360 video the drag looks around (also in fullscreen) instead of moving the window.
        if controls.look.isDragging {
            controls.look.dragMoved(to: event.locationInWindow)
            return
        }
        guard let press = pressEvent, !dragged, press.clickCount == 1,
            DragRule.isDrag(from: press.locationInWindow, to: event.locationInWindow)
        else { return }
        if controls.hasMedia, controls.look.is360 {
            dragged = true
            cancelPendingPause()
            controls.look.beginDrag(from: press.locationInWindow)
            controls.look.dragMoved(to: event.locationInWindow)
            return
        }
        guard !isFullScreen else { return }
        dragged = true
        cancelPendingPause()
        window.performDrag(with: press)
    }

    func mouseUp(_ event: NSEvent) {
        defer { pressEvent = nil }
        if controls.look.endDrag(coast: true) { return }
        // A click on the audio window pauses nothing: the cover and text are not a picture.
        guard !dragged, pressEvent?.clickCount == 1, event.clickCount == 1, controls.hasMedia, !controls.isAudio else { return }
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
            overVolumeControl: isOverVolumeControl(event))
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
        guard duration > 0, let player = player() else { return }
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
        // On 360 video the pinch zooms; fullscreen stays on the button, ⌃⌘F and the menu.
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
