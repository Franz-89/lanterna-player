import AppKit
import LanternaCore

/// The floating control bar, one row as on Windows: previous, play/pause, next, mute with the inline volume
/// slider, elapsed, seek bar, total, subtitles, settings, picture-in-picture, cast, full screen. Geometry
/// comes from the core (`BarFrames`); the view only places and updates controls.
/// Its own coordinates have the origin at the top left, like the Windows bar.
final class BottomBarView: NSView {
    /// Each control reports through these; `ControlsController` turns them into player commands.
    var onPrevious: (() -> Void)?
    var onPlayPause: (() -> Void)?
    var onNext: (() -> Void)?
    var onToggleRemaining: (() -> Void)?
    var onMute: (() -> Void)?
    var onSubtitles: (() -> Void)?
    var onSettings: (() -> Void)?
    var onTranscript: (() -> Void)?
    var onPip: (() -> Void)?
    var onFullscreen: (() -> Void)?
    /// The picture bar's own buttons.
    var onZoom: (() -> Void)?
    var onRotate: (() -> Void)?
    var onEdit: (() -> Void)?
    var onSlideshow: (() -> Void)?
    var onMotion: (() -> Void)?
    var onInfo: (() -> Void)?
    /// The 3D model bar's own buttons.
    var onResetView: (() -> Void)?
    var onTurntable: (() -> Void)?
    var onWireframe: (() -> Void)?
    /// The cast button, with itself as the anchor of the list that opens.
    var onCast: ((NSView) -> Void)?
    /// The compact bar's own buttons.
    var onRestore: (() -> Void)?
    var onClose: (() -> Void)?
    /// Whether the inline volume slider may open: not while a menu or a panel is open.
    var volumeMayOpen: () -> Bool = { true }
    /// The bar shows other controls, or its times got wider: the bar of a picture may need another width.
    var onRowChanged: (() -> Void)?
    /// The inline volume slider finished closing: the owner restarts the idle countdown.
    var onVolumeClosed: (() -> Void)?
    /// Assistive technology moved its focus onto a control: the owner shows the bar.
    var onAccessibilityFocus: (() -> Void)? {
        didSet { hookAccessibilityFocus() }
    }

    private let iconSize = Theme.panelIconSize
    let previous = IconButton(icon: .skipPrevious, size: Theme.panelIconSize, label: Strings.previousFile)
    let playPause = IconButton(icon: .playArrow, size: Theme.barIconSize, label: Strings.play)
    let next = IconButton(icon: .skipNext, size: Theme.panelIconSize, label: Strings.nextFile)
    let elapsed = TimeLabel(clickable: true, label: Strings.elapsed)
    let seek = SliderView(trackHeight: Theme.seekTrackH, trackHoverHeight: Theme.seekTrackHoverH, label: Strings.seek)
    let total = TimeLabel(clickable: true, label: Strings.total)
    let mute = IconButton(icon: .volumeUp, size: Theme.panelIconSize, label: Strings.mute)
    let volume = SliderView(
        trackHeight: Theme.volumeTrackH, trackHoverHeight: Theme.volumeTrackH + 2, label: Strings.volumeName)
    let cast = IconButton(icon: .cast, size: Theme.panelIconSize, label: Strings.text(.accCast))
    let transcript = IconButton(icon: .transcript, size: Theme.panelIconSize, label: Strings.text(.transcript))
    let subtitles = IconButton(icon: .closedCaption, size: Theme.panelIconSize, label: Strings.subtitles)
    let settings = IconButton(icon: .settings, size: Theme.panelIconSize, label: Strings.settingsTitle)
    let pip = IconButton(icon: .pictureInPictureAlt, size: Theme.panelIconSize, label: Strings.pictureInPicture)
    let fullscreen = IconButton(icon: .fullscreen, size: Theme.panelIconSize, label: Strings.fullscreen)
    /// The picture bar: fit or actual size, a quarter turn, the photo editor, the motion of a photo, the slideshow, and the
    /// information of the picture.
    let zoom = IconButton(icon: .zoomIn, size: Theme.panelIconSize, label: Strings.text(.zoomActual))
    let rotate = IconButton(icon: .rotateRight, size: Theme.panelIconSize, label: Strings.text(.rotateClockwise))
    let edit = IconButton(icon: .edit, size: Theme.panelIconSize, label: Strings.text(.editPicture))
    let motion = IconButton(icon: .motionPhotosOn, size: Theme.panelIconSize, label: Strings.text(.motionPlay))
    let slideshow = IconButton(icon: .slideshow, size: Theme.panelIconSize, label: Strings.text(.slideshow))
    let info = IconButton(icon: .info, size: Theme.panelIconSize, label: Strings.text(.imageInfo))
    /// The 3D model bar: back to the first view, the turntable, and the wireframe.
    let resetView = IconButton(icon: .centerFocusStrong, size: Theme.panelIconSize, label: Strings.resetView)
    let turntable = IconButton(icon: .rotation3d, size: Theme.panelIconSize, label: Strings.text(.modelAutoRotate))
    let wireframe = IconButton(icon: .deployedCode, size: Theme.panelIconSize, label: Strings.text(.modelWireframe))

