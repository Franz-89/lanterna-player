import AppKit
import LanternaCore

extension ControlsController {
    // MARK: Showing and hiding

    func handle(_ event: NSEvent) -> NSEvent? {
        guard event.window === window else { return event }
        if let editor = createdPhotoEdit, editor.isOpen {
            switch event.type {
            case .keyDown where editor.handleKey(event):
                activity()
                return nil
            case .mouseMoved: editor.syncCursor()
            default: break
            }
        }
        // While a panel is open it takes its keys, and a click outside it only closes it.
        if let gear, gear.isOpen {
            switch event.type {
            case .keyDown where gear.handleKey(event): return nil
            case .leftMouseDown, .rightMouseDown: if closingSpends(event, gear.handleOutsideClick, open: { gear.isOpen }) { return nil }
            default: break
            }
        }
        if let panel = settingsPanel, panel.isOpen {
            switch event.type {
            case .keyDown where panel.handleKey(event): return nil
            case .leftMouseDown, .rightMouseDown: if closingSpends(event, panel.handleOutsideClick, open: { panel.isOpen }) { return nil }
            default: break
            }
        }
        // A press takes the keyboard off the bar, which would otherwise stay up for as long as it has the focus.
        if event.type == .leftMouseDown || event.type == .rightMouseDown { clearBarFocus() }
        if event.type == .leftMouseDown { barPressed() }
        // The countdown of the next episode takes Esc and Return before the transcript panel.
        if event.type == .keyDown, hasMedia, series.handleKey(event) { return nil }
        if handleTranscript(event) {
            activity()
            return nil
        }
        if event.type == .keyDown, handleBarKey(event) { return nil }
        activity()
        return event
    }

    /// A press while a panel is open: whether closing the panel is all it does.
    private func closingSpends(_ event: NSEvent, _ close: (NSEvent) -> Bool, open: () -> Bool) -> Bool {
        let spent = close(event)
        guard !open() else { return spent }
        // A Control-click goes on to open the menu, except over a control, which it would press instead.
        let pressesAControl = event.type == .leftMouseDown && event.modifierFlags.contains(.control) && isOnControl(event)
        guard spent || pressesAControl else { return false }
        // The gear gives the keyboard back to its button: the mouse closed it, so the focus goes.
        clearBarFocus()
        if window.audioPanel != nil { transcript.blur() }
        reschedule()
        return true
    }

    private func isOnControl(_ event: NSEvent) -> Bool {
        let point = view.convert(event.locationInWindow, from: nil)
        return view.isShown && (view.isOverBar(point) || view.isOverCompass(point))
            || view.visiblePrompts.contains { $0.frame.contains(point) }
    }

    /// Keys that move or use the keyboard focus over the bar: Tab and Shift+Tab move, Space and Return press the
    /// focused control, Esc lets go of it, and the arrows step the volume while it is on the speaker or the slider.
    /// Space is play/pause and Return full screen while nothing is focused.
    private func handleBarKey(_ event: NSEvent) -> Bool {
        guard !settingsOpen, !gearOpen, !menuOpen, event.modifierFlags.intersection([.command, .control, .option]).isEmpty,
            !(window.firstResponder is NSText)
        else { return false }
        let shift = event.modifierFlags.contains(.shift)
        switch event.keyCode {
        case 48:
            // Tab goes on to the system when the bar has nothing to focus, and always with Full Keyboard Access on.
            guard hasMedia, view.isShown || hasKeyboardFocus || !view.visiblePrompts.isEmpty, !NSApp.isFullKeyboardAccessEnabled,
                !bar.focusOrder().isEmpty || !view.visiblePrompts.isEmpty
            else { return false }
            if event.isARepeat { return true }
            activity()
            moveBarFocus(backwards: shift)
            return true
        case 49, KeyMap.returnKey, KeyMap.keypadEnter:
            if hasKeyboardFocus {
                activity()
                if !event.isARepeat { activateBarFocus() }
                return true
            }
            guard event.keyCode == 49 else { return false }
            // Space toggles pause (the slideshow on a picture, the turntable on a model; a still has nothing to pause).
            if event.isARepeat { return true }
            if isImageScope {
                toggleSlideshow()
            } else if isModelScope {
                toggleTurntable()
            } else if profile.playPause {
                player?.togglePause()
            }
            activity()
            return true
        case KeyMap.escape:
            guard hasKeyboardFocus, !window.isPip else { return false }
            clearBarFocus()
            activity()
            return true
        default:
            let maximum = volumeLimit(casting: cast.isActive)
            guard let change = Self.volumeFocusKey(
                on: bar.focused, bar: bar, event: event, current: state.volume, maximum: maximum, step: player?.settings?.volumeStep ?? 5)
            else { return false }
            activity()
            setVolume(change.volume / volumeRange, raising: change.unmute)
            return true
        }
    }

    /// The user did something: show the controls and start the countdown again.
    func activity() {
        lastActivity = Date()
        showControls()
        // A check already armed looks at `lastActivity` when it fires and waits again for what is left, so the pointer
        // moving 60 times a second does not need a new timer and a new look at the system state each time.
        if view.isShown, idleTimer?.isValid == true { return }
        reschedule()
    }

    func showControls() {
        guard hasMedia, !view.isShown else { return }
        view.setShown(true)
        subtitleLift.setShown(true)
        fadeTrafficLights(to: 1)
    }

    private func hideControls() {
        guard view.isShown else { return }
        clearBarFocus()
        hideBarTooltip()
        view.setShown(false)
        subtitleLift.setShown(false)
        fadeTrafficLights(to: 0)
        if pointerInsideWindow { NSCursor.setHiddenUntilMouseMoves(true) }
    }

    private var pointerInsideWindow: Bool {
        guard let content = window.contentView else { return false }
        return content.bounds.contains(content.convert(window.mouseLocationOutsideOfEventStream, from: nil))
    }

    func situation() -> AutoHide.Situation {
        let pointer = view.convert(window.mouseLocationOutsideOfEventStream, from: nil)
        return AutoHide.Situation(
            controlsVisible: view.isShown, hasMedia: hasMedia, paused: state.paused, endOfFile: state.eofReached,
            settingsOpen: settingsOpen || gearOpen, menuOpen: menuOpen, pointerOnControls: pointerInsideWindow && (window.isPip || view.isOverBar(pointer) || view.isOverCompass(pointer)),
            assistiveTechnology: NSWorkspace.shared.isVoiceOverEnabled,
            dragging: bar.seek.isDragging || bar.volume.isDragging || bar.isVolumeOpen || hasKeyboardFocus || videoDragging
                || look.isDragging || view.compass.isPressed,
            profile: profile,
            idle: Date().timeIntervalSince(lastActivity))
    }

    /// Decides again what the controls should do and arms the one-shot timer when asked to look later.
    func reschedule() {
        idleTimer?.invalidate()
        idleTimer = nil
        switch AutoHide.decide(situation()) {
        case .stay: break
        case .hide: hideControls()
        case .check(let delay):
            let timer = Timer(timeInterval: delay, repeats: false) { [weak self] _ in self?.reschedule() }
            RunLoop.main.add(timer, forMode: .common)
            idleTimer = timer
        }
    }
}
