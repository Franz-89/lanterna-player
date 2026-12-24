import AppKit
import LanternaCore

extension AppDelegate {
    // MARK: NSWindowDelegate

    /// The photo editor asks about unsaved changes first; the window then closes when the user leaves the editor.
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard let controls else { return true }
        return !controls.leaveEditor(for: { [weak sender] in DispatchQueue.main.async { sender?.close() } })
    }

    func windowWillEnterFullScreen(_ notification: Notification) {
        window.noteWillEnterFullScreen()
    }

    func windowWillExitFullScreen(_ notification: Notification) {
        window.noteWillExitFullScreen()
    }

    func windowDidExitFullScreen(_ notification: Notification) {
        window.noteDidExitFullScreen()
    }

    func windowWillStartLiveResize(_ notification: Notification) {
        window.noteUserResize()
    }

    func windowDidEndLiveResize(_ notification: Notification) {
        window.noteDidEndLiveResize()
    }

    func windowWillMove(_ notification: Notification) {
        window.noteUserMove()
    }

    func windowDidResize(_ notification: Notification) {
        window.noteFrameChanged()
    }

    func windowDidMove(_ notification: Notification) {
        window.noteFrameChanged()
    }
}
