import AppKit
import LanternaCore
import OpenGL.GL3

private let openGLLibrary = dlopen("/System/Library/Frameworks/OpenGL.framework/OpenGL", RTLD_LAZY)

/// Creates the OpenGL pixel format and context and the player's renderer on them. None of it needs
/// the main thread, so startup does it in the background, in parallel with AppKit's own start.
@available(macOS, deprecated: 10.14, message: "OpenGL is deprecated; mpv's render API on macOS still uses it")
@objc(LanternaGLRenderer)
final class GLRenderer: NSObject, RenderHost, VideoRenderer, @unchecked Sendable {
    /// Read from the render thread and the colour queue, cleared on the main thread by `detach`: always under
    /// `playerLock`.
    fileprivate(set) var player: Player? {
        get { playerLock.withLock { storedPlayer } }
        set { playerLock.withLock { storedPlayer = newValue } }
    }
    private let playerLock = NSLock()
    private var storedPlayer: Player?
    fileprivate(set) var pixelFormat: CGLPixelFormatObj?
    fileprivate(set) var context: CGLContextObj?
    /// Set and read on the main thread only.
    weak var layer: CALayer?
    /// A frame was consumed unseen while its colours were checked (main thread only).
    var renderAfterCheck = false
    /// The pass that projects 360 video; created on first use, on the GL thread.
    private(set) lazy var sphere = SpherePass(host: self)
    /// The pass that shows a picture with the changes of the photo editor (GL thread).
    private(set) lazy var edit = EditPassDrawer(host: self)
    /// Whether the open file is a 3D model, so that the layer draws it instead of mpv's frame (main thread only).
    private(set) var showsModel = false
    /// Draws the open model into the layer's framebuffer. Made by the first model's draw, never at start-up, and kept
    /// for the next model (main thread, with the context current, only).
    private var modelRenderer: ModelRenderer?
    /// The model renderer could not be made (an old OpenGL, a shader that does not build): said once, not retried.
    private var modelUnavailable = false
    /// Said on the main thread when a model cannot be shown: the message to show as the open error.
    var onModelFailure: ((String) -> Void)?
    /// Said on the main thread when the open model starts or stops needing frames without any input (inertia, the
    /// turntable): the view then drives the layer from the display link.
    var onModelAnimating: ((Bool) -> Void)?
    private var modelAnimating = false
    /// A failure of the open model was reported: one message per model, not one per draw.
    private var modelFailureReported = false
    /// Size of the current video, from the main thread.
    var videoSize = CGSize.zero
    /// The "Level horizon" setting, as the last notification said (read by the dual-fisheye pass).
    var levelHorizon: Bool {
        get { frameLock.withLock { _levelHorizon } }
        set { frameLock.withLock { _levelHorizon = newValue } }
    }
    private var _levelHorizon = true
    private let frameLock = NSCondition()
    private var frameReady = true
    private var sphereObserver: Any?

    // The picture kept on screen (`holdPicture`), main thread only.
    /// The layer that is not drawn: a layer made meanwhile (the output switched) draws as usual.
    private weak var heldLayer: CALayer?
    private var holdCount: UInt64 = 0
    /// A hold nobody releases ends by itself: longer than the core waits for a conversion (2 s).
    var holdLimit: TimeInterval = 2.5

    // Colour output (HDR on EDR screens), all under `frameLock`.
    /// What mpv and the layer are set up for.
    private var output = ColourOutput.sdr
    /// Whether the current file's colours are known. While not, its frames are not shown (see `colourPending`).
    private var colour = ColourCheck.decided
    /// `video-out-params/gamma` of the current video, once known.
    private var gamma: String?
    /// Whether the current file has a picture.
    private var hasVideo = false
    /// EDR headroom of the video's screen.
    private var headroom: CGFloat = 1
    /// Counts the HDR picture changes (and file loads): a pending one that is not the latest is dropped.
    private var hdrChange = 0
    /// Reads mpv's video parameters and sets its options away from the main thread and from mpv's callbacks.
    private let colourQueue = DispatchQueue(label: "lanterna.colour", qos: .userInteractive)
    var onLayerChange: (() -> Void)?
    /// The 16-bit float pixel format of an EDR layer, made on first use (main thread).
    private(set) lazy var floatPixelFormat: CGLPixelFormatObj? = Self.choosePixelFormat(float: true)