    /// Only built when Picture-in-Picture first opens.
    lazy var restore = IconButton(icon: .fullscreenExit, size: Theme.panelIconSize, label: Strings.pipRestore)
    lazy var close = IconButton(icon: .close, size: Theme.panelIconSize, label: Strings.pipClose)

    /// The full bar, the one of Picture-in-Picture (restore, play/pause, close), the compact one beside the cover, or the
    /// one of a picture.
    private(set) var mode = BarMode.timeline

    /// The capsule behind the controls: tint, wash, rim and shadow, painted once per size.
    private let glass = GlassLayer(tint: Theme.glass)
    private var model = BarModel()
    private var laidOutWidth: CGFloat = -1
    /// The controls for the room and the state they were last laid out for.
    private var frames: BarFrames?
    private var elapsedW: CGFloat = 48
    private var totalW: CGFloat = 56

    // The inline volume slider: how open it is, what keeps it open, and the timers that move it.
    private(set) var volumeExpandT: CGFloat = 0
    private var opening = VolumeOpening()
    private var pointer: CGPoint?
    private var accessibilityVolumeFocus = false
    /// The keyboard is on the speaker or the volume slider: the slider stays open.
    var keyboardVolumeFocus = false { didSet { if oldValue != keyboardVolumeFocus { syncVolumeExpand() } } }
    /// The ring that shows where the keyboard is.
    private let focusRing = FocusRingView()
    /// The pointer entered or left a control (a control, not the bar): the owner shows or hides its tooltip.
    var onControlHover: ((NSView, Bool) -> Void)?
    private var pipButtonsBuilt = false
    private var collapseTimer: Timer?
    private var expandTimer: Timer?
    private var expandTarget: CGFloat = 0

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.addSublayer(glass)
        for (_, control) in controls { addSubview(control) }
        addSubview(focusRing)
        for case let control as HoverControl in controls.map(\.1) {
            control.onHoverChanged = { [weak self, weak control] inside in
                if let self, let control { self.onControlHover?(control, inside) }
            }
        }
        seek.configureKnob(rest: Theme.barKnobRestR, hover: Theme.barKnobHoverR, color: Theme.warm)
        volume.configureKnob(rest: Theme.barKnobRestR, hover: Theme.barKnobRestR, color: Theme.sliderPlayed, boost: true)
        volume.pointerMapping = { [weak self] pointer, dragging in
            guard let self, self.volume.hasBoost else { return pointer }
            return volumeAt(width: self.volume.trackWidth, fraction: pointer, dragging: dragging) / volumeLimit(casting: false)
        }
        subtitles.activeStyle = .underline
        settings.activeStyle = .turned
        slideshow.activeStyle = .tintAndUnderline
        motion.activeStyle = .tintAndUnderline
        edit.activeStyle = .tintAndUnderline
        info.activeStyle = .tintAndUnderline
        transcript.activeStyle = .tintAndUnderline
        zoom.activeStyle = .tint
        turntable.activeStyle = .tintAndUnderline
        wireframe.activeStyle = .tintAndUnderline
        // Two switches: the screen reader says whether each is on.
        turntable.setAccessibilityRole(.checkBox)
        wireframe.setAccessibilityRole(.checkBox)
        previous.onClick = { [weak self] in self?.onPrevious?() }
        playPause.onClick = { [weak self] in self?.onPlayPause?() }
        next.onClick = { [weak self] in self?.onNext?() }
        elapsed.onClick = { [weak self] in self?.onToggleRemaining?() }
        total.onClick = { [weak self] in self?.onToggleRemaining?() }
        mute.onClick = { [weak self] in self?.onMute?() }
        subtitles.onClick = { [weak self] in self?.onSubtitles?() }
        settings.onClick = { [weak self] in self?.onSettings?() }
        transcript.onClick = { [weak self] in self?.onTranscript?() }
        pip.onClick = { [weak self] in self?.onPip?() }
        cast.onClick = { [weak self] in
            guard let self else { return }
            self.onCast?(self.cast)
        }
        fullscreen.onClick = { [weak self] in self?.onFullscreen?() }
        zoom.onClick = { [weak self] in self?.onZoom?() }
        rotate.onClick = { [weak self] in self?.onRotate?() }
        edit.onClick = { [weak self] in self?.onEdit?() }
        slideshow.onClick = { [weak self] in self?.onSlideshow?() }
        motion.onClick = { [weak self] in self?.onMotion?() }
        info.onClick = { [weak self] in self?.onInfo?() }
        resetView.onClick = { [weak self] in self?.onResetView?() }
        turntable.onClick = { [weak self] in self?.onTurntable?() }
        wireframe.onClick = { [weak self] in self?.onWireframe?() }
        volume.onDraggingChanged = { [weak self] _ in self?.syncVolumeExpand() }
        hookAccessibilityFocus()
        apply(model, force: true)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit {
        NotificationCenter.default.removeObserver(self)
        collapseTimer?.invalidate()
        expandTimer?.invalidate()
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        glass.setScale(window?.backingScaleFactor ?? 2)
    }

