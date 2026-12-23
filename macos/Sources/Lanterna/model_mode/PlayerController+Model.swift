import Foundation
import LanternaCore

/// The view of a 3D model. The calls only store or read a value under a lock in the core, so they are cheap enough to
/// make from the main thread while the pointer moves, as the 360 view calls are. Each change asks the renderer to
/// draw again by itself.
extension PlayerController {
    /// The switches the core has now; `nil` for anything but a model.
    func currentModelState() -> ModelViewState? { player?.modelState() }

    func modelBeginDrag() { player?.modelBeginDrag() }

    func modelOrbit(dx: Double, dy: Double, viewport: (width: Double, height: Double)) {
        player?.modelOrbit(dx: dx, dy: dy, width: viewport.width, height: viewport.height, now: ModelRules.now())
    }

    func modelPan(dx: Double, dy: Double, viewport: (width: Double, height: Double)) {
        player?.modelPan(dx: dx, dy: dy, width: viewport.width, height: viewport.height)
    }

    func modelRelease() { player?.modelRelease(now: ModelRules.now()) }

    func modelZoom(steps: Double, at point: (x: Double, y: Double), viewport: (width: Double, height: Double)) {
        player?.modelZoomSteps(steps: steps, x: point.x, y: point.y, width: viewport.width, height: viewport.height)
    }

    func modelZoom(factor: Double, at point: (x: Double, y: Double), viewport: (width: Double, height: Double)) {
        player?.modelZoomFactor(factor: factor, x: point.x, y: point.y, width: viewport.width, height: viewport.height)
    }

    func modelKeyOrbit(yaw: Int, pitch: Int) { player?.modelKeyOrbit(dyawSteps: Double(yaw), dpitchSteps: Double(pitch)) }

    func modelResetView() { player?.modelReset() }

    func setModelWireframe(_ on: Bool) { player?.modelSetWireframe(on: on) }

    func setModelAutoRotate(_ on: Bool) { player?.modelSetAutoRotate(on: on) }

    func toggleModelLayer(_ layer: ModelLayer) { player?.modelToggleLayer(layer: layer) }
}
