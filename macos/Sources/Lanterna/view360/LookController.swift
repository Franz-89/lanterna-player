import AppKit
import LanternaCore

/// Interaction with 360 video: drag to look around (with inertia), zoom, keyboard turns, the animated
/// reset, the 360 mode chosen from the menu, and what the compass shows. Everything runs on the main
/// thread and talks to the player through its cheap view setters. The motion (drag to angles, inertia,
/// the animated reset) is the core's, shared with Windows and Linux: this class passes the clock and shows what
/// changed.
///
/// Nothing runs while the view is still: a display link exists only during inertia and the reset
/// animation, and stops itself when the core says nothing moves any more.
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

    /// Receives the subtitles a 360 video shows (`nil`: none); the window draws them flat.
    var subtitles360: (HostSubtitles?) -> Void = { _ in }

    /// A message with a severity icon (the plain `osd` is for changes).
    var notice: (String, NoticeSeverity) -> Void = { _, _ in }

    private lazy var subtitles = SphereSubtitles(player: player, hasMedia: hasMedia, show: { [weak self] in self?.subtitles360($0) })

    /// The projection the player reported for the current file.
    private(set) var projection = Look360Defaults.flat
    /// The manual choice from the menu for the current file (`nil`: the file decides).
    private(set) var choice: ProjectionOverride?

    private static let constants = lookConstants()
    private var displayLink: CADisplayLink?
    private var cursorPushed = false
    /// Origin of the clock the core's look runs on: seconds since the process clock at creation.
    private let epoch = ProcessInfo.processInfo.systemUptime

    private var now: Double { ProcessInfo.processInfo.systemUptime - epoch }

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

    var isDragging: Bool { player()?.lookIsDragging() ?? false }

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
        let allows360 = info.profile.view360
        apply(allows360 ? info.projection : Look360Defaults.flat)
        subtitles.sync(is360: is360)
        if allows360, info.projection.kind == .cubemap || info.projection.kind == .mesh { notice(Strings.osd360Unsupported, .warning) }
    }

    /// The same recording now plays as its low-resolution preview: the view, the menu choice and the session stay,
    /// only the picture changes size.
    func previewReplaced(_ info: MediaInfo) {
        apply(info.projection, resetMotion: false)
        subtitles.sync(is360: is360)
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
        if new.isSphere != was360 {
            on360Changed?(new.isSphere)
            subtitles.sync(is360: new.isSphere)
        }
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
        player()?.lookCancel()
        stopLink()
    }

    private func rotate(_ dyaw: Double, _ dpitch: Double) {
        player()?.rotateView(dyaw: dyaw, dpitch: dpitch)
        syncCompass()
    }

    /// The arrow keys: turn by 15 degrees, `yaw` to the right (+) and `pitch` up (+).
    func lookStep(yaw: Int, pitch: Int) {
        cancelMotion()
        rotate(Double(yaw) * Self.constants.keyStepDeg, Double(pitch) * Self.constants.keyStepDeg)
    }

    /// Zooms by `notches` (positive: narrower field of view) and shows the new field.
    func zoom(notches: Double) {
        zoom(factor: pow(Self.constants.zoomStep, notches))
    }

    func zoom(factor: Double) {
        cancelMotion()
        guard let player = player() else { return }
        player.zoomView(by: factor)
        syncCompass()
        if let fov = player.currentView()?.fov { osd(Strings.fieldOfView(Int(lookFovDegrees(fov: fov)))) }
    }

    /// Back to the initial direction and field of view, animated over 250 ms.
    func resetView() {
        guard is360, let player = player() else { return }
        cancelMotion()
        if player.lookReset(now: now) { startLink() }
    }

    // MARK: Drag

    /// The press on the video moved past the drag threshold: start looking around from the press point
    /// (window coordinates).
    func beginDrag(from point: CGPoint) {
        stopLink()
        player()?.lookBegin(x: Double(point.x), y: Double(-point.y))
        if !cursorPushed {
            NSCursor.closedHand.push()
            cursorPushed = true
        }
    }

    /// The pointer moved during a drag (window coordinates, y up; the core counts y downwards).
    func dragMoved(to point: CGPoint) {
        let size = contentSize()
        let moved = player()?.lookMove(x: Double(point.x), y: Double(-point.y), now: now, width: Double(size.width), height: Double(size.height))
        if moved == true { syncCompass() }
    }

    /// Ends a drag. With `coast` the release speed becomes inertia. True when a drag was running.
    @discardableResult
    func endDrag(coast: Bool) -> Bool {
        guard let player = player(), player.lookEnd(now: now, coast: coast) else { return false }
        if cursorPushed {
            NSCursor.pop()
            cursorPushed = false
        }
        if player.lookIsMoving() { startLink() }
        return true
    }

    // MARK: Display link

    private func startLink() {
        guard displayLink == nil, let created = link(self, #selector(tick(_:))) else { return }
        created.add(to: .main, forMode: .common)
        displayLink = created
    }

    private func stopLink() {
        displayLink?.invalidate()
        displayLink = nil
    }

    /// One frame of the coast or the reset: the core moves the view and says whether more frames are needed.
    @objc private func tick(_ link: CADisplayLink) {
        let more = player()?.lookTick(now: now) ?? false
        syncCompass()
        if !more { stopLink() }
    }
}

/// Values the 360 code starts from.
enum Look360Defaults {
    static let flat = Projection(
        kind: .flat, stereo: .mono, yaw: 0, pitch: 0, roll: 0, centerH: 0, centerV: 0, coverageH: 360, coverageV: 180, source: .none, lenses: nil,
        eac: nil, level: nil)
}
