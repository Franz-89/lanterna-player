import AppKit
import LanternaCore

/// Everything Lanterna draws over the video: the top gradient and title, the bottom bar, the OSD capsule and
/// the centre glyph. It covers the whole window but only the bottom bar takes the pointer; everywhere
/// else the click goes through to the window. Coordinates have the origin at the top left.
final class ControlsView: NSView {
    /// What assistive technology sees of the picture; the first subview, so it comes first in reading order.
    let videoArea = VideoAreaView()
    /// The cover and the text of a file with the compact layout; only shown there.
    let audio = AudioView()
    /// The panel under the compact player; on screen only while the window has it open.
    let transcript = TranscriptView()
    private(set) var audioPanelOpen = false
    let topBar = TopBarView()
    let bottomBar = BottomBarView()
    /// The skip button (bottom left for an intro or recap, bottom right for credits or a preview) and the
    /// next-episode button (bottom right), above the bar.
    let skipPrompt = PromptButtonView(role: .skip)
    let nextPrompt = PromptButtonView(role: .next)
    private var skipContent: PromptText?
    private var nextContent: PromptText?
    /// False while a panel covers the video: the buttons are laid out but not shown.
    private(set) var promptsAvailable = true
    let osd = OSDView()
    /// The subtitles of a 360 video, drawn flat (mpv's own would be projected with the picture).
    let sphereSubtitles = SphereSubtitleView()
    /// "Casting to <TV> · state", while the window is a remote control for a TV.
    let castStatus = CastStatusView()
    /// "Translating subtitles…", above the subtitle area, while an automatic translation is catching up.
    let working = WorkingView()
    /// What the pill says when it is not the translation indicator.
    private var workingText: String?
    let glyph = GlyphView()
    let tooltip = SeekTooltipView()
    /// The 360 orientation sphere (hidden for flat video), top right. Named `compass` for what it replaced.
    let compass = OrientSphereView()

    /// Whether the bars are shown (the target of the fade, not its current opacity).
    private(set) var isShown = false
    /// How far the settings panel is shown (0 to 1): the bar, messages, tooltip and compass lay out in what
    /// it leaves of the width, and the bar dims.
    private(set) var settingsProgress: CGFloat = 0
    /// False while the wide shortcuts panel is shown: it covers the video, which keeps its width.
    private var settingsReservesSpace = true
    /// False beside the photo editor: the bar stays in use there.
    private var settingsDims = true
    private var layoutProgress: CGFloat { settingsReservesSpace ? settingsProgress : 0 }

    /// Whether the compact Picture-in-Picture layout is on: the compact bar, no title, no compass.
    private(set) var isPip = false

    /// The layout of the open file: `.compact` puts the cover and text in place of the picture, takes the title bar
    /// text and the compass away, and keeps the bar.
    private(set) var windowLayout = WindowLayout.full
    /// Which set of controls the bar of the open file has: the picture bar has zoom, rotate and slideshow and no
    /// volume.
    private(set) var barSet = BarSet.timeline
    /// The window is full screen while the layout is compact: the compact layout then has a large cover and the
    /// normal bar, not the bar beside the small cover.
    private(set) var fullScreen = false
    /// The bar that goes with what is shown.
    var barMode: BarMode { BarMode.make(bar: barSet, pip: isPip, fullScreen: fullScreen) }
    /// How far below the window's top the compact layout area starts: the title bar's height.
    private var coverInset: CGFloat = 0
    /// The cover and text replace the picture.
    private var isCompactLayout: Bool { windowLayout == .compact }

    /// Width of the area left of the settings panel.
    var contentWidth: CGFloat { SettingsLayout.contentWidth(client: bounds.width, progress: layoutProgress) }

    private var shownAlpha: CGFloat { isShown ? (settingsDims ? SettingsLayout.barDim(progress: settingsProgress) : 1) : 0 }

