import AppKit
import LanternaCore

extension ControlsController {
    // MARK: Button tooltips

    /// The pointer entered or left a bar control: its tooltip comes after `Theme.barTooltipDelay`, and goes at once
    /// when the pointer leaves.
    func barHover(_ control: NSView, inside: Bool) {
        if inside {
            tooltipTarget = control
            scheduleBarTooltip()
        } else if tooltipTarget === control {
            tooltipTarget = nil
            hideBarTooltip()
        }
    }

    private func scheduleBarTooltip() {
        tooltipTimer?.invalidate()
        tooltipTimer = nil
        guard tooltipTarget != nil else { return }
        let timer = Timer(timeInterval: Theme.barTooltipDelay, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.showBarTooltip() }
        }
        RunLoop.main.add(timer, forMode: .common)
        tooltipTimer = timer
    }

    /// A press on the bar: the tooltip goes, and comes back after the delay if the pointer stays.
    func barPressed() {
        guard tooltipTarget != nil else { return }
        hideBarTooltip()
        scheduleBarTooltip()
    }

    @objc func windowResignedKey(_ notification: Notification) { hideBarTooltip() }

    func hideBarTooltip() {
        tooltipTimer?.invalidate()
        tooltipTimer = nil
        guard tooltipShown else { return }
        tooltipShown = false
        view.tooltip.hide()
    }

    /// The tooltip of `view`; a time that a click does not switch has none.
    private func tooltipText(of view: NSView) -> String? {
        guard let control = bar.control(of: view), (view as? HoverControl)?.isClickable == true || !Self.isTime(control) else { return nil }
        Strings.handOverTexts()
        let facts = barModel.facts
        tooltipFacts = facts
        return barTooltip(control: control, facts: facts, scope: keyScope)
    }

    private static func isTime(_ control: BarControl) -> Bool { control == .elapsed || control == .total }

    /// The buttons over the video also show while the bar is hidden.
    private var tooltipAllowed: Bool {
        (view.isShown || tooltipTarget is PromptButtonView) && hasMedia && (window.isKeyWindow || window.isPip) && !menuOpen && (!settingsOpen || isEditing) && !gearOpen
            && !bar.volume.isDragging && !bar.seek.isDragging
    }

    private func showBarTooltip() {
        tooltipTimer = nil
        guard let control = tooltipTarget, tooltipAllowed else { return }
        let prompt = control as? PromptButtonView
        guard let text = prompt != nil ? prompt?.tooltipText : tooltipText(of: control) else { return }
        let center = view.convert(CGPoint(x: control.bounds.midX, y: 0), from: control).x
        // Above the bar, or above the button over the video.
        let top = prompt.map { $0.frame.minY + FocusRingView.reach } ?? view.barFrame().minY
        view.tooltip.show(
            text: text, withThumb: false, aspect: 16.0 / 9.0, anchorX: center, barTop: top,
            containerWidth: view.contentWidth)
        tooltipShown = true
    }

    /// The state behind a shown tooltip changed (pause, volume, subtitles): it says the new thing.
    func refreshBarTooltip() {
        guard tooltipShown else { return }
        guard tooltipAllowed, let control = tooltipTarget else { return hideBarTooltip() }
        guard !(control is PromptButtonView), barModel.facts != tooltipFacts else { return }
        guard tooltipText(of: control) != nil else { return hideBarTooltip() }
        showBarTooltip()
    }
}
