import AppKit

/// The floating control bar: previous, play/pause, next, elapsed, seek bar, total, mute, volume,
/// subtitles, fullscreen. Geometry comes from `BarLayout`; the view only places and updates controls.
/// Its own coordinates have the origin at the top left, like the Windows bar.
final class BottomBarView: NSView {
    /// Each control reports through these; `ControlsController` turns them into player commands.
    var onPrevious: (() -> Void)?
    var onPlayPause: (() -> Void)?
    var onNext: (() -> Void)?
    var onToggleRemaining: (() -> Void)?
    var onMute: (() -> Void)?
    var onSubtitles: ((NSView) -> Void)?
    var onFullscreen: (() -> Void)?
    /// The cast button, with itself as the anchor of the list that opens.
    var onCast: ((NSView) -> Void)?
    /// The compact bar's own buttons.
    var onRestore: (() -> Void)?
    var onClose: (() -> Void)?
    /// Assistive technology moved its focus onto a control: the owner shows the bar.
    var onAccessibilityFocus: (() -> Void)? {
        didSet {
            for (_, view) in controls {
                (view as? HoverControl)?.onAccessibilityFocus = onAccessibilityFocus
                (view as? SliderView)?.onAccessibilityFocus = onAccessibilityFocus
            }
        }
    }

    let previous = IconButton(symbol: Theme.symbolPrevious, pointSize: Theme.iconSize, label: Strings.previousFile)
    let playPause = IconButton(symbol: Theme.symbolPlay, pointSize: Theme.playIconSize, label: Strings.play, hasMedallion: true)
    let next = IconButton(symbol: Theme.symbolNext, pointSize: Theme.iconSize, label: Strings.nextFile)
    let elapsed = TimeLabel(rightAligned: true, clickable: false, label: Strings.elapsed)
    let seek = SliderView(trackHeight: Theme.seekTrackH, trackHoverHeight: Theme.seekTrackHoverH, label: Strings.seek)
    let total = TimeLabel(rightAligned: false, clickable: true, label: Strings.total)
    let mute = IconButton(symbol: Theme.symbolVolumeHigh, pointSize: Theme.iconSize, label: Strings.mute)
    let volume = SliderView(
        trackHeight: Theme.volumeTrackH, trackHoverHeight: Theme.volumeTrackH + 2, label: Strings.volumeName)
    let cast = IconButton(symbol: Theme.symbolCast, pointSize: Theme.iconSize, label: Strings.text(.accCast))
    let subtitles = IconButton(symbol: Theme.symbolSubtitles, pointSize: Theme.iconSize, label: Strings.subtitles)
    let fullscreen = IconButton(symbol: Theme.symbolFullscreen, pointSize: Theme.iconSize, label: Strings.fullscreen)

    /// Only built when Picture-in-Picture first opens.
    private lazy var restore = IconButton(symbol: Theme.symbolPipExit, pointSize: Theme.iconSize, label: Strings.pipRestore)
    private lazy var close = IconButton(symbol: Theme.symbolClose, pointSize: Theme.iconSize, label: Strings.pipClose)

    /// The full bar, the compact one of Picture-in-Picture (restore, play/pause, close), or the audio one.
    private(set) var mode = BarMode.full

