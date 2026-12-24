import AppKit
import LanternaCore

extension ControlsController {
    // MARK: Picture-in-Picture

    /// Starts or ends Picture-in-Picture. The settings panel closes first: there is no room for it.
    func togglePip() {
        guard (hasMedia && profile.pip) || window.isPip else { return }
        if leaveEditor(for: { [weak self] in self?.togglePip() }) { return }
        if !window.isPip {
            closeGear()
            if settingsOpen { settingsPanel?.close() }
        }
        window.togglePip()
    }

    /// The window turned compact or came back: the controls take the matching layout.
    @objc func pipChanged(_ notification: Notification) {
        dismissTransient()
        view.setPip(window.isPip)
        series.overlayChanged()
        subtitleLift.setPip(window.isPip)
        if let tracking = pipTracking {
            window.contentView?.removeTrackingArea(tracking)
            pipTracking = nil
        }
        if window.isPip, let content = window.contentView {
            let tracking = NSTrackingArea(
                rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self, userInfo: nil)
            content.addTrackingArea(tracking)
            pipTracking = tracking
        }
        updateTitleBar()
        syncBar()
        showControls()
        fadeTrafficLights(to: view.isShown ? 1 : 0)
        lastActivity = Date()
        reschedule()
    }

    @objc(mouseMoved:) func mouseMoved(with event: NSEvent) { if window.isPip { activity() } }
    @objc(mouseEntered:) func mouseEntered(with event: NSEvent) { if window.isPip { activity() } }
    /// Leaving the compact window starts the countdown to hiding the bar.
    @objc(mouseExited:) func mouseExited(with event: NSEvent) {
        guard window.isPip else { return }
        lastActivity = Date()
        reschedule()
    }
}
