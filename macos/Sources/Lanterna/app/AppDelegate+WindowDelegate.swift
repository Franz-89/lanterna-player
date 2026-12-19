import AppKit
import LanternaCore

extension AppDelegate {
    // MARK: NSWindowDelegate

    func windowWillEnterFullScreen(_ notification: Notification) {
        window.noteWillEnterFullScreen()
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

    func windowDidResize(_ notification: Notification) {
        window.noteFrameChanged()
    }

    func windowDidMove(_ notification: Notification) {
        window.noteFrameChanged()
    }
}
