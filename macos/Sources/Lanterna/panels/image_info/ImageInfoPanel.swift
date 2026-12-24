import AppKit
import LanternaCore

/// The "Information" panel of a picture or a 3D model: the rows `Player.imageInfo()` reads from the file, in the
/// overlay the settings and the Statistics share. Port of `windows/src/panels/image_info.rs`. Main thread only; the
/// file is read on the command queue (`PlayerController.readImageInfo`), never from here, and the panel has no
/// timer: it reads when it opens and when another picture or model loads.
final class ImageInfoPanel {
    private unowned let controls: ControlsController
    /// Changes whenever the panel opens or closes or another picture is read: a reading that comes back for an older
    /// one is dropped.
    private var run = 0
    /// The rows on screen.
    private(set) var rows: [SettingsRow] = []
    /// What the core read last, kept to word the rows again after a language change.
    private var read: [InfoRow] = []

    init(controls: ControlsController) { self.controls = controls }

    /// The panel needs a picture or a 3D model: `info` is the profile field that says the open file has something to
    /// show.
    static func offered(hasMedia: Bool, profile: MediaProfile) -> Bool { hasMedia && profile.info }

    /// A reading is shown only for the opening of the panel and the load it was asked for, while the panel is open.
    static func accepts(askedRun: Int, run: Int, askedLoad: Int, load: Int?, isOpen: Bool) -> Bool {
        isOpen && askedRun == run && load == askedLoad
    }

    var isOpen: Bool { controls.settingsPanel?.imageInfoOpen ?? false }

    /// The key, the bar button and the menu item: opens the panel, or closes it when it is open. Nothing happens
    /// without a picture.
    func toggle() {
        if isOpen {
            controls.settingsPanel?.close()
            return
        }
        guard Self.offered(hasMedia: controls.hasMedia, profile: controls.profile), !controls.window.isPip,
            controls.player != nil
        else { return }
        if controls.leaveEditor(for: { [weak self] in self?.toggle() }) { return }
        controls.closeGear()
        start()
    }

    private func start() {
        run += 1
        rows = []
        read = []
        let overlay = controls.overlay()
        overlay.onImageInfoLeft = { [weak self] in self?.stop() }
        overlay.onImageInfoLanguageChanged = { [weak self] in self?.languageChanged() }
        overlay.openImageInfo(rows: rows)
        // Another panel may have been open: the bar's button follows the panel that shows now.
        controls.syncBar()
        request()
    }

    /// The panel closed or another panel took its place: a reading that is still on its way is dropped.
    func stop() {
        run += 1
        controls.syncBar()
    }

    /// Asks for a reading of the picture on screen.
    private func request() {
        guard isOpen, let player = controls.player, let load = controls.loadID else { return }
        let mine = run
        player.readImageInfo { [weak self] core in self?.deliver(core, run: mine, load: load) }
    }

    private func deliver(_ core: [InfoRow]?, run mine: Int, load: Int) {
        guard Self.accepts(askedRun: mine, run: run, askedLoad: load, load: controls.loadID, isOpen: isOpen),
            let core
        else { return }
        read = core
        show(ImageInfoRows.make(core))
    }

    private func show(_ new: [SettingsRow]) {
        guard new != rows else { return }
        rows = new
        controls.settingsPanel?.showImageInfo(rows: new)
    }

    /// Another file loaded: another picture or model keeps the panel open with the rows of the old one until the new
    /// ones arrive (no flash of dashes); anything that is not offered (a video, a song) closes it.
    func fileChanged() {
        guard isOpen else { return }
        if Self.offered(hasMedia: controls.hasMedia, profile: controls.profile) {
            run += 1
            request()
        } else {
            controls.settingsPanel?.close()
        }
    }

    /// The interface language changed: the labels and the title are said again in the new language.
    func languageChanged() {
        guard isOpen else { return }
        rows = ImageInfoRows.make(read)
        controls.settingsPanel?.refreshImageInfoLanguage(rows: rows)
    }
}
