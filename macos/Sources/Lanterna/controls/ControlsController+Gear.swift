import AppKit

extension ControlsController {
    // MARK: Gear panel

    var gearOpen: Bool { gear?.isOpen ?? false }

    /// The gear button (a click, or Space and Return on it): opens the panel, or closes it when it is open. It needs
    /// a file with a picture-in-picture-free window, and it is not offered for audio files.
    func toggleGear(byKeyboard: Bool = false) {
        guard hasMedia, !window.isPip, !isAudio, !settingsOpen else { return }
        if gear == nil { gear = makeGear() }
        gear?.toggle(byKeyboard: byKeyboard)
    }

    func closeGear() { gear?.close() }

    /// The player's state or the track list changed: the open panel lists the new state.
    func refreshGear(force: Bool = false) { gear?.refresh(force: force) }

    private func makeGear() -> GearController {
        let created = GearController(
            window: window, source: { [weak self] in self?.gearSource }, barFrame: { [weak self] in self?.view.barFrame() ?? .zero },
            loadID: { [weak self] in self?.loadID })
        created.onOpenChanged = { [weak self] open, keyboard in
            guard let self else { return }
            if open {
                clearBarFocus()
                hideBarTooltip()
                showControls()
            } else {
                lastActivity = Date()
                // The keyboard goes back to the gear button when it opened the panel.
                if keyboard, hasMedia, !window.isPip, !isAudio { setBarFocus(bar.settings) }
            }
            syncBar()
            reschedule()
        }
        return created
    }
}
