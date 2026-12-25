import AppKit
import LanternaCore

extension AppDelegate {
    // MARK: NSWindowDelegate

    /// The photo editor asks about unsaved changes first, then the file conversion about a batch that would stop; the
    /// window then closes when the user agrees.
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard let controls else { return true }
        let close = { [weak sender] in DispatchQueue.main.async { sender?.close() } }
        // Asked again, so that the other question has its turn too.
        let askAgain = { [weak sender] in DispatchQueue.main.async { sender?.performClose(nil) } }
        if controls.leaveEditor(for: controls.createdConvert == nil ? close : askAgain) { return false }
        return controls.createdConvert?.holdsQuit(then: close) != true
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