    override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        autoresizingMask = [.width, .height]
        for sub in [videoArea, audio, transcript, sphereSubtitles, topBar, bottomBar, skipPrompt, nextPrompt, compass, castStatus, working, osd, glyph, tooltip] as [NSView] { addSubview(sub) }
        audio.isHidden = true
        transcript.isHidden = true
        topBar.alphaValue = 0
        bottomBar.alphaValue = 0
        compass.alphaValue = 0
        bottomBar.onRowChanged = { [weak self] in self?.refreshBarWidth() }
        osd.onExtraHeightChange = { [weak self] in self?.placeCastStatus() }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    // MARK: Layout

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        layoutChildren()
    }

    /// The height the player draws in: the whole view, or its top while the panel is open under the compact player.
    private var playerHeight: CGFloat {
        guard isCompactLayout, !fullScreen, audioPanelOpen else { return bounds.height }
        return coverInset + CGFloat(audioPlayerHeight(height: Double(bounds.height - coverInset), panel: true))
    }

    /// The window opened or closed the panel under the compact player.
    func setAudioPanel(open: Bool) {
        guard open != audioPanelOpen else { return }
        audioPanelOpen = open
        layoutChildren()
    }

    private func layoutChildren() {
        let w = bounds.width, h = playerHeight
        topBar.frame = CGRect(x: 0, y: 0, width: w, height: Theme.topH)
        videoArea.frame = bounds
        transcript.isHidden = !(audioPanelOpen && isCompactLayout && !fullScreen)
        if !transcript.isHidden { transcript.frame = CGRect(x: 0, y: h, width: w, height: max(bounds.height - h, 0)) }
        sphereSubtitles.frame = CGRect(x: 0, y: 0, width: contentWidth, height: h)
        if isCompactLayout {
            audio.place(client: CGSize(width: w, height: h - coverInset), inset: coverInset, compact: !fullScreen)
        }
        bottomBar.frame = barFrame()
        layoutPrompts()
        compass.frame.origin = OrientGeometry.origin(containerWidth: contentWidth)
        placeOSD()
        placeCastStatus()
        placeWorking()
        glyph.frame.origin = CGPoint(x: ((contentWidth - Theme.glyphSurface) / 2).rounded(), y: ((h - Theme.glyphSurface) / 2).rounded())
    }

    func setPip(_ on: Bool) {
        guard on != isPip else { return }
        isPip = on
        sphereSubtitles.pip = on
        topBar.isHidden = on || isCompactLayout
        bottomBar.setMode(barMode)
        if on || isCompactLayout { compass.alphaValue = 0 } else if isShown { compass.alphaValue = 1 }
        layoutChildren()
    }

    /// Sets the layout and the bar set of the open file (its profile's `layout` and `bar`). `fullScreen` is the
    /// window's state; `topInset` is the height of the title bar, above the compact layout's area.
    func setLayout(_ layout: WindowLayout, bar: BarSet, fullScreen: Bool, topInset: CGFloat) {
        let inset = layout == .compact ? topInset : 0
        // Only the compact layout looks at full screen (a large cover and the normal bar): the others do not
        // redo their layout when it changes.
        let compactFull = layout == .compact && fullScreen
        guard layout != windowLayout || bar != barSet || compactFull != self.fullScreen || inset != coverInset else { return }
        windowLayout = layout
        barSet = bar
        self.fullScreen = compactFull
        coverInset = inset
        audio.isHidden = !isCompactLayout
        topBar.isHidden = isCompactLayout || isPip
        bottomBar.setMode(barMode)
        if isCompactLayout { compass.alphaValue = 0 } else if isShown && !isPip { compass.alphaValue = 1 }
        layoutChildren()
    }

    /// The picture bar or the model bar changed what it holds (a timeline came or went): it takes the width its controls
    /// need.
    private func refreshBarWidth() {
        if barMode == .picture || barMode == .model, bottomBar.frame != barFrame() { layoutChildren() }
    }

    /// The interface language changed: the accessibility names of the controls are set again.
    func refreshLanguage() {
        bottomBar.refreshLanguage()
        compass.refreshLanguage()
        videoArea.refreshLanguage()
    }

    /// The settings panel is `progress` shown: lays out in the remaining width and dims the bar, unless it stays in use
    /// beside the panel (`dims` false).
    func setSettingsProgress(_ progress: CGFloat, reservesSpace: Bool = true, dims: Bool = true) {
        settingsProgress = progress
        settingsReservesSpace = reservesSpace
        settingsDims = dims
        audio.alphaValue = dims ? SettingsLayout.barDim(progress: progress) : 1
        transcript.alphaValue = audio.alphaValue
        layoutChildren()
        if isShown { bottomBar.alphaValue = shownAlpha }
    }

    /// Where the bar sits. It stays here while hidden: the slide is an animation of the layer, and a hidden bar
    /// takes no pointer.
    func barFrame() -> CGRect {
        let mode = barMode
        // The compact bar sits in the area below the title bar.
        let top = mode == .compact ? coverInset : 0
        let space = BarSpace(windowWidth: bounds.width, windowHeight: playerHeight - top, freeWidth: contentWidth)
        var width = barRoom(space: space, mode: mode)
        // A picture without a timeline gets a bar as wide as its controls.
        if mode == .picture { width = bottomBar.imageBarWidth(available: width).rounded(.up) }
        // A model's bar is always as wide as its controls.
        if mode == .model { width = bottomBar.modelBarWidth(available: width).rounded(.up) }
        return CGRect(barPlace(space: space, width: width, mode: mode)).offsetBy(dx: 0, dy: top)
    }

    /// Shows a message in the OSD capsule, placed clear of the title.
    func showOSD(_ text: String, severity: NoticeSeverity = .info, hold: TimeInterval? = nil) {
        osd.show(text, severity: severity, hold: hold, maxWidth: contentWidth - 16)
        placeOSD()
    }

    /// Takes the message on screen away.
    func dismissOSD() { osd.dismiss() }

    /// The capsule sits 20 pt from the top, or 54 when the title (visible with the controls) would run
    /// into it.
    private func placeOSD() {
        let x = ((contentWidth - Theme.osdW) / 2).rounded()
        let pillLeft = (contentWidth - osd.pillWidth) / 2
        let collides = isShown && !isPip && !isCompactLayout && topBar.titleEnd + 12 > pillLeft
        var y = isPip ? Theme.pipOsdTop : collides ? Theme.osdTopBelowTitle : Theme.osdTop
        // Over the start screen a tall notice rises so that it stays clear of the lantern.
        if !videoArea.hasMedia, !isPip, !isCompactLayout {
            let clear = (bounds.height - Theme.emptyH) / 2 + Theme.lanternTop - NoticeLayout.pillHeight(lines: osd.lines) - 8
            y = min(Theme.osdTop, max(clear, 6))
        }
        osd.frame.origin = CGPoint(x: x, y: y)
    }

    /// Sets the permanent cast line (empty hides it).
    func setCastStatus(_ text: String) {
        castStatus.set(text, maxWidth: min(contentWidth - 16, Theme.osdW))
        placeCastStatus()
    }

    private func placeCastStatus() {
        guard !castStatus.isHidden else { return }
        castStatus.set(castStatus.text, maxWidth: min(contentWidth - 16, Theme.osdW))
        castStatus.frame.origin = CGPoint(
            x: ((contentWidth - Theme.osdW) / 2).rounded(),
            y: CastStatusView.top(areaHeight: playerHeight, pip: isPip, compact: isCompactLayout) + osd.extraHeight)
    }

    /// The core says whether the translation indicator is needed.
    func setWorking(_ on: Bool, text: String? = nil) {
        // The words stay while the pill fades out.
        if on { workingText = text }
        working.setText(workingText ?? Strings.text(.translateWorking))
        working.setWanted(on)
    }

    /// The indicator goes above the subtitles (and above the bar while it is shown), where the window leaves room for it.
    private func placeWorking() {
        working.setText(workingText ?? Strings.text(.translateWorking))
        working.place(
            area: WorkingGeometry.area(
                contentWidth: contentWidth, height: playerHeight, controlsShown: isShown, pip: isPip, compact: isCompactLayout,
                hasMedia: videoArea.hasMedia))
    }

    /// Whether `point` (in this view's coordinates) is on the bar, which is also where the pointer
    /// keeps the controls from hiding.
    func isOverBar(_ point: NSPoint) -> Bool { isShown && barFrame().contains(point) }

    /// Whether `point` is on the compass (which also keeps the controls from hiding).
    func isOverCompass(_ point: NSPoint) -> Bool { isShown && !isPip && !isCompactLayout && !compass.isHidden && compass.frame.contains(point) }

    // MARK: Showing and hiding

    /// Fades the bars in (220 ms) or out (240 ms); the bottom bar also slides 11 pt, on the settling curve
    /// (a short overshoot on the way in).
    func setShown(_ shown: Bool, animated: Bool = true) {
        guard shown != isShown else { return }
        isShown = shown
        layoutPrompts()
        placeWorking()
        if !shown {
            tooltip.hide()
            bottomBar.clearAccessibilityVolumeFocus()
        }
        compass.setControlsShown(shown)
        if osd.isActive { placeOSD() }
        guard animated else {
            topBar.alphaValue = shown ? 1 : 0
            bottomBar.alphaValue = shownAlpha
            compass.alphaValue = shown && !isPip && !isCompactLayout ? 1 : 0
            return
        }
        let duration = shown ? Theme.fadeIn : Theme.fadeOut
        NSAnimationContext.runAnimationGroup { context in
            context.duration = duration
            context.timingFunction = Theme.easeOut
            context.allowsImplicitAnimation = true
            topBar.animator().alphaValue = shown ? 1 : 0
            bottomBar.animator().alphaValue = shownAlpha
            compass.animator().alphaValue = shown && !isPip && !isCompactLayout ? 1 : 0
        }
        // t is the opacity, easing 0 to 1 (in) or 1 to 0 (out); the bar is `barSlide` lower while t is 0.
        let slide = Motion.curve("transform.translation.y", duration: duration, additive: true) { u in
            let eased = Motion.easeOutCubic(u)
            return Double(Theme.barSlide) * (1 - Motion.settle(shown ? eased : 1 - eased))
        }
        bottomBar.layer?.add(slide, forKey: "slide")
        // The buttons stay while the bar goes, and follow its slide: they sit in the bar's resting place, and the
        // curve ends where the bar's would (11 points lower when hidden).
        let rest = shown ? 0 : Double(Theme.barSlide)
        let follow = Motion.curve("transform.translation.y", duration: duration, additive: true) { u in
            let eased = Motion.easeOutCubic(u)
            return Double(Theme.barSlide) * (1 - Motion.settle(shown ? eased : 1 - eased)) - rest
        }
        for prompt in [skipPrompt, nextPrompt] where !prompt.isHidden { prompt.layer?.add(follow, forKey: "slide") }
        // The compass slides the other way: it sits at the top, so it rises while it is out.
        let rise = Motion.curve("transform.translation.y", duration: duration, additive: true) { u in
            let eased = Motion.easeOutCubic(u)
            return -Double(Theme.barSlide) * (1 - Motion.settle(shown ? eased : 1 - eased))
        }
        compass.layer?.add(rise, forKey: "slide")
    }

    /// Where the seek tooltip anchors for a pointer at `fraction` of the seek bar: the x of that point
    /// and the top of the (shown) bar, in this view's coordinates.
    func seekAnchor(fraction: Double) -> (x: CGFloat, barTop: CGFloat) {
        let seek = bottomBar.seek
        let local = CGPoint(x: seek.frame.minX + SliderGeometry.edge + CGFloat(min(max(fraction, 0), 1)) * seek.trackWidth, y: 0)
        let x = convert(local, from: bottomBar).x
        return (x, barFrame().minY)
    }

    // MARK: Prompts

    /// Shows the skip button; a second line (`message`) rides under the label.
    func setSkipPrompt(label: String, message: String?, end: Bool, help: String? = nil) {
        skipContent = PromptText(label: label, message: message, atEnd: end)
        skipPrompt.show(label: label, message: message, help: help)
        layoutPrompts()
    }

    func clearSkipPrompt() {
        guard skipContent != nil else { return }
        skipContent = nil
        skipPrompt.isHidden = true
        skipPrompt.isFocused = false
        layoutPrompts()
    }

    func setNextPrompt(label: String, help: String, countdown: CountdownClock) {
        nextContent = PromptText(label: label, message: nil, atEnd: true)
        nextPrompt.show(label: label, help: help, countdown: countdown)
        layoutPrompts()
    }

    func clearNextPrompt() {
        guard nextContent != nil else { return }
        nextContent = nil
        nextPrompt.isHidden = true
        nextPrompt.isFocused = false
        nextPrompt.show(label: "")
        layoutPrompts()
    }

    func setPromptsAvailable(_ available: Bool) {
        guard available != promptsAvailable else { return }
        promptsAvailable = available
        layoutPrompts()
    }

    /// Whether a button is on screen (it needs room and the video must be free of panels).
    var visiblePrompts: [PromptButtonView] { [skipPrompt, nextPrompt].filter { !$0.isHidden } }

    /// The buttons sit 14 points above the bar: left for a start chapter, right for an end chapter and the next
    /// episode. They follow the bar's resting place, 11 points lower while it is hidden.
    private func layoutPrompts() {
        guard skipContent != nil || nextContent != nil || !skipPrompt.isHidden || !nextPrompt.isHidden else { return }
        let bar = barFrame()
        let anchor = isShown ? bar : bar.offsetBy(dx: 0, dy: Theme.barSlide)
        let placed = promptPlaces(skip: skipContent, next: nextContent, bar: LayoutRect(anchor))
        for (view, spot) in [(skipPrompt, placed.skip), (nextPrompt, placed.next)] {
            guard let spot else {
                view.isHidden = true
                continue
            }
            view.isHidden = !(spot.shown && promptsAvailable)
            let reach = FocusRingView.reach
            view.frame = CGRect(spot.frame).insetBy(dx: -reach, dy: -reach)
        }
    }

    // MARK: Hit testing

    override func hitTest(_ point: NSPoint) -> NSView? {
        // The buttons take the pointer also while the bar is hidden.
        for prompt in [nextPrompt, skipPrompt] where !prompt.isHidden {
            if let hit = prompt.hitTest(point) { return hit }
        }
        // The panel takes the pointer whether the bar shows or not.
        if !transcript.isHidden, let hit = transcript.hitTest(convert(point, from: superview)) { return hit }
        guard isShown else { return nil }
        let hit = super.hitTest(point)
        if isPip, let hit, hit.isDescendant(of: compass) { return nil }
        return hit === self ? nil : hit
    }
}
