import AppKit
import LanternaCore

extension ControlsController {
    // MARK: Showing and hiding

    func handle(_ event: NSEvent) -> NSEvent? {
        guard event.window === window else { return event }
        // While the settings panel is open it takes its keys, and a click outside it only closes it.
        if let panel = settingsPanel, panel.isOpen {
            switch event.type {
            case .keyDown where panel.handleKey(event): return nil
            case .leftMouseDown, .rightMouseDown: if panel.handleOutsideClick(event) { return nil }
            default: break
            }
        }
        if event.type == .keyDown {
            // Space toggles pause (the other shortcuts come with the keyboard step).
            if event.keyCode == 49, event.modifierFlags.intersection([.command, .control, .option]).isEmpty, !event.isARepeat {
                player?.togglePause()
                activity()
                return nil
            }
        }
        activity()
        return event
    }

    /// The user did something: show the controls and start the countdown again.
    func activity() {
        lastActivity = Date()
        showControls()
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
        view.setShown(false)
        subtitleLift.setShown(false)
        fadeTrafficLights(to: 0)
        if pointerInsideWindow { NSCursor.setHiddenUntilMouseMoves(true) }
    }

    private var pointerInsideWindow: Bool {
        guard let content = window.contentView else { return false }
        return content.bounds.contains(content.convert(window.mouseLocationOutsideOfEventStream, from: nil))
    }

    private func situation() -> AutoHide.Situation {
        let pointer = view.convert(window.mouseLocationOutsideOfEventStream, from: nil)
        return AutoHide.Situation(
            controlsVisible: view.isShown, hasMedia: hasMedia, paused: state.paused, endOfFile: state.eofReached,
            settingsOpen: settingsOpen, menuOpen: menuOpen, pointerOnControls: pointerInsideWindow && (window.isPip || view.isOverBar(pointer) || view.isOverCompass(pointer)),
            assistiveTechnology: NSWorkspace.shared.isVoiceOverEnabled,
            dragging: bar.seek.isDragging || bar.volume.isDragging || bar.isVolumeOpen, audio: isAudio,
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