    /// The capsule behind the controls: tint, wash, rim and shadow, painted once per size.
    private let glass = GlassLayer(tint: Theme.glass)
    private var model = BarModel()
    private var laidOutWidth: CGFloat = -1

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.addSublayer(glass)
        for control in [previous, playPause, next, elapsed, seek, total, mute, volume, cast, subtitles, fullscreen] as [NSView] {
            addSubview(control)
        }
        previous.onClick = { [weak self] in self?.onPrevious?() }
        playPause.onClick = { [weak self] in self?.onPlayPause?() }
        next.onClick = { [weak self] in self?.onNext?() }
        total.onClick = { [weak self] in self?.onToggleRemaining?() }
        mute.onClick = { [weak self] in self?.onMute?() }
        subtitles.onClick = { [weak self] in
            guard let self else { return }
            self.onSubtitles?(self.subtitles)
        }
        cast.onClick = { [weak self] in
            guard let self else { return }
            self.onCast?(self.cast)
        }
        fullscreen.onClick = { [weak self] in self?.onFullscreen?() }
        apply(model, force: true)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        glass.setScale(window?.backingScaleFactor ?? 2)
    }

    // MARK: Layout

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        withoutActions { glass.frame = bounds }
        guard newSize.width != laidOutWidth else { return }
        laidOutWidth = newSize.width
        layoutControls()
    }

    private func layoutControls() {
        if mode == .audio {
            let frames = BarLayout.audioFrames(width: bounds.width)
            for (item, view) in controls {
                if let frame = frames[item] {
                    view.isHidden = false
                    view.frame = item == .seek || item == .volume ? BarLayout.sliderHitFrame(track: frame) : frame
                } else {
                    view.isHidden = true
                }
            }
            if restore.superview != nil {
                restore.isHidden = true
                close.isHidden = true
            }
            return
        }
        if mode == .pip {
            let frames = BarLayout.pipFrames(width: bounds.width)
            for (_, view) in controls { view.isHidden = true }
            for (item, view) in [(PipBarItem.restore, restore), (.playPause, playPause), (.close, close)] as [(PipBarItem, NSView)] {
                view.isHidden = false
                view.frame = frames[item] ?? .zero
            }
            return
        }
        let frames = BarLayout.frames(width: bounds.width, cast: model.castAvailable)
        for (item, view) in controls {
            if let frame = frames[item] {
                view.isHidden = false
                view.frame = item == .seek || item == .volume ? BarLayout.sliderHitFrame(track: frame) : frame
            } else {
                view.isHidden = true
            }
        }
        if restore.superview != nil {
            restore.isHidden = true
            close.isHidden = true
        }
    }

    /// Switches between the full bar and the compact one. The owner then gives the bar its new frame.
    func setMode(_ new: BarMode) {
        guard new != mode else { return }
        mode = new
        glass.radius = new == .audio ? Theme.audioBarRadius : nil
        if new == .pip, restore.superview == nil {
            addSubview(restore)
            addSubview(close)
            restore.onClick = { [weak self] in self?.onRestore?() }
            close.onClick = { [weak self] in self?.onClose?() }
            for view in [restore, close] { view.onAccessibilityFocus = onAccessibilityFocus }
        }
        laidOutWidth = -1
        layoutControls()
        laidOutWidth = bounds.width
    }

    private var controls: [(BarItem, NSView)] {
        [(.previous, previous), (.playPause, playPause), (.next, next), (.elapsed, elapsed), (.seek, seek),
         (.total, total), (.mute, mute), (.volume, volume), (.cast, cast), (.subtitles, subtitles), (.fullscreen, fullscreen)]
    }

    /// Whether `point` (bar-local) is on the bar itself, padding included.
    func contains(_ point: NSPoint) -> Bool { bounds.contains(point) }

    // MARK: Model

    /// The interface language changed: every accessibility name is set again in the new language.
    func refreshLanguage() {
        previous.setAccessibilityLabel(Strings.previousFile)
        next.setAccessibilityLabel(Strings.nextFile)
        elapsed.setAccessibilityLabel(Strings.elapsed)
        seek.setAccessibilityLabel(Strings.seek)
        volume.setAccessibilityLabel(Strings.volumeName)
        subtitles.setAccessibilityLabel(Strings.subtitles)
        cast.setAccessibilityLabel(Strings.text(.accCast))
        restore.setAccessibilityLabel(Strings.pipRestore)
        close.setAccessibilityLabel(Strings.pipClose)
        apply(model, force: true)
    }

    /// Copies the playback view into the controls. Only what changed is touched.
    func apply(_ new: BarModel, force: Bool = false) {
        guard force || new != model else { return }
        // The cast button comes and goes with the list of TVs: the controls are placed again.
        let relayout = new.castAvailable != model.castAvailable
        model = new
        if relayout {
            laidOutWidth = -1
            layoutControls()
            laidOutWidth = bounds.width
        }
        let duration = max(new.duration, 0)
        let fraction = { (t: Double) in duration > 0 ? min(max(t / duration, 0), 1) : 0 }

        playPause.isEnabled = new.hasMedia
        playPause.setSymbol(new.paused ? Theme.symbolPlay : Theme.symbolPause)
        playPause.setAccessibilityLabel(new.paused ? Strings.play : Strings.pause)
        previous.isEnabled = new.hasPrevious
        next.isEnabled = new.hasNext
        elapsed.text = TimeFormat.clock(new.position)
        total.isEnabled = new.hasMedia
        total.setAccessibilityLabel(new.showRemaining ? Strings.remaining : Strings.total)
        total.text = new.showRemaining
            ? TimeFormat.remaining(duration: duration, position: new.position) : TimeFormat.clock(duration)

        seek.isEnabled = new.hasMedia && duration > 0
        seek.accessibilityMaximum = duration
        seek.accessibilityValueText = Strings.seekValue(position: new.position, duration: duration)
        seek.value = fraction(new.position)
        seek.buffered = max(fraction(new.buffered), seek.value)
        seek.ticks = SliderMath.tickFractions(chapterStarts: new.chapters, duration: duration)
        seek.loopPoints = new.abLoop.barPoints(duration: duration)

        let silent = new.muted || new.volume <= 0.5
        mute.setSymbol(VolumeIcon.symbol(volume: new.volume, muted: new.muted))
        mute.setAccessibilityLabel(silent ? Strings.unmute : Strings.mute)
        volume.accessibilityMaximum = 100
        volume.accessibilityValueText = Strings.percent(new.muted ? 0 : new.volume)
        if !volume.isDragging { volume.value = new.muted ? 0 : min(max(new.volume / 100, 0), 1) }
        subtitles.isEnabled = new.hasMedia
        subtitles.isActive = new.subtitlesOn
        subtitles.setAccessibilityValue(new.subtitlesOn ? Strings.subtitlesActive : Strings.subtitlesInactive)
        cast.isActive = new.casting
        fullscreen.setSymbol(new.fullscreen ? Theme.symbolWindowed : Theme.symbolFullscreen)
        fullscreen.setAccessibilityLabel(new.fullscreen ? Strings.windowed : Strings.fullscreen)
    }
}
