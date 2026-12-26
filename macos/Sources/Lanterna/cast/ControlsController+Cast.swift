import AppKit
import LanternaCore

extension ControlsController {
    // MARK: TV casting

    /// The player the cast commands and the resume go through.
    var castPlayer: PlayerController? { player }
    /// The title the TV shows: the file's title, and for audio the artist too.
    var castTitle: String { view.videoArea.title.isEmpty ? SourceName.display(info?.path ?? "") : view.videoArea.title }
    var castQuality: CastQuality { player?.settings?.castQuality ?? .auto }
    /// Lanterna may look for TVs without being asked; not before the settings are known.
    var castAutoSearch: Bool { player?.settings?.castAutoSearch ?? false }
    var rememberedTvs: [KnownTv] { player?.settings?.castKnownTvs ?? [] }

    /// A search finished: the list of remembered TVs goes into the settings, once, when it changed.
    func rememberTvs(_ tvs: [KnownTv]) {
        guard var settings = player?.settings, settings.castKnownTvs != tvs else { return }
        settings.castKnownTvs = tvs
        player?.updateSettings(settings)
    }

    /// The list of TVs or the cast mode changed: the bar and the status line are redrawn.
    func castChanged() {
        speech.castChanged(active: cast.isActive)
        // Repeat A-B is off while casting and cannot be cleared then: the loop ends when the cast starts.
        if cast.isActive, abLoop != .off, let path = info?.path {
            abLoop = .off
            player?.setAbLoop(path: path, range: nil) {}
        }
        series.overlayChanged()
        syncBar()
        reschedule()
    }

    func showControlsForCast() { showControls() }

    func showCastMenu(from anchor: NSView) {
        dismissTransient()
        menuOpen = true
        reschedule()
        cast.showMenu(from: anchor)
        menuOpen = false
        activity()
    }
}