    /// Assistive technology's focus is not on the speaker or the slider any more (it left the bar, or the bar
    /// hid, or the window lost focus): the slider may close.
    func clearAccessibilityVolumeFocus() {
        guard accessibilityVolumeFocus else { return }
        accessibilityVolumeFocus = false
        syncVolumeExpand()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        NotificationCenter.default.removeObserver(self, name: NSWindow.didResignKeyNotification, object: nil)
        guard let window else { return }
        NotificationCenter.default.addObserver(
            self, selector: #selector(windowResigned), name: NSWindow.didResignKeyNotification, object: window)
    }

    @objc private func windowResigned() { clearAccessibilityVolumeFocus() }

    private func hookAccessibilityFocus() {
        for (item, view) in shownControls {
            let hook: () -> Void = { [weak self] in
                guard let self else { return }
                let onVolume = item == .mute || item == .volume
                if self.accessibilityVolumeFocus != onVolume {
                    self.accessibilityVolumeFocus = onVolume
                    self.syncVolumeExpand()
                }
                self.onAccessibilityFocus?()
            }
            (view as? HoverControl)?.onAccessibilityFocus = hook
            (view as? SliderView)?.onAccessibilityFocus = hook
        }
    }

    // MARK: Layout

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        withoutActions { glass.frame = bounds }
        guard newSize.width != laidOutWidth else { return }
        laidOutWidth = newSize.width
        layoutControls()
    }

    private func layoutParams(_ mode: BarMode, width: CGFloat) -> BarLayoutParams {
        BarLayoutParams(
            width: width, mode: mode, pipAllowed: model.profile.pip, cast: model.castAvailable,
            transcript: model.facts.transcriptAvailable && model.profile.transcript, motion: model.canMotion,
            playPause: model.profile.playPause, timeline: model.profile.timeline, elapsedWidth: elapsedW, totalWidth: totalW)
    }

