import AppKit
import LanternaCore

/// The photo editor in the app: opens and closes it, gives the core's panel the input and the answers of the player,
/// and shows what it says: the panel in the settings' place and the crop frame over the picture. Everything here is on
/// the main thread; what waits for the player or the disk runs on the command queue.
final class PhotoEditController: NSObject {
    unowned let controls: ControlsController
    /// The open editor.
    private(set) var editor: PhotoEditor?
    /// What the panel showed last.
    private(set) var shown: EditorView?
    /// Number of the opening that was asked for and is not answered yet.
    private var opening: Int?
    private var openings = 0
    /// What waits for the editor to close.
    private var next: (() -> Void)?

    // The input (`PhotoEditController+Input.swift`).
    /// The pointer went down on the picture and the editor took it.
    var holdsPicture = false
    /// The pointer has a shape of the editor.
    var hasCursor = false
    var keyRun: Timer?

    // The picture (`PhotoEditController+Picture.swift`).
    var crop: CropFrameView?
    var following: Timer?
    var followUntil = Date.distantPast

    init(controls: ControlsController) {
        self.controls = controls
        super.init()
        NotificationCenter.default.addObserver(
            self, selector: #selector(scaleChanged(_:)), name: NSWindow.didChangeBackingPropertiesNotification, object: controls.window)
    }

    /// The window is on a screen with another scale: the pixels of the picture are others.
    @objc private func scaleChanged(_ notification: Notification) { windowResized() }

    var isOpen: Bool { editor != nil }

    // MARK: Opening

    /// Opens the editor, or asks it to close.
    func toggle() {
        guard let editor else { return open() }
        editor.requestClose()
        refresh()
    }

    /// Whether the open file can be edited now.
    var canOpen: Bool {
        controls.hasMedia && controls.fileProfile.edit && controls.player?.loading == false && !controls.window.isPip
            && !controls.cast.isActive
    }

    private func open() {
        guard canOpen, opening == nil, let player = controls.player else { return }
        openings += 1
        let asked = openings
        opening = asked
        player.beginPhotoEdit { [weak self] begin in self?.begun(begin, asked: asked) }
    }

    private func begun(_ begin: EditBegin, asked: Int) {
        let wanted = opening == asked
        if wanted { opening = nil }
        switch begin {
        case .refused(let failure):
            Log.error("the photo editor did not open: \(failure.details())")
            guard wanted else { return }
            Strings.handOverTexts()
            controls.osd(failure.message(), severity: .warning)
        case .begun(let edit):
            guard wanted, canOpen, start(edit) else {
                controls.player?.endPhotoEdit()
                return
            }
        }
    }

    private func start(_ edit: BegunEdit) -> Bool {
        guard editor == nil, let player = controls.player else { return false }
        Strings.handOverTexts()
        let overlay = controls.overlay()
        let host = PhotoEditHost(player: player) { [weak self] in self?.heard() }
        let editor = PhotoEditor(begun: edit, host: host, height: Double(overlay.photoEditHeight))
        host.editor = editor
        let view = editor.view()
        controls.closeGear()
        guard let panel = overlay.openPhotoEdit(view) else { return false }
        panel.content.input = self
        self.editor = editor
        shown = nil
        controls.photoEditChanged()
        placePicture()
        // The player may have read the picture before there was an editor to tell.
        editor.pictureRead()
        refresh()
        return true
    }

    /// Forgets an editor that was asked for and is not open yet.
    func cancelOpening() { opening = nil }

    // MARK: Closing

    /// Runs `next` once the editor is closed, asking about changes that would be lost. False when the editor is not
    /// open: then `next` is dropped and the caller goes on. When the user stays in the editor `next` never runs.
    func leave(for next: @escaping () -> Void) -> Bool {
        guard let editor else { return false }
        self.next = next
        // The question has to be seen.
        if controls.window.isMiniaturized { controls.window.deminiaturize(nil) }
        editor.requestClose()
        refresh()
        return true
    }

    /// The editor goes without a question: its file is not on screen any more, or its panel is gone.
    func abandon() {
        opening = nil
        next = nil
        guard let editor else { return }
        editor.end(tell: true)
        finish()
    }

    /// The editor is over: nothing of it is left but the panel, which fades out. Then what waited for it runs.
    private func finish() {
        guard editor != nil else { return }
        let waiting = next
        next = nil
        editor = nil
        shown = nil
        endInput()
        dropPicture()
        controls.photoEditChanged()
        if let overlay = controls.settingsPanel, overlay.photoEditOpen { overlay.close() }
        waiting?()
    }

    // MARK: What the player says

    private func heard() {
        guard let editor else { return }
        editor.takeNews()
        refresh()
    }

    /// The player read the picture, or could not.
    func ready(failure: EditFailure?) {
        guard let editor else { return }
        if let failure {
            Log.error("photo editor: \(failure.details())")
            Strings.handOverTexts()
            controls.osd(failure.message(), severity: .error)
        }
        editor.pictureRead()
        refresh()
    }

    func saved(_ end: EditSaveEnd) {
        Strings.handOverTexts()
        switch end {
        case .saved(let path, let withoutTransparency):
            controls.osd(editSavedText(path: path, withoutTransparency: withoutTransparency),
                         severity: withoutTransparency ? .warning : .info)
            editor?.saveEnded(failure: nil)
        case .failed(let failure):
            Log.error("the edited picture was not saved: \(failure.details())")
            // The panel says it, when it is there.
            if editor == nil { controls.osd(failure.message(), severity: .error) }
            editor?.saveEnded(failure: failure)
        }
        refresh()
    }

    /// The player has nothing to edit any more.
    func ended(_ reason: EditEnd) {
        opening = nil
        guard let editor else { return }
        next = nil
        editor.end(tell: false)
        finish()
        if reason == .fileChanged {
            Strings.handOverTexts()
            controls.osd(editFileChangedText(), severity: .warning)
        }
    }

    // MARK: Showing

    /// Shows the panel as it is now, after any change of it.
    func refresh() {
        guard let editor else { return }
        var now = editor.view()
        if now.closed { return finish() }
        if !now.leaving { next = nil }
        // The crop tool, a turn or the end of a comparison moves the picture on screen.
        if editor.takeFollow() {
            startFollowing()
            editor.followPicture(scale: Double(controls.window.backingScaleFactor))
            now = editor.view()
        }
        show(now)
    }

    func show(_ now: EditorView) {
        shown = now
        controls.settingsPanel?.photoEditPanel?.show(now)
        showCrop(now)
        syncCursor()
    }

    /// The interface language changed.
    func languageChanged() {
        guard let editor else { return }
        Strings.handOverTexts()
        editor.textsChanged()
        refresh()
    }

    /// The window has another size or scale: the panel has another height, and everything around the picture moves.
    func windowResized() {
        guard let editor, let overlay = controls.settingsPanel else { return }
        editor.setHeight(height: Double(overlay.photoEditHeight))
        placePicture()
        refresh()
        followPicture()
    }
}
