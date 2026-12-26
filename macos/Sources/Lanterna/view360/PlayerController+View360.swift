import Foundation
import LanternaCore

/// The 360 view and projection. The view calls only store a value that a worker thread pushes to mpv, so
/// they are cheap enough to call from the main thread at the display rate (as Windows does from its UI
/// thread); changing the projection can wait for mpv and goes through the command queue.
extension PlayerController {
    /// The view as the core has it right now.
    func currentView() -> ViewState? { player?.view() }

    func rotateView(dyaw: Double, dpitch: Double) {
        do { try player?.rotateView(dyaw: dyaw, dpitch: dpitch) } catch { Log.error("rotate view: \(error)") }
    }

    func zoomView(by factor: Double) {
        do { try player?.zoomView(factor: factor) } catch { Log.error("zoom view: \(error)") }
    }

    // The motion of the look (drag, coast, reset) is the core's; `now` is the clock of `LookController`.

    func lookBegin(x: Double, y: Double) { player?.lookBegin(x: x, y: y) }

    /// True when the view moved.
    func lookMove(x: Double, y: Double, now: Double, width: Double, height: Double) -> Bool {
        player?.lookMove(x: x, y: y, now: now, width: width, height: height) ?? false
    }

    /// True when a drag was running.
    func lookEnd(now: Double, coast: Bool) -> Bool { player?.lookEnd(now: now, coast: coast) ?? false }

    /// Starts the eased return to the initial view; false when the view is already there.
    func lookReset(now: Double) -> Bool { player?.lookReset(now: now) ?? false }

    func lookCancel() { player?.lookCancel() }

    /// One frame of the coast or the reset; true while more frames are needed.
    func lookTick(now: Double) -> Bool { player?.lookTick(now: now) ?? false }

    func lookIsMoving() -> Bool { player?.lookIsMoving() ?? false }

    func lookIsDragging() -> Bool { player?.lookIsDragging() ?? false }

    /// The projection in effect for the current file.
    func currentProjection() -> Projection? { player?.projection() }

    /// A manual 360 mode for the current file; `nil` follows the file again.
    func setProjection(_ choice: ProjectionOverride?) {
        run("360 mode") { try $0.setProjection(choice: choice) }
    }
}
