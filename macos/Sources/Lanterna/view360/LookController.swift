import AppKit
import LanternaCore

/// Interaction with 360 video: drag to look around (with inertia), zoom, keyboard turns, the animated
/// reset, the 360 mode chosen from the menu, and what the compass shows. Everything runs on the main
/// thread and talks to the player through its cheap view setters. The maths is in `Look360`; the
/// behaviour follows `windows/src/view360/look_ui.rs`.
///
/// Nothing runs while the view is still: a display link exists only during inertia and the reset
/// animation.
final class LookController: NSObject {
    private let player: () -> PlayerController?
    private let hasMedia: () -> Bool
    private let osd: (String) -> Void
    private let compass: OrientSphereView
    private let contentSize: () -> CGSize
    private let link: (Any, Selector) -> CADisplayLink?

    /// Called when the video becomes (or stops being) a sphere: the window stops (or resumes) keeping the
    /// video's aspect ratio, as on Windows where only the first size follows the video.
    var on360Changed: ((Bool) -> Void)?

    /// A message with a severity icon (the plain `osd` is for changes).
    var notice: (String, NoticeSeverity) -> Void = { _, _ in }

    /// The projection the player reported for the current file.
    private(set) var projection = Look360Defaults.flat
    /// The manual choice from the menu for the current file (`nil`: the file decides).
    private(set) var choice: ProjectionOverride?

    private struct Drag {
        var last: CGPoint
        var samples: [Look360.Sample] = []
    }
    private var drag: Drag?
    private var inertia: Look360.Inertia?
    private var reset: (from: ViewState, to: ViewState, start: CFTimeInterval)?
    private var displayLink: CADisplayLink?
    private var lastTick: CFTimeInterval = 0
    private var cursorPushed = false
    /// Origin of `Look360.Sample.t`: seconds since the process clock at creation.
    private let epoch = ProcessInfo.processInfo.systemUptime

    init(
        compass: OrientSphereView, player: @escaping () -> PlayerController?, hasMedia: @escaping () -> Bool,
        osd: @escaping (String) -> Void, contentSize: @escaping () -> CGSize, link: @escaping (Any, Selector) -> CADisplayLink?
    ) {
        self.compass = compass
        self.player = player
        self.hasMedia = hasMedia
        self.osd = osd
        self.contentSize = contentSize
        self.link = link
        super.init()
        compass.onClick = { [weak self] in self?.resetView() }
    }

    /// True when the current video is shown as a sphere.
    var is360: Bool { hasMedia() && projection.isSphere }

    /// The current video is one the camera's motion data can level (the "Level horizon" menu item).
    var canLevel: Bool { hasMedia() && projection.canLevel }

    var isDragging: Bool { drag != nil }

    // MARK: File and mode changes

    /// A file finished loading: its projection decides, the menu choice is forgotten.
    func fileLoaded(_ info: MediaInfo) {
        choice = nil
        NotificationCenter.default.post(
            name: .lanternaSphereChanged, object: nil,
            userInfo: [
                "videoSize": CGSize(width: CGFloat(info.videoWidth), height: CGFloat(info.videoHeight)),
                "levelHorizon": player()?.settings?.levelHorizon ?? true,
            ])
        let allows360 = mediaProfile(kind: info.kind, duration: info.duration, image: info.image).view360
        apply(allows360 ? info.projection : Look360Defaults.flat)
        if allows360, info.projection.kind == .cubemap || info.projection.kind == .mesh { notice(Strings.osd360Unsupported, .warning) }
    }

    /// The same recording now plays as its low-resolution preview: the view, the menu choice and the session stay,
    /// only the picture changes size.
    func previewReplaced(_ info: MediaInfo) {
        apply(info.projection, resetMotion: false)
        NotificationCenter.default.post(
            name: .lanternaSphereChanged, object: nil,
            userInfo: ["videoSize": CGSize(width: CGFloat(info.videoWidth), height: CGFloat(info.videoHeight))])
    }

    /// No video any more (the file could not be played).
    func mediaFailed() {
        choice = nil
        apply(Look360Defaults.flat)
    }

    /// The player reported a new projection for the current file (after a menu choice).
    func projectionChanged(_ new: Projection) {
        let was360 = is360
        apply(new)
        if is360 != was360 { osd(is360 ? Strings.osd360On : Strings.osd360Off) }
    }

    private func apply(_ new: Projection, resetMotion: Bool = true) {
        let was360 = projection.isSphere
        projection = new
        if new.isSphere != was360 { on360Changed?(new.isSphere) }
        if resetMotion {
            endDrag(coast: false)
            cancelMotion()
        }
        syncCompass()
    }

    /// A 360 mode picked from the menu (`nil`: follow the file).
    func choose(_ new: ProjectionOverride?) {
        choice = new
        player()?.setProjection(new)
    }