    /// The controls for `params`; the core is asked only when they change.
    private func frames(_ params: BarLayoutParams) -> BarFrames {
        if let frames, frames.params == params { return frames }
        let new = BarFrames(params)
        frames = new
        return new
    }

    private func layoutControls() {
        let placed = frames(layoutParams(mode, width: bounds.width)).at(volumeOpen: volumeExpandT)
        for (item, view) in shownControls {
            if let frame = placed[item] {
                view.isHidden = false
                let target = view is SliderView ? SliderGeometry.frame(track: frame) : frame
                if view.frame != target { view.frame = target }
            } else {
                view.isHidden = true
            }
        }
        updateFocusRing()
    }

    /// The width the picture bar takes in `available`: without a timeline only what its controls need.
    func imageBarWidth(available: CGFloat) -> CGFloat {
        BarFrames(layoutParams(.picture, width: available)).width
    }

    /// The width the 3D model bar takes in `available`: only what its controls need.
    func modelBarWidth(available: CGFloat) -> CGFloat {
        BarFrames(layoutParams(.model, width: available)).width
    }

    private func relayout() {
        laidOutWidth = -1
        layoutControls()
        laidOutWidth = bounds.width
    }

    /// Switches between the full bar, the one of Picture-in-Picture, the compact one beside the cover and the one of a
    /// picture. The owner then gives the bar its new frame.
    func setMode(_ new: BarMode) {
        guard new != mode else { return }
        mode = new
        glass.radius = new == .compact ? Theme.audioBarRadius : nil
        if new == .pip, restore.superview == nil {
            addSubview(restore)
            addSubview(close)
            pipButtonsBuilt = true
            restore.onClick = { [weak self] in self?.onRestore?() }
            close.onClick = { [weak self] in self?.onClose?() }
            for control in [restore, close] {
                control.onHoverChanged = { [weak self, weak control] inside in
                    if let self, let control { self.onControlHover?(control, inside) }
                }
            }
            hookAccessibilityFocus()
        }
        if !new.hasVolume { collapseVolumeNow() }
        applyIconSizes()
        relayout()
    }

    /// The compact bar draws the icons a little smaller, like Windows.
    private func applyIconSizes() {
        let small = mode == .compact ? Theme.audioIconSize : Theme.panelIconSize
        let big = mode == .compact ? Theme.audioPlayIconSize : Theme.barIconSize
        for button in [previous, next, mute, cast, transcript, subtitles, settings, pip, fullscreen, zoom, rotate, edit, motion, slideshow, info, resetView, turntable, wireframe] {
            button.setIcon(button.icon, size: small)
        }
        playPause.setIcon(playPause.icon, size: big)
    }

    private var controls: [(BarControl, NSView)] {
        [(.previous, previous), (.playPause, playPause), (.next, next), (.mute, mute), (.volume, volume), (.elapsed, elapsed),
         (.seek, seek), (.total, total), (.transcript, transcript),
         (.subtitles, subtitles), (.settings, settings), (.pip, pip), (.cast, cast),
         (.fullscreen, fullscreen), (.zoom, zoom), (.rotate, rotate), (.edit, edit), (.motion, motion), (.slideshow, slideshow),
         (.info, info), (.resetView, resetView), (.turntable, turntable), (.wireframe, wireframe)]
    }

    /// `controls`, with those of Picture-in-Picture once it has opened.
    private var shownControls: [(BarControl, NSView)] {
        pipButtonsBuilt ? controls + [(.restore, restore), (.close, close)] : controls
    }

    /// Which control `view` is.
    func control(of view: NSView) -> BarControl? { shownControls.first { $0.1 === view }?.0 }

    // MARK: Keyboard focus

    /// The control the keyboard is on, `nil` when it is not on the bar.
    private(set) var focused: NSView?

    /// The controls Tab visits, left to right: the ones that are shown and can be used.
    func focusOrder() -> [NSView] {
        shownControls.map(\.1).filter(isFocusable).sorted { $0.frame.minX < $1.frame.minX }
    }

