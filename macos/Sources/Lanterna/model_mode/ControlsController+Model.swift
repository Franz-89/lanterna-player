import AppKit
import LanternaCore

/// Model mode: the commands behind the bar's reset view, turntable and wireframe buttons, the model keys, the mouse, the
/// wheel and the menus. The core holds the camera, the light and the switches; the renderer draws what it says.
extension ControlsController {
    /// A 3D model is open: the model keys and the model bar apply.
    var isModelScope: Bool { keyScope == .model }

    /// The switches of the open model; `nil` for anything else.
    var modelState: ModelViewState? { isModelScope ? player?.currentModelState() : nil }

    // MARK: Commands

    /// The button, ⌘0 and the menus: back to the first view (the turntable and the wireframe stay as they are).
    func resetModelView() {
        guard isModelScope else { return }
        player?.modelResetView()
        syncBar()
    }

    /// The button, Space and the menus: the slow turntable starts or stops.
    func toggleTurntable() {
        guard let state = modelState else { return }
        player?.setModelAutoRotate(!state.autoRotate)
        syncBar()
    }

    /// The button, W and the menus: the triangles are drawn as edges, or filled again.
    func toggleWireframe() {
        guard let state = modelState else { return }
        player?.setModelWireframe(!state.wireframe)
        syncBar()
    }

    /// The keys 1 to 5, the menus and the gear panel: a layer of the look (colour, relief, metal, glow, shadows) is switched.
    /// Does nothing when the file does not have the layer; the core keeps the choice for the next model.
    func toggleModelLayer(_ layer: ModelLayer) {
        guard let state = modelState, state.available.contains(layer) else { return }
        player?.toggleModelLayer(layer)
        syncBar()
    }

    /// The zoom keys: `steps` presses around the middle of the view.
    func zoomModel(steps: Int) {
        guard isModelScope, let point = modelCentre() else { return }
        player?.modelZoom(steps: Double(steps), at: point, viewport: modelViewport)
    }

    /// The look keys: the model turns by `yaw` and `pitch` key steps.
    func orbitModel(yaw: Int, pitch: Int) {
        guard isModelScope else { return }
        player?.modelKeyOrbit(yaw: yaw, pitch: pitch)
        syncBar()
    }

    // MARK: Pointer

    /// The viewport of the model in physical pixels.
    var modelViewport: (width: Double, height: Double) {
        ModelRules.viewport(window.contentView?.bounds.size ?? .zero, backingScale: window.backingScaleFactor)
    }

    private func modelCentre() -> (x: Double, y: Double)? {
        let viewport = modelViewport
        guard viewport.width > 0, viewport.height > 0 else { return nil }
        return (viewport.width / 2, viewport.height / 2)
    }

    /// A press on the model starts a drag: coasting stops, and the turntable too (the user takes over).
    func beginModelDrag() {
        guard isModelScope else { return }
        player?.modelBeginDrag()
        syncBar()
    }

    /// The pointer moved by `dx`, `dy` physical pixels (down positive) during a drag.
    func dragModel(_ kind: ModelRules.Drag, dx: Double, dy: Double) {
        guard isModelScope else { return }
        switch kind {
        case .orbit: player?.modelOrbit(dx: dx, dy: dy, viewport: modelViewport)
        case .pan: player?.modelPan(dx: dx, dy: dy, viewport: modelViewport)
        }
    }

    /// The button went up, after a turn or a move: the core has to know in both cases, or it takes the camera as still
    /// held and draws a big cloud in part. A turned model keeps turning when the pointer was moving. Said also when the
    /// file changed during the drag: the hold is over for the next one too.
    func endModelDrag() {
        player?.modelRelease()
    }

    /// Zooms by `steps` wheel steps towards `point` (physical pixels from the top left of the view).
    func zoomModel(steps: Double, at point: (x: Double, y: Double)) {
        guard isModelScope else { return }
        player?.modelZoom(steps: steps, at: point, viewport: modelViewport)
    }

    /// Zooms by a pinch's factor (above 1 in) towards `point`.
    func zoomModel(factor: Double, at point: (x: Double, y: Double)) {
        guard isModelScope else { return }
        player?.modelZoom(factor: factor, at: point, viewport: modelViewport)
    }

    // MARK: Messages

    /// A model that opened with files missing (its textures or a `.bin`) says so once, quietly: it shows, though its
    /// colours or shapes may be wrong.
    func announceModelWarnings(_ loaded: MediaInfo) {
        if ModelRules.hasMissingFiles(loaded) { osd(Strings.text(.modelMissingFiles), severity: .warning) }
        // A Blender file shown without the modifiers only Blender can apply says so.
        if let notice = ModelRules.modifierNotice(loaded) {
            osd(Strings.format(ModelRules.modifierNoticeKey(notice.reason), ["names": notice.names]), severity: .warning)
        }
    }
}