    // MARK: Orientation sphere

    /// Pushes the current view to the orientation sphere. It only costs a redraw when the sphere is showing a
    /// different direction.
    func syncCompass() {
        NotificationCenter.default.post(name: .lanternaSphereChanged, object: nil)
        compass.update(is360 ? player()?.currentView() : nil)
    }

    // MARK: Moving the view

    /// Stops everything that moves the view by itself.
    func cancelMotion() {
        inertia = nil
        reset = nil
        stopLink()
    }

    private func rotate(_ dyaw: Double, _ dpitch: Double) {
        player()?.rotateView(dyaw: dyaw, dpitch: dpitch)
        syncCompass()
    }

    /// The arrow keys: turn by 15 degrees, `yaw` to the right (+) and `pitch` up (+).
    func lookStep(yaw: Int, pitch: Int) {
        cancelMotion()
        rotate(Double(yaw) * Look360.keyStepDeg, Double(pitch) * Look360.keyStepDeg)
    }

    /// Zooms by `notches` (positive: narrower field of view) and shows the new field.
    func zoom(notches: Double) {
        zoom(factor: pow(Look360.zoomStep, notches))
    }

    func zoom(factor: Double) {
        cancelMotion()
        guard let player = player() else { return }
        player.zoomView(by: factor)
        syncCompass()
        if let fov = player.currentView()?.fov { osd(Strings.fieldOfView(Look360.fovDegrees(fov))) }
    }

    /// Back to the initial direction and field of view, animated over 250 ms.
    func resetView() {
        guard is360, let player = player(), let from = player.currentView() else { return }
        cancelMotion()
        let to = initialView(projection: projection)
        guard from != to else { return }
        reset = (from, to, CACurrentMediaTime())
        startLink()
    }

    // MARK: Drag

    /// The press on the video moved past the drag threshold: start looking around from the press point
    /// (window coordinates).
    func beginDrag(from point: CGPoint) {
        cancelMotion()
        drag = Drag(last: point)
        if !cursorPushed {
            NSCursor.closedHand.push()
            cursorPushed = true
        }
    }

    /// The pointer moved during a drag (window coordinates, y up).
    func dragMoved(to point: CGPoint) {
        guard var current = drag, let fov = player()?.currentView()?.fov else { return }
        let dx = Double(point.x - current.last.x)
        let dy = Double(current.last.y - point.y)
        guard dx != 0 || dy != 0 else { return }
        current.last = point
        let size = contentSize()
        let (dyaw, dpitch) = Look360.dragToAngles(
            dx: dx, dy: dy, fovH: fov, width: Double(size.width), height: Double(size.height))
        let now = ProcessInfo.processInfo.systemUptime - epoch
        current.samples.append(.init(t: now, dyaw: dyaw, dpitch: dpitch))
        current.samples.removeAll { now - $0.t > Look360.sampleKeep }
        drag = current
        rotate(dyaw, dpitch)
    }

    /// Ends a drag. With `coast` the release speed becomes inertia. True when a drag was running.
    @discardableResult
    func endDrag(coast: Bool) -> Bool {
        guard let finished = drag else { return false }
        drag = nil
        if cursorPushed {
            NSCursor.pop()
            cursorPushed = false
        }
        let now = ProcessInfo.processInfo.systemUptime - epoch
        if coast, let v = Look360.Inertia.fromRelease(finished.samples, now: now) {
            inertia = v
            startLink()
        }
        return true
    }

    // MARK: Display link

    private func startLink() {
        guard displayLink == nil, let created = link(self, #selector(tick(_:))) else { return }
        lastTick = 0
        created.add(to: .main, forMode: .common)
        displayLink = created
    }

    private func stopLink() {
        displayLink?.invalidate()
        displayLink = nil
    }

    @objc private func tick(_ link: CADisplayLink) {
        let dt = lastTick == 0 ? link.duration : link.timestamp - lastTick
        lastTick = link.timestamp
        if let active = reset {
            let progress = (CACurrentMediaTime() - active.start) / Look360.resetDuration
            if progress >= 1 {
                reset = nil
                player()?.resetViewNow()
            } else {
                player()?.setView(Look360.lerp(active.from, active.to, Motion.easeOutCubic(progress)))
            }
            syncCompass()
        }
        if var v = inertia {
            let (dyaw, dpitch) = v.step(dt)
            rotate(dyaw, dpitch)
            inertia = v.isMoving ? v : nil
        }
        if reset == nil, inertia == nil { stopLink() }
    }
}

/// Values the 360 code starts from.
enum Look360Defaults {
    static let flat = Projection(
        kind: .flat, stereo: .mono, yaw: 0, pitch: 0, roll: 0, centerH: 0, centerV: 0, coverageH: 360, coverageV: 180, source: .none, lenses: nil,
        eac: nil, level: nil)
}