    func isFocusable(_ view: NSView) -> Bool {
        guard !view.isHidden, view.frame.width > 0 else { return false }
        if let control = view as? HoverControl { return control.isEnabled && control.isClickable }
        if let slider = view as? SliderView { return slider.isEnabled }
        return false
    }

    /// Puts the keyboard on `view` (or takes it off the bar). The volume slider opens while the keyboard is on the
    /// speaker or on it.
    func setFocus(_ view: NSView?) {
        focused = view
        keyboardVolumeFocus = view === mute || view === volume
        updateFocusRing()
    }

    /// What activating the focused control does: a button is pressed; sliders do nothing.
    func activateFocused() {
        guard let control = focused as? HoverControl, isFocusable(control) else { return }
        control.onClick?()
    }

    private func updateFocusRing() {
        guard let view = focused, isFocusable(view) else { return focusRing.show(around: nil) }
        if view is SliderView {
            let track = view.frame.insetBy(dx: SliderGeometry.edge, dy: 0)
            let rect = CGRect(x: track.minX, y: track.midY - 8, width: track.width, height: 16).insetBy(dx: -5, dy: -8)
            focusRing.show(around: rect, radius: 10)
        } else {
            focusRing.show(around: view.frame, radius: view.frame.height / 2)
        }
    }

