import AppKit
import LanternaCore
import OpenGL.GL3

/// What the rest of the app needs from the renderer (kept as a protocol so that the deprecated OpenGL
/// classes are named in this file only).
protocol VideoRenderer: AnyObject, Sendable {
    /// Attaches the player's renderer. Safe to call off the main thread; call before `Player.open`.
    func attach(player: Player) throws
    /// Frees the player's renderer with the OpenGL context current. Call before `Player.shutdown`.
    func detach()
    /// The layer that draws this renderer's frames. Call on the main thread.
    func makeLayer() -> any VideoLayer
    /// A file finished loading. Its first frame is held until its colours are known (HDR or not), so an
    /// HDR video starts in EDR without a flash of the SDR picture. `headroom`: see `screenChanged`. Main thread.
    func fileLoaded(hasVideo: Bool, headroom: CGFloat)
    /// The log colour conversion of the open file was switched on or off. Main thread.
    func logColorsChanged()
    /// Keeps the picture on screen until `releasePicture`; `nil` when there is none to keep. Main thread.
    func holdPicture() -> UInt64?
    /// Ends the hold `hold` (`nil`: any), once the output fits the colours asked for so far. Main thread.
    func releasePicture(_ hold: UInt64?)
    /// The EDR headroom of the screen showing the video changed (1 = no EDR). Main thread.
    func screenChanged(headroom: CGFloat)
    /// Whether the layer can show EDR at all (a 16-bit float pixel format exists). Main thread.
    var canShowEDR: Bool { get }
    /// The player swapped the picture on screen for its HDR rendering (`shown`) or put the photo's own
    /// picture back, with no new file: the output follows the colours of the new picture. Main thread.
    func hdrPictureChanged(shown: Bool)
    /// The open file is a 3D model (`shown`), or it is not any more. The layer draws a model itself, as an SDR
    /// picture whatever came before it. Main thread.
    func modelShown(_ shown: Bool)
    /// Called on the main thread when a model cannot be shown, with the reason.
    var onModelFailure: ((String) -> Void)? { get set }
    /// Called on the main thread when the model starts or stops needing frames without input (inertia, the
    /// turntable).
    var onModelAnimating: ((Bool) -> Void)? { get set }
    /// Called on the main thread when the layer must be replaced by a new `makeLayer()` (the output switched
    /// between SDR and EDR, which use different pixel formats).
    var onLayerChange: (() -> Void)? { get set }
}

/// What `VideoView` needs from its layer.
protocol VideoLayer: CALayer {
    var onDraw: ((Bool) -> Void)? { get set }
}

/// Creates the renderer; may run on any thread. The class is found by name so that the callers
/// do not have to carry the OpenGL deprecation: it is acknowledged in this file only.
func makeVideoRenderer() -> any VideoRenderer {
    guard let type = NSClassFromString("LanternaGLRenderer") as? NSObject.Type,
          let renderer = type.init() as? any VideoRenderer
    else { fatalError("LanternaGLRenderer is missing") }
    return renderer
}