    private enum ColourCheck {
        /// Known (or nothing to check).
        case decided
        /// A file loaded; query its colours on the next frame.
        case unchecked
        /// The query (and the option changes it may lead to) is running.
        case querying
        /// The output changes: mpv's options are being set.
        case switching
        /// mpv's options are set; the main thread redraws or replaces the layer.
        case switched
    }

    override init() {
        super.init()
        sphereObserver = NotificationCenter.default.addObserver(forName: .lanternaSphereChanged, object: nil, queue: .main) { [weak self] note in
            guard let self else { return }
            if let size = note.userInfo?["videoSize"] as? CGSize { videoSize = size }
            if let level = note.userInfo?["levelHorizon"] as? Bool { levelHorizon = level }
            layer?.setNeedsDisplay()
        }
    }

    deinit { if let sphereObserver { NotificationCenter.default.removeObserver(sphereObserver) } }

    /// Whether mpv announced a frame since the last time it was rendered; clears the flag. A redraw caused
    /// by the 360 view alone reuses the picture already in the offscreen texture.
    func takeFrameReady() -> Bool {
        frameLock.withLock {
            defer { frameReady = false }
            return frameReady
        }
    }

    func makeLayer() -> any VideoLayer { GLVideoLayer(renderer: self) }

    /// The output the layer is set up for.
    var currentOutput: ColourOutput { frameLock.withLock { output } }

    /// Whether a new file's colours are still being checked or its output is being switched. Its frames are
    /// then rendered but not shown: mpv's video thread waits for each frame to be rendered, and reading mpv's
    /// properties or setting its options can wait for that thread, so holding the frame back would stall the
    /// check (up to mpv's 200 ms timeout).
    var colourPending: Bool { frameLock.withLock { colour != .decided } }

    /// Whether the output is set up in mpv and only waits for the main thread: a frame is then left for the
    /// next draw (or the new layer) instead of being rendered for nothing.
    var awaitsOutput: Bool { frameLock.withLock { colour == .switched } }

    /// Waits (main thread, inside a draw, after the new frame was rendered) while the colour query runs, at
    /// most `timeout` seconds.
    func waitForColour(timeout: TimeInterval) {
        let deadline = Date(timeIntervalSinceNow: timeout)
        frameLock.lock()
        defer { frameLock.unlock() }
        while colour == .querying, frameLock.wait(until: deadline) {}
    }

    /// Keeps the picture on screen as it is while a change that mpv applies in two steps is made to a paused
    /// video: a log colour conversion's hook works on the next redraw, the retag of the picture only once mpv
    /// has decoded the frame again. Returns what `releasePicture` takes, or `nil` when there is no picture to keep.
    func holdPicture() -> UInt64? {
        guard !showsModel, !colourPending, let layer else { return nil }
        holdCount &+= 1
        heldLayer = layer
        let hold = holdCount
        DispatchQueue.main.asyncAfter(deadline: .now() + holdLimit) { [weak self] in self?.endHold(hold) }
        return hold
    }

    /// Ends the hold `hold` (`nil`: whatever is held) after the colour work asked for before this call, so that
    /// an output switch is in place; the layer then draws once.
    func releasePicture(_ hold: UInt64?) {
        guard heldLayer != nil else { return }
        let hold = hold ?? holdCount
        colourQueue.async { [weak self] in
            DispatchQueue.main.async { self?.endHold(hold) }
        }
    }

    /// Whether `layer` is to be left as it is.
    func keepsPicture(of layer: CALayer) -> Bool { heldLayer === layer }