    /// A button drawn under the pointer comes before the larger area of a slider beside it.
    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = super.hitTest(point)
        guard hit is SliderView else { return hit }
        let local = superview.map { convert(point, from: $0) } ?? point
        return controls.first { !($0.1 is SliderView) && !$0.1.isHidden && $0.1.frame.contains(local) }?.1 ?? hit
    }

    /// Whether `point` (bar-local) is on the bar itself, padding included.
    func contains(_ point: NSPoint) -> Bool { bounds.contains(point) }

    // MARK: Inline volume slider

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(
            rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeAlways, .inVisibleRect], owner: self))
    }

    override func mouseMoved(with event: NSEvent) {
        pointer = convert(event.locationInWindow, from: nil)
        syncVolumeExpand()
    }

    override func mouseEntered(with event: NSEvent) { mouseMoved(with: event) }

    override func mouseExited(with event: NSEvent) {
        pointer = nil
        syncVolumeExpand()
    }

    /// The speaker button, the open slider and the gap between them: the pointer there keeps the slider open.
    func isInVolumeZone(_ point: CGPoint) -> Bool {
        guard !mute.isHidden else { return false }
        if mute.frame.contains(point) { return true }
        guard volumeExpandT > 0, !volume.isHidden else { return false }
        let hit = volume.frame
        let bridge = CGRect(
            x: mute.frame.maxX, y: min(mute.frame.minY, hit.minY), width: max(hit.maxX - mute.frame.maxX, 0),
            height: max(mute.frame.height, hit.height))
        return hit.contains(point) || bridge.contains(point)
    }

    /// Whether the slider is open or about to be: the controls stay while it is.
    var isVolumeOpen: Bool { volumeExpandT > 0 || opening.wanted || opening.closing }

    /// Re-evaluates what keeps the slider open; called when the pointer, focus, drag or visibility changes.
    func syncVolumeExpand() {
        let visible = alphaValue > 0 && !isHidden
        let hovered = visible && volumeMayOpen() && (pointer.map(isInVolumeZone) ?? false)
        let wanted = visible && model.hasMedia && mode.hasVolume && (hovered || accessibilityVolumeFocus || keyboardVolumeFocus || volume.isDragging)
        let next = followVolumeOpening(opening: opening, wanted: wanted, controlsVisible: visible, open: volumeExpandT)
        if opening.closing && !next.opening.closing { collapseTimer?.invalidate(); collapseTimer = nil }
        opening = next.opening
        switch next.step {
        case .keep: break
        case .open: animateVolume(to: 1)
        case .cancel:
            expandTimer?.invalidate()
            expandTimer = nil
        case .closeLater:
            collapseTimer?.invalidate()
            collapseTimer = Timer.scheduledTimer(withTimeInterval: Theme.volumeCollapse, repeats: false) { [weak self] _ in
                MainActor.assumeIsolated { self?.collapseTimerFired() }
            }
        case .closeNow: animateVolume(to: 0)
        }
    }

    private func collapseTimerFired() {
        collapseTimer = nil
        opening.closing = false
        animateVolume(to: 0)
    }

    private func collapseVolumeNow() {
        collapseTimer?.invalidate()
        expandTimer?.invalidate()
        collapseTimer = nil
        expandTimer = nil
        opening = VolumeOpening()
        volumeExpandT = 0
    }

    /// Moves the slider's opening to `target` over `Theme.volumeExpand`.
    private func animateVolume(to target: CGFloat) {
        expandTimer?.invalidate()
        expandTarget = target
        let from = volumeExpandT
        guard from != target else { return }
        let start = CACurrentMediaTime()
        let timer = Timer(timeInterval: 1.0 / 60, repeats: true) { [weak self] timer in
            MainActor.assumeIsolated {
                guard let self else { return timer.invalidate() }
                let u = min((CACurrentMediaTime() - start) / Theme.volumeExpand, 1)
                self.volumeExpandT = from + (target - from) * CGFloat(u)
                self.relayout()
                if u >= 1 {
                    timer.invalidate()
                    self.expandTimer = nil
                    if target == 0 { self.onVolumeClosed?() }
                }
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        expandTimer = timer
    }

    // MARK: Model

    /// The interface language changed: every accessibility name is set again in the new language.
    func refreshLanguage() { apply(model, force: true) }

    private var widthsCache: (duration: Double, widths: (elapsed: CGFloat, total: CGFloat))?

    /// `timeWidths(duration:)`, measured again only when the duration changes.
    private func timeWidths(forDuration duration: Double) -> (elapsed: CGFloat, total: CGFloat) {
        if let widthsCache, widthsCache.duration == duration { return widthsCache.widths }
        let widths = Self.timeWidths(duration: duration)
        widthsCache = (duration, widths)
        return widths
    }

    /// The widest the time labels get for a file of this length, plus padding.
    static func timeWidths(duration: Double) -> (elapsed: CGFloat, total: CGFloat) {
        Strings.handOverTexts()
        let widest = widestTimes(duration: duration)
        let width = { (text: String) in ceil(NSAttributedString(string: text, attributes: [.font: Theme.bodyFont]).size().width) }
        return (width(widest.elapsed) + Theme.barTimePad, width(widest.total) + Theme.barTimePad)
    }

    /// The common report during playback changes nothing but the position and the buffered time. It then updates the
    /// time labels once per displayed second and the seek bar only when the knob moves by half a point, not the dozens of
    /// labels, strings and the track drawing the full pass redoes. Returns whether it took the report.
    private func applyProgress(_ new: BarModel) -> Bool {
        var rest = new
        rest.position = model.position
        rest.buffered = model.buffered
        guard rest == model else { return false }
        let duration = max(new.duration, 0)
        model = new
        let fraction = { (t: Double) in duration > 0 ? min(max(t / duration, 0), 1) : 0 }
        // The texts decide, not the integer second: they are what the user sees, and a position that is not a number
        // or a duration that is not whole must not leave a label one second off.
        var textChanged = false
        let elapsedText = TimeFormat.clock(new.position)
        if elapsed.text != elapsedText {
            elapsed.text = elapsedText
            textChanged = true
        }
        if new.showRemaining {
            let remainingText = TimeFormat.remaining(duration: duration, position: new.position)
            if total.text != remainingText {
                total.text = remainingText
                textChanged = true
            }
        }
        if textChanged { seek.accessibilityValueText = Strings.seekValue(position: new.position, duration: duration) }
        let value = fraction(new.position)
        let moved = abs(value - seek.value) * seek.bounds.width
        if moved >= 0.5 || value == 0 || value == 1 { seek.value = value }
        seek.buffered = max(fraction(new.buffered), seek.value)
        return true
    }

    /// Copies the playback view into the controls. Only what changed is touched.
    func apply(_ new: BarModel, force: Bool = false) {
        guard force || new != model else { return }
        let duration = max(new.duration, 0)
        if !force, applyProgress(new) { return }
        let widths = timeWidths(forDuration: duration)
        model = new
        // The buttons come and go with the TVs and the file, and the time labels grow with the duration.
        if abs(widths.elapsed - elapsedW) > 0.5 { elapsedW = widths.elapsed }
        if abs(widths.total - totalW) > 0.5 { totalW = widths.total }
        if frames?.params != layoutParams(mode, width: bounds.width) {
            relayout()
            onRowChanged?()
        }
        Strings.handOverTexts()
        for state in barControls(facts: new.facts) {
            guard let view = shownControls.first(where: { $0.0 == state.control })?.1 else { continue }
            view.setAccessibilityLabel(state.name)
            if let slider = view as? SliderView { slider.isEnabled = state.enabled }
            guard let control = view as? HoverControl else { continue }
            control.isEnabled = state.enabled
            control.isClickable = state.usable
            (control as? IconButton)?.isActive = state.active
        }
        let fraction = { (t: Double) in duration > 0 ? min(max(t / duration, 0), 1) : 0 }

        playPause.setIcon(new.hasMedia && new.ended ? .replay : (!new.hasMedia || new.paused ? .playArrow : .pause))
        elapsed.text = TimeFormat.clock(new.position)
        total.text = new.showRemaining
            ? TimeFormat.remaining(duration: duration, position: new.position) : TimeFormat.clock(duration)

        seek.accessibilityMaximum = duration
        seek.accessibilityValueText = Strings.seekValue(position: new.position, duration: duration)
        seek.value = fraction(new.position)
        seek.buffered = max(fraction(new.buffered), seek.value)
        seek.ticks = SliderGeometry.ticks(chapterStarts: new.chapters, duration: duration)
        seek.loopPoints = new.abLoop.barPoints(duration: duration)

        mute.setIcon(VolumeIcon.icon(volume: new.volume, muted: new.muted))
        // The local slider reaches 130 %; a TV's stays at 100.
        let volumeMax = volumeLimit(casting: new.casting)
        if volume.hasBoost == new.casting {
            volume.configureKnob(rest: Theme.barKnobRestR, hover: Theme.barKnobRestR, color: Theme.sliderPlayed, boost: !new.casting)
        }
        volume.accessibilityMaximum = volumeMax
        // The receiver has the volume: the controls stay where they are for the pointer (which says so), but a screen
        // reader finds them unavailable and is told why.
        let help = new.volumeBlocked ? Strings.text(.volumePassthrough) : nil
        // A mute that is already on can still be turned off.
        mute.accessibilityUnavailable = new.volumeBlocked && !new.muted
        mute.setAccessibilityHelp(new.muted ? nil : help)
        volume.accessibilityUnavailable = new.volumeBlocked
        volume.setAccessibilityHelp(help)
        volume.accessibilityValueText = Strings.percent(new.muted ? 0 : new.volume)
        if !volume.isDragging { volume.value = new.muted ? 0 : min(max(new.volume / volumeMax, 0), 1) }
        subtitles.setIcon(new.hasSubtitles ? .closedCaption : .closedCaptionDisabled)
        subtitles.setAccessibilityValue(new.subtitlesOn ? Strings.subtitlesActive : Strings.subtitlesInactive)
        cast.setIcon(new.casting ? .castConnected : .cast)
        fullscreen.setIcon(new.fullscreen ? .fullscreenExit : .fullscreen)
        zoom.setIcon(new.zoomed ? .zoomOut : .zoomIn)
        turntable.setAccessibilityValue(new.modelView?.autoRotate == true ? 1 : 0)
        wireframe.setAccessibilityValue(new.modelView?.wireframe == true ? 1 : 0)
        syncVolumeExpand()
    }
}
