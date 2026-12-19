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

    func setView(_ view: ViewState) {
        do { try player?.setView(yaw: view.yaw, pitch: view.pitch, fov: view.fov) } catch { Log.error("set view: \(error)") }
    }

    func zoomView(by factor: Double) {
        do { try player?.zoomView(factor: factor) } catch { Log.error("zoom view: \(error)") }
    }

    /// The projection in effect for the current file.
    func currentProjection() -> Projection? { player?.projection() }

    /// Back to the file's initial direction and a 90 degree field of view, at once.
    func resetViewNow() {
        do { try player?.resetView() } catch { Log.error("reset view: \(error)") }
    }

    /// A manual 360 mode for the current file; `nil` follows the file again.
    func setProjection(_ choice: ProjectionOverride?) {
        run("360 mode") { try $0.setProjection(choice: choice) }
    }
}