    /// Renders a frame mpv announced while the picture is held, off screen: its video thread waits for each frame to
    /// be rendered, so one left alone would make the change being waited for late. The layer's context is current or
    /// not; the one that was is current again after. Main thread.
    func drawUnseen() {
        guard let player, let context, frameLock.withLock({ frameReady }) else { return }
        let previous = CGLGetCurrentContext()
        CGLSetCurrentContext(context)
        defer { CGLSetCurrentContext(previous) }
        let side: Int32 = 16
        var framebuffer: GLuint = 0, buffer: GLuint = 0, before: GLint = 0
        glGetIntegerv(GLenum(GL_FRAMEBUFFER_BINDING), &before)
        glGenRenderbuffers(1, &buffer)
        glBindRenderbuffer(GLenum(GL_RENDERBUFFER), buffer)
        glRenderbufferStorage(GLenum(GL_RENDERBUFFER), GLenum(GL_RGBA8), side, side)
        glGenFramebuffers(1, &framebuffer)
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
        glFramebufferRenderbuffer(GLenum(GL_FRAMEBUFFER), GLenum(GL_COLOR_ATTACHMENT0), GLenum(GL_RENDERBUFFER), buffer)
        if (try? player.renderFrame(fbo: GLint(framebuffer), width: side, height: side, flipY: false)) != nil { player.reportSwap() }
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), GLuint(before))
        glDeleteFramebuffers(1, &framebuffer)
        glDeleteRenderbuffers(1, &buffer)
    }

    /// Ends the hold `hold` now, unless a later one replaced it.
    func endHold(_ hold: UInt64) {
        guard hold == holdCount, heldLayer != nil else { return }
        heldLayer = nil
        layer?.setNeedsDisplay()
    }

    func fileLoaded(hasVideo: Bool, headroom: CGFloat) {
        endHold(holdCount)
        let query = frameLock.withLock {
            self.headroom = headroom
            self.hasVideo = hasVideo
            gamma = nil
            hdrChange += 1
            // Without an EDR screen nothing changes whatever the video is: no check (a later move to an EDR
            // screen checks then).
            guard hasVideo, headroom > 1 || output.isEDR else { colour = .decided; return false }
            // The first frame can be announced before this call reaches the main thread.
            colour = frameReady ? .querying : .unchecked
            return frameReady
        }
        if query { colourQueue.async { [weak self] in self?.checkColour() } }
    }

    func screenChanged(headroom: CGFloat) {
        let recheck: String?? = frameLock.withLock {
            guard headroom != self.headroom else { return nil }
            self.headroom = headroom
            // A file still being checked picks the new headroom up by itself. A playing one switches while
            // it keeps drawing (a frame may show in the old output: this follows a move between screens).
            guard colour == .decided, hasVideo else { return nil }
            return .some(gamma)
        }
        guard let recheck else { return }
        colourQueue.async { [weak self] in
            if let gamma = recheck { self?.decide(gamma: gamma) } else { self?.checkColour() }
        }
    }

    /// The log colour conversion was switched on or off: the picture mpv hands to the output changes its
    /// transfer curve (the conversion tags it as SDR), so the output is chosen again.
    func logColorsChanged() {
        let settled = frameLock.withLock { hasVideo && colour == .decided }
        guard settled else { return }
        colourQueue.async { [weak self] in self?.checkColour() }
    }

    var canShowEDR: Bool { floatPixelFormat != nil }

    /// The player swapped the picture for its HDR rendering or back. The output follows the transfer curve of
    /// the new picture. Going back to the photo's own picture waits `HDRPolicy.captureGrace` first, so that a
    /// screenshot (which does that for a moment) does not rebuild the layer twice.
    func hdrPictureChanged(shown: Bool) {
        let change = frameLock.withLock {
            hdrChange += 1
            return hdrChange
        }
        let delay = shown ? 0 : HDRPolicy.captureGrace
        colourQueue.asyncAfter(deadline: .now() + delay) { [weak self] in
            self?.followHDRPicture(shown: shown, change: change)
        }
    }

    /// Colour queue: waits until mpv reports the transfer curve of the new picture (`video-out-params` is
    /// unavailable or still the old picture's for a moment after the track changes), then picks the output.
    /// A later change or a new file ends it; if the curve never shows what the player announced (a log
    /// conversion retags the picture), it reads once more and takes what it gets.
    private func followHDRPicture(shown: Bool, change: Int) {
        for _ in 0..<40 {
            let ready = frameLock.withLock { hdrChange == change && hasVideo && colour == .decided }
            guard player != nil, frameLock.withLock({ hdrChange == change }) else { return }
            if ready, let value = try? player?.mpvProperty(name: "video-out-params/gamma"), !value.isEmpty,
               HDRPolicy.isHDR(gamma: value) == shown {
                decide(gamma: value)
                return
            }
            Thread.sleep(forTimeInterval: 0.05)
        }
        guard frameLock.withLock({ hdrChange == change && hasVideo && colour == .decided }) else { return }
        checkColour()
    }

    /// Colour queue: reads the transfer curve of the picture the output receives, after the video filters
    /// (a log conversion retags it as SDR whatever the file says). Until mpv knows it (the video output is
    /// not configured yet), the next frame asks again.
    private func checkColour() {
        let value = try? player?.mpvProperty(name: "video-out-params/gamma")
        guard let value, !value.isEmpty else {
            frameLock.withLock {
                if colour == .querying { colour = .unchecked }
                frameLock.broadcast()
            }
            return
        }
        decide(gamma: value)
    }

    /// Colour queue: picks the output for `gamma` and the current screen. When it is the current one the
    /// waiting draw goes on at once; otherwise mpv's options are set, then the layer redraws (a new layer
    /// when the pixel format changes).
    private func decide(gamma: String) {
        let (wanted, current) = frameLock.withLock {
            let wanted = HDRPolicy.output(gamma: gamma, headroom: headroom)
            defer { output = wanted }
            self.gamma = gamma
            // `.querying` is this file's check; a check started by a screen change leaves the state alone.
            if colour == .querying { colour = wanted == output ? .decided : .switching }
            frameLock.broadcast()
            return (wanted, output)
        }
        guard wanted != current else {
            DispatchQueue.main.async { [weak self] in self?.layer?.setNeedsDisplay() }
            return
        }
        if let player {
            for option in HDRPolicy.mpvOptions(wanted) {
                do { try player.setMpvProperty(name: option.key, value: option.value) } catch {
                    Log.error("hdr: cannot set \(option.key)=\(option.value): \(error)")
                }
            }
        }
        frameLock.withLock { if colour == .switching { colour = .switched } }
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            frameLock.withLock { if self.colour == .switched { self.colour = .decided } }
            if wanted.isEDR != current.isEDR, let onLayerChange {
                onLayerChange()
            } else {
                layer?.setNeedsDisplay()
            }
        }
    }

    func attach(player: Player) throws {
        guard let format = makePixelFormat(), let ctx = makeContext(format) else {
            throw GLError.noContext
        }
        CGLSetCurrentContext(ctx)
        defer { CGLSetCurrentContext(nil) }
        try player.attachGlRenderer(host: self)
        self.player = player
    }

    func detach() {
        guard let player, let context else { return }
        // Nothing starts to use the player from here on, and the colour work already running is finished
        // before the player is released.
        self.player = nil
        heldLayer = nil
        colourQueue.sync {}
        CGLSetCurrentContext(context)
        sphere.free()
        edit.free()
        modelRenderer?.release()
        modelRenderer = nil
        player.detachRenderer()
        CGLSetCurrentContext(nil)
    }

    enum GLError: Error { case noContext }

    // MARK: 3D models

    /// A model opened (`shown`) or the file that was a model went away. The layer then draws the model, and an
    /// HDR video that came before it no longer sets the output: the model is an SDR picture, so the output goes
    /// back to SDR (mpv's options and the layer's pixel format, as when an SDR file follows an HDR one). Leaving
    /// the model frees its buffers. Main thread.
    func modelShown(_ shown: Bool) {
        endHold(holdCount)
        showsModel = shown
        modelFailureReported = false
        guard shown else {
            freeModelScene()
            setModelAnimating(false)
            return
        }
        let backToSDR = frameLock.withLock {
            hdrChange += 1
            hasVideo = false
            gamma = nil
            colour = .decided
            guard output.isEDR else { return false }
            output = .sdr
            return true
        }
        guard backToSDR else { return }
        colourQueue.async { [weak self] in
            if let player = self?.player {
                for option in HDRPolicy.mpvOptions(.sdr) {
                    do { try player.setMpvProperty(name: option.key, value: option.value) } catch {
                        Log.error("hdr: cannot set \(option.key)=\(option.value): \(error)")
                    }
                }
            }
            DispatchQueue.main.async { self?.onLayerChange?() }
        }
    }

    /// Draws the open model into the layer's framebuffer; the layer's context is current. Returns false when no
    /// model is open (the layer then draws mpv's frame). A model that cannot be drawn leaves the empty view and
    /// reports once through `onModelFailure`.
    func drawModel(player: Player, framebuffer: GLint, width: Int32, height: Int32) -> Bool {
        guard showsModel else { return false }
        if modelRenderer == nil, !modelUnavailable {
            do { modelRenderer = try ModelRenderer(host: self) } catch {
                modelUnavailable = true
                Log.error("3D model: no renderer: \(error)")
                reportModelFailure("\(error)")
            }
        }
        guard let modelRenderer else {
            glClearColor(0, 0, 0, 1)
            glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
            return true
        }
        do {
            guard try modelRenderer.draw(player: player, fbo: framebuffer, width: width, height: height, now: ModelRules.now()) else {
                // The model went away without another file taking its place: nothing moves any more.
                setModelAnimating(false)
                return false
            }
        } catch {
            Log.error("3D model: \(error)")
            reportModelFailure("\(error)")
        }
        setModelAnimating(player.modelIsAnimating())
        return true
    }

    /// Frees the buffers of the model that was shown; the renderer stays for the next one. Main thread.
    private func freeModelScene() {
        guard let modelRenderer, let context else { return }
        let previous = CGLGetCurrentContext()
        CGLSetCurrentContext(context)
        modelRenderer.clearScene()
        CGLSetCurrentContext(previous)
    }

    private func reportModelFailure(_ message: String) {
        guard !modelFailureReported else { return }
        modelFailureReported = true
        DispatchQueue.main.async { [weak self] in self?.onModelFailure?(message) }
    }

    private func setModelAnimating(_ on: Bool) {
        guard on != modelAnimating else { return }
        modelAnimating = on
        onModelAnimating?(on)
    }

    private func makePixelFormat() -> CGLPixelFormatObj? {
        if let pixelFormat { return pixelFormat }
        pixelFormat = Self.choosePixelFormat(float: false)
        return pixelFormat
    }

    /// 8-bit colour for SDR; 16-bit half float per channel for EDR, where values above 1 are brighter than SDR
    /// white. The context is made from the 8-bit format: the layer's buffer follows the format the layer asks
    /// for, so one context (and mpv's renderer on it) serves both.
    private static func choosePixelFormat(float: Bool) -> CGLPixelFormatObj? {
        var attributes: [CGLPixelFormatAttribute] = [
            kCGLPFAOpenGLProfile, CGLPixelFormatAttribute(UInt32(kCGLOGLPVersion_3_2_Core.rawValue)),
            kCGLPFAAccelerated, kCGLPFADoubleBuffer,
        ]
        attributes += float
            ? [kCGLPFAColorFloat, kCGLPFAColorSize, CGLPixelFormatAttribute(64)]
            : [kCGLPFAColorSize, CGLPixelFormatAttribute(24)]
        attributes.append(CGLPixelFormatAttribute(0))
        var format: CGLPixelFormatObj?
        var count: GLint = 0
        CGLChoosePixelFormat(attributes, &format, &count)
        return format
    }

    private func makeContext(_ format: CGLPixelFormatObj) -> CGLContextObj? {
        if let context { return context }
        var created: CGLContextObj?
        CGLCreateContext(format, nil, &created)
        context = created
        return created
    }

    // MARK: RenderHost

    func getProcAddress(name: String) -> UInt64 {
        guard let symbol = dlsym(openGLLibrary, name) else { return 0 }
        return UInt64(UInt(bitPattern: symbol))
    }

    func onFrameReady() {
        // Never calls mpv from here (libmpv forbids it in this callback): the colour query runs on its queue.
        let check = frameLock.withLock {
            frameReady = true
            guard colour == .unchecked else { return false }
            colour = .querying
            return true
        }
        if check { colourQueue.async { [weak self] in self?.checkColour() } }
        DispatchQueue.main.async { [weak self] in self?.layer?.setNeedsDisplay() }
    }
}
