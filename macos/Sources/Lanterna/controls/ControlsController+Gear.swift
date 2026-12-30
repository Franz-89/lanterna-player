import AppKit
import LanternaCore

extension ControlsController {
    // MARK: Gear panel

    var gearOpen: Bool { gear?.isOpen ?? false }

    /// The gear button (a click, or Space and Return on it): opens the panel, or closes it when it is open. It needs
    /// a file with a picture-in-picture-free window, and only for a file whose profile offers it (`gear`).
    /// A panel that is open (settings, statistics, information) gives its place to it. `page` is the one it opens on.
    func toggleGear(page: GearPage = .root, byKeyboard: Bool = false) {
        guard hasMedia, profile.gear, !window.isPip else { return }
        if leaveEditor(for: { [weak self] in self?.toggleGear(page: page, byKeyboard: byKeyboard) }) { return }
        // The gear of a model lists its layers: a file with none has nothing to show.
        if isModelScope, modelState?.available.isEmpty ?? true { return }
        settingsPanel?.close()
        if gear == nil { gear = makeGear() }
        gear?.toggle(page: page, byKeyboard: byKeyboard)
    }

    func closeGear() { gear?.close() }

    /// The bar moved (a panel slides in or out): the open gear keeps its place above it.
    func gearFollowsBar() {
        if gearOpen { gear?.windowResized() }
    }

    /// Something else takes over (a file or dialog opens, a menu shows, a panel opens, the window goes compact): the
    /// gear closes, the keyboard leaves the bar and the tooltip goes.
    func dismissTransient() {
        closeGear()
        clearBarFocus()
        hideBarTooltip()
    }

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
                if keyboard, hasMedia, profile.gear, !window.isPip { setBarFocus(bar.settings) }
            }
            series.overlayChanged()
            transcript.coverChanged()
            syncBar()
            reschedule()
        }
        return created
    }
}
