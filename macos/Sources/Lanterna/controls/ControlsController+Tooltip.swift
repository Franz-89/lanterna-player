import AppKit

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

    /// The facts the tooltips depend on, from the player (or the TV).
    private var tooltipContext: BarTooltips.Context {
        BarTooltips.Context(
            paused: state.paused, ended: state.eofReached && !cast.isActive, muted: state.muted,
            hasSubtitles: info?.tracks.contains { $0.kind == .subtitle } ?? false,
            fullscreen: window.styleMask.contains(.fullScreen), showRemaining: showRemaining,
            zoomed: imageZoomed, slideshowOn: state.slideshow, motionOn: state.motion)
    }

    private func tooltipKind(of control: NSView) -> BarTooltips.Kind? {
        switch control {
        case bar.previous: .previous
        case bar.playPause: .playPause
        case bar.next: .next
        case bar.mute: .mute
        case bar.subtitles: .subtitles
        case bar.settings: .settings
        case bar.pip: .pip
        case bar.cast: .cast
        case bar.fullscreen: .fullscreen
        case bar.elapsed, bar.total: (control as? HoverControl)?.isClickable == true ? .time : nil
        case bar.restore: .restore
        case bar.close: .close
        case bar.zoom: .zoom
        case bar.rotate: .rotate
        case bar.slideshow: .slideshow
        case bar.motion: .motion
        case bar.info: .info
        case bar.resetView: .resetView
        case bar.turntable: .turntable
        case bar.wireframe: .wireframe
        default: nil
        }
    }

    private var tooltipAllowed: Bool {
        view.isShown && hasMedia && (window.isKeyWindow || window.isPip) && !menuOpen && !settingsOpen && !gearOpen
            && !bar.volume.isDragging && !bar.seek.isDragging
    }

    private func showBarTooltip() {
        tooltipTimer = nil
        guard let control = tooltipTarget, tooltipAllowed, let kind = tooltipKind(of: control) else { return }
        let text = BarTooltips.text(kind, tooltipContext)
        let center = view.convert(CGPoint(x: control.bounds.midX, y: 0), from: control).x
        view.tooltip.show(
            text: text, withThumb: false, aspect: 16.0 / 9.0, anchorX: center, barTop: view.barFrame().minY,
            containerWidth: view.contentWidth)
        tooltipShown = true
    }

    /// The state behind a shown tooltip changed (pause, volume, subtitles): it says the new thing.
    func refreshBarTooltip() {
        guard tooltipShown else { return }
        guard tooltipAllowed, let control = tooltipTarget, tooltipKind(of: control) != nil else { return hideBarTooltip() }
        showBarTooltip()
    }
}
