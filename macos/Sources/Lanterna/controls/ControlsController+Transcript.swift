import AppKit
import LanternaCore

extension ControlsController {
    // MARK: The panel under the compact player

    /// The bar button and the menu entry: opens or closes the transcript.
    func toggleAudioPanel() { window.setAudioPanel(open: window.audioPanel == nil) }

    func closeAudioPanel() { window.setAudioPanel(open: false) }

    /// The window opened or closed the panel.
    func audioPanelChanged() {
        let open = window.audioPanel != nil
        view.setAudioPanel(open: open)
        transcript.setOpen(open)
        syncBar()
        reschedule()
    }

    /// Tab left the panel: the first stop of the bar, or its last going `backwards`. False when it has none.
    func focusBarEnd(backwards: Bool) -> Bool {
        guard hasMedia, view.isShown else { return false }
        let order = bar.focusOrder() + view.visiblePrompts
        guard let end = backwards ? order.last : order.first else { return false }
        setBarFocus(end)
        return true
    }

    /// The keys and the presses the panel cares about before the rest of the window sees them: true when the event
    /// was the panel's.
    func handleTranscript(_ event: NSEvent) -> Bool {
        guard window.audioPanel != nil else { return false }
        switch event.type {
        case .keyDown: return transcript.handleKey(event)
        case .leftMouseDown, .rightMouseDown:
            // A press elsewhere takes the keyboard away from the panel.
            let panel = view.transcript
            if !panel.bounds.contains(panel.convert(event.locationInWindow, from: nil)) { transcript.blur() }
            return false
        default: return false
        }
    }

    /// While casting the position is the TV's: the current line follows it.
    func followCastInTranscript() {
        guard cast.isActive, let session = cast.session else { return }
        speech.core?.transcriptPosition(position: session.position)
    }
}
